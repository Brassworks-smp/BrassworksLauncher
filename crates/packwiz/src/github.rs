use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const WINDOW: Duration = Duration::from_secs(3600);
const HOURLY_BUDGET: usize = 120;
const BLOCK_FALLBACK: Duration = Duration::from_secs(10 * 60);

#[derive(Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    hits: VecDeque<u64>,
    #[serde(default)]
    blocked_until: u64,
    #[serde(default)]
    server_remaining: Option<(usize, u64)>,
    #[serde(skip)]
    dirty: usize,
}

struct Budget {
    state: State,
    file: Option<PathBuf>,
}

fn budget() -> &'static Mutex<Budget> {
    static B: OnceLock<Mutex<Budget>> = OnceLock::new();
    B.get_or_init(|| Mutex::new(Budget { state: State::default(), file: None }))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn set_state_file(path: impl Into<PathBuf>) {
    let path = path.into();
    let loaded: Option<State> = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if let Ok(mut b) = budget().lock() {
        if let Some(mut s) = loaded {
            s.hits.extend(b.state.hits.drain(..));
            s.blocked_until = s.blocked_until.max(b.state.blocked_until);
            b.state = s;
        }
        b.file = Some(path);
        prune(&mut b.state);
    }
}

pub fn flush() {
    if let Ok(mut b) = budget().lock() {
        save(&mut b);
    }
}

fn save(b: &mut Budget) {
    b.state.dirty = 0;
    if let (Some(file), Ok(json)) = (b.file.as_ref(), serde_json::to_vec(&b.state)) {
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(file, json);
    }
}

fn prune(s: &mut State) {
    let cutoff = now().saturating_sub(WINDOW.as_secs());
    while s.hits.front().is_some_and(|&t| t < cutoff) {
        s.hits.pop_front();
    }
    if s.server_remaining.is_some_and(|(_, reset)| reset <= now()) {
        s.server_remaining = None;
    }
}

pub fn is_github(url: &str) -> bool {
    let host = url
        .split_once("://")
        .map(|(_, r)| r)
        .unwrap_or(url)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    host == "github.com"
        || host.ends_with(".github.com")
        || host == "raw.githubusercontent.com"
        || host == "objects.githubusercontent.com"
}

pub fn record(url: &str) {
    if !is_github(url) {
        return;
    }
    if let Ok(mut b) = budget().lock() {
        prune(&mut b.state);
        b.state.hits.push_back(now());
        b.state.dirty += 1;
        if b.state.dirty >= 20 {
            save(&mut b);
        }
    }
}

pub fn observe(url: &str, status: u16, headers: &reqwest::header::HeaderMap) {
    if !is_github(url) {
        return;
    }
    let num = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
    let Ok(mut b) = budget().lock() else { return };
    if let (Some(rem), Some(reset)) = (num("x-ratelimit-remaining"), num("x-ratelimit-reset")) {
        b.state.server_remaining = Some((rem as usize, reset));
    }
    let exhausted = num("x-ratelimit-remaining") == Some(0);
    if status == 429 || (status == 403 && exhausted) {
        let until = num("retry-after")
            .map(|s| now() + s)
            .or_else(|| num("x-ratelimit-reset"))
            .unwrap_or_else(|| now() + BLOCK_FALLBACK.as_secs());
        b.state.blocked_until = b.state.blocked_until.max(until);
        save(&mut b);
    }
}

pub fn remaining() -> usize {
    let Ok(mut b) = budget().lock() else { return HOURLY_BUDGET };
    prune(&mut b.state);
    if b.state.blocked_until > now() {
        return 0;
    }
    let local = HOURLY_BUDGET.saturating_sub(b.state.hits.len());
    match b.state.server_remaining {
        Some((server, _)) => local.min(server),
        None => local,
    }
}

pub fn is_blocked() -> bool {
    remaining() == 0
}

pub fn would_exceed(planned: usize) -> bool {
    planned > remaining()
}

#[cfg(test)]
pub(crate) fn test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
pub(crate) fn reset_for_tests() {
    if let Ok(mut b) = budget().lock() {
        b.state = State::default();
        b.file = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_github_hosts() {
        assert!(is_github("https://raw.githubusercontent.com/a/b/main/pack.toml"));
        assert!(is_github("https://api.github.com/repos/a/b"));
        assert!(is_github("https://codeload.github.com/a/b/tar.gz/main"));
        assert!(!is_github("https://gitlab.com/a/b/-/raw/main/pack.toml"));
        assert!(!is_github("https://notgithub.com/x"));
        assert!(!is_github("https://cdn.modrinth.com/data/x"));
    }

    #[test]
    fn counts_and_blocks() {
        let _g = test_lock();
        reset_for_tests();
        let start = remaining();
        record("https://raw.githubusercontent.com/a/b/main/x");
        record("https://cdn.modrinth.com/x");
        assert_eq!(remaining(), start - 1);
        assert!(would_exceed(start));
        let mut h = reqwest::header::HeaderMap::new();
        h.insert("retry-after", "60".parse().unwrap());
        observe("https://raw.githubusercontent.com/a/b/main/x", 429, &h);
        assert!(is_blocked());
        reset_for_tests();
    }
}
