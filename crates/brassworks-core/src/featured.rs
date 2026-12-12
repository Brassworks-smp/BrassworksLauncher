use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

const FEATURED_JSON: &str = include_str!("../featured.json");
pub const REMOTE_FEATURED_URL: &str =
    "https://raw.githubusercontent.com/Brassworks-smp/BrassworksLauncher/main/crates/brassworks-core/featured.json";

static OVERRIDE: RwLock<Option<Vec<FeaturedPack>>> = RwLock::new(None);
static CACHE_PATH: OnceLock<PathBuf> = OnceLock::new();

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaturedPack {
    pub id: String,
    pub name: String,
    pub pack_url: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub banner: Option<String>,
    #[serde(default)]
    pub logo: Option<String>,
    #[serde(default)]
    pub server: Option<FeaturedServer>,
                #[serde(default)]
    pub modrinth_server_id: Option<String>,
    #[serde(default)]
    pub news_url: Option<String>,
    #[serde(default)]
    pub playercount_url: Option<String>,
    #[serde(default = "default_true")]
    pub locked_default: bool,
    pub mc_version: String,
    pub loader: String,
    #[serde(default)]
    pub loader_version: String,
        #[serde(default)]
    pub unsup: bool,
        #[serde(default)]
    pub unsup_public_key: Option<String>,
                #[serde(default)]
    pub modrinth_ids: Vec<String>,
        #[serde(default)]
    pub curseforge_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaturedServer {
    pub name: String,
    pub ip: String,
}

impl FeaturedPack {
    pub fn player_count_target(&self) -> Option<String> {
        self.playercount_url
            .clone()
            .filter(|u| !u.trim().is_empty())
            .or_else(|| self.server.as_ref().map(|s| s.ip.trim().to_string()).filter(|ip| !ip.is_empty()))
    }
}

fn default_true() -> bool {
    true
}

fn embedded() -> Vec<FeaturedPack> {
    serde_json::from_str(FEATURED_JSON).unwrap_or_default()
}

pub fn featured_packs() -> Vec<FeaturedPack> {
    if let Some(list) = OVERRIDE.read().ok().and_then(|g| g.clone()) {
        return list;
    }
    embedded()
}

fn parse_list(text: &str) -> Option<Vec<FeaturedPack>> {
    let list: Vec<FeaturedPack> = serde_json::from_str(text).ok()?;
    let valid = !list.is_empty()
        && list.iter().all(|f| !f.id.trim().is_empty() && !f.pack_url.trim().is_empty());
    valid.then_some(list)
}

fn same(a: &[FeaturedPack], b: &[FeaturedPack]) -> bool {
    serde_json::to_value(a).ok() == serde_json::to_value(b).ok()
}

pub fn load_cache(path: &Path) {
    let _ = CACHE_PATH.set(path.to_path_buf());
    let cached = std::fs::read_to_string(path).ok().and_then(|t| parse_list(&t));
    if let (Some(list), Ok(mut slot)) = (cached, OVERRIDE.write()) {
        *slot = (!same(&list, &embedded())).then_some(list);
    }
}

pub fn apply_remote(text: &str) -> bool {
    let Some(remote) = parse_list(text) else { return false };
    let before = featured_packs();
    let differs_from_binary = !same(&remote, &embedded());
    if let Some(path) = CACHE_PATH.get() {
        if differs_from_binary {
            let _ = std::fs::write(path, serde_json::to_vec_pretty(&remote).unwrap_or_default());
        } else {
            let _ = std::fs::remove_file(path);
        }
    }
    let changed = !same(&remote, &before);
    if let Ok(mut slot) = OVERRIDE.write() {
        *slot = differs_from_binary.then_some(remote);
    }
    changed
}

pub fn refresh() -> bool {
    if packwiz::github::is_blocked() {
        return false;
    }
    let Ok(client) = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .user_agent("BrassworksLauncher")
        .build()
    else {
        return false;
    };
    packwiz::github::record(REMOTE_FEATURED_URL);
    let Ok(resp) = client.get(REMOTE_FEATURED_URL).send() else { return false };
    packwiz::github::observe(REMOTE_FEATURED_URL, resp.status().as_u16(), resp.headers());
    if !resp.status().is_success() {
        return false;
    }
    resp.text().map(|t| apply_remote(&t)).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_featured_parses() {
        let packs = featured_packs();
        assert!(packs.iter().any(|f| f.id == "brassworks"));
        let bw = packs.iter().find(|f| f.id == "brassworks").unwrap();
        assert!(bw.pack_url.contains("pack.toml"));
    }

    #[test]
    fn player_count_falls_back_to_server() {
        let packs = embedded();
        let asteria = packs.iter().find(|f| f.id == "cobblemon-asteria").unwrap();
        assert_eq!(asteria.player_count_target().as_deref(), Some("cobblemon.asteria.network"));
        let bw = packs.iter().find(|f| f.id == "brassworks").unwrap();
        assert!(bw.player_count_target().unwrap().starts_with("https://"));
    }

    #[test]
    fn remote_overrides_and_caches() {
        let dir = std::env::temp_dir().join(format!("bw-featured-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cache = dir.join("featured-cache.json");
        load_cache(&cache);
        let mut list = embedded();
        list[0].name = "Renamed".into();
        let text = serde_json::to_string(&list).unwrap();
        assert!(apply_remote(&text));
        assert_eq!(featured_packs()[0].name, "Renamed");
        assert!(cache.exists());
        assert!(!apply_remote("[]"));
        assert!(!apply_remote("not json"));
        assert_eq!(featured_packs()[0].name, "Renamed");
        assert!(apply_remote(FEATURED_JSON));
        assert!(!cache.exists());
        assert!(same(&featured_packs(), &embedded()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
