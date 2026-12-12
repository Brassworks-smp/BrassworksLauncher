use std::collections::HashMap;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

const PROBE_TIMEOUT: Duration = Duration::from_secs(4);
const CACHE_FOR: Duration = Duration::from_secs(30);

static CACHE: Mutex<Option<HashMap<(String, u16), (Instant, bool)>>> = Mutex::new(None);

fn host_port(url: &str) -> Option<(String, u16)> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_string();
    let port = parsed.port_or_known_default().unwrap_or(443);
    Some((host, port))
}

pub fn reachable(url: &str) -> bool {
    let Some(key) = host_port(url) else {
        return true;
    };
    if let Some((at, ok)) = CACHE.lock().unwrap().as_ref().and_then(|c| c.get(&key).copied()) {
        if at.elapsed() < CACHE_FOR {
            return ok;
        }
    }
    let ok = probe(key.clone());
    CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, (Instant::now(), ok));
    ok
}

fn probe((host, port): (String, u16)) -> bool {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let ok = (host.as_str(), port)
            .to_socket_addrs()
            .ok()
            .and_then(|mut addrs| addrs.next())
            .is_some_and(|addr| TcpStream::connect_timeout(&addr, PROBE_TIMEOUT).is_ok());
        let _ = tx.send(ok);
    });
    rx.recv_timeout(PROBE_TIMEOUT).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hosts() {
        assert_eq!(host_port("https://api.modrinth.com/v2/x"), Some(("api.modrinth.com".into(), 443)));
        assert_eq!(host_port("http://example.test:8080/pack.toml"), Some(("example.test".into(), 8080)));
        assert_eq!(host_port("not a url"), None);
    }

    #[test]
    fn unreachable_host_fails_fast() {
        let start = std::time::Instant::now();
        assert!(!reachable("https://unreachable.invalid/pack.toml"));
        assert!(start.elapsed() < PROBE_TIMEOUT + Duration::from_secs(1));
    }

    #[test]
    fn closed_port_fails_fast_and_is_cached() {
        let start = Instant::now();
        assert!(!reachable("http://127.0.0.1:9/"));
        assert!(start.elapsed() < PROBE_TIMEOUT + Duration::from_secs(1));
        let again = Instant::now();
        assert!(!reachable("http://127.0.0.1:9/other"));
        assert!(again.elapsed() < Duration::from_millis(50));
    }
}
