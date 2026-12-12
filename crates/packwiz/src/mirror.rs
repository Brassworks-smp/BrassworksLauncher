use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::{PackwizError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoArchive {
    pub raw_prefix: String,
    pub archive_url: String,
}

pub fn archive_for(url: &str) -> Option<RepoArchive> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme != "https" && scheme != "http" {
        return None;
    }
    let rest = rest.split(['?', '#']).next()?;
    let (host, path) = rest.split_once('/')?;
    let segs: Vec<&str> = path.split('/').collect();
    let origin = format!("{scheme}://{host}");
    let host_l = host.to_ascii_lowercase();

    if host_l == "raw.githubusercontent.com" {
        let (owner, repo) = (*segs.first()?, *segs.get(1)?);
        let (git_ref, used) = match segs.get(2..5) {
            Some(["refs", kind @ ("heads" | "tags"), name]) => (format!("refs/{kind}/{name}"), 5),
            _ => (segs.get(2)?.to_string(), 3),
        };
        return github(owner, repo, &git_ref, &format!("{origin}/{}/", segs[..used].join("/")));
    }
    if host_l == "github.com" && segs.get(2) == Some(&"raw") {
        let (owner, repo, git_ref) = (*segs.first()?, *segs.get(1)?, *segs.get(3)?);
        return github(owner, repo, git_ref, &format!("{origin}/{}/", segs[..4].join("/")));
    }
    if let Some(pos) = segs.windows(2).position(|w| w == ["-", "raw"]) {
        let project = segs[..pos].join("/");
        let git_ref = *segs.get(pos + 2)?;
        let name = *segs.get(pos.checked_sub(1)?)?;
        if project.is_empty() || git_ref.is_empty() {
            return None;
        }
        return Some(RepoArchive {
            raw_prefix: format!("{origin}/{}/", segs[..pos + 3].join("/")),
            archive_url: format!("{origin}/{project}/-/archive/{git_ref}/{name}-{git_ref}.tar.gz"),
        });
    }
    if segs.get(2) == Some(&"raw") && matches!(segs.get(3), Some(&("branch" | "tag" | "commit"))) {
        let (owner, repo, git_ref) = (*segs.first()?, *segs.get(1)?, *segs.get(4)?);
        if git_ref.is_empty() {
            return None;
        }
        return Some(RepoArchive {
            raw_prefix: format!("{origin}/{}/", segs[..5].join("/")),
            archive_url: format!("{origin}/{owner}/{repo}/archive/{git_ref}.tar.gz"),
        });
    }
    None
}

fn github(owner: &str, repo: &str, git_ref: &str, raw_prefix: &str) -> Option<RepoArchive> {
    if owner.is_empty() || repo.is_empty() || git_ref.is_empty() {
        return None;
    }
    Some(RepoArchive {
        raw_prefix: raw_prefix.to_string(),
        archive_url: format!("https://codeload.github.com/{owner}/{repo}/tar.gz/{git_ref}"),
    })
}

#[derive(Debug)]
pub struct Mirror {
    pub prefix: String,
    pub root: PathBuf,
}

impl Mirror {
    pub fn fetch(
        client: &reqwest::blocking::Client,
        archive: &RepoArchive,
        stop: &AtomicBool,
    ) -> Result<Self> {
        let key = crate::sha256_hex(archive.archive_url.as_bytes());
        let root = std::env::temp_dir()
            .join("brassworks-pack-mirror")
            .join(format!("{}-{}", &key[..16], std::process::id()));
        if root.exists() {
            let _ = std::fs::remove_dir_all(&root);
        }
        std::fs::create_dir_all(&root).map_err(|e| PackwizError::io(root.display().to_string(), e))?;

        crate::github::record(&archive.archive_url);
        let resp = client
            .get(&archive.archive_url)
            .timeout(std::time::Duration::from_secs(600))
            .send()
            .map_err(PackwizError::http)?;
        crate::github::observe(&archive.archive_url, resp.status().as_u16(), resp.headers());
        if !resp.status().is_success() {
            let _ = std::fs::remove_dir_all(&root);
            return Err(PackwizError::Http(format!(
                "GET {} -> {}",
                archive.archive_url,
                resp.status()
            )));
        }
        let reader = StopReader { inner: resp, stop };
        if let Err(e) = extract_tar_gz(reader, &root) {
            let _ = std::fs::remove_dir_all(&root);
            return Err(e);
        }
        Ok(Self { prefix: archive.raw_prefix.clone(), root })
    }

    pub fn read(&self, url: &str) -> Option<Vec<u8>> {
        let rel = url.strip_prefix(&self.prefix)?;
        let rel = crate::installer::percent_decode(rel.split(['?', '#']).next()?);
        let path = safe_join(&self.root, &rel)?;
        std::fs::read(path).ok()
    }
}

impl Drop for Mirror {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct StopReader<'a, R> {
    inner: R,
    stop: &'a AtomicBool,
}

impl<R: Read> Read for StopReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
        }
        self.inner.read(buf)
    }
}

pub fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

fn extract_tar_gz(reader: impl Read, root: &Path) -> Result<()> {
    let gz = flate2::read::GzDecoder::new(reader);
    let mut tar = tar::Archive::new(gz);
    let entries = tar.entries().map_err(|e| PackwizError::Other(format!("read archive: {e}")))?;
    for entry in entries {
        let mut entry = entry.map_err(|e| PackwizError::Other(format!("read archive: {e}")))?;
        let kind = entry.header().entry_type();
        if !kind.is_file() && !kind.is_dir() {
            continue;
        }
        let path = entry
            .path()
            .map_err(|e| PackwizError::Other(format!("read archive: {e}")))?
            .into_owned();
        let stripped: PathBuf = path.components().skip(1).collect();
        let Some(dest) = safe_join(root, &stripped.to_string_lossy()) else { continue };
        if dest == root {
            continue;
        }
        if kind.is_dir() {
            let _ = std::fs::create_dir_all(&dest);
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| PackwizError::io(parent.display().to_string(), e))?;
        }
        let mut file = std::fs::File::create(&dest).map_err(|e| PackwizError::io(dest.display().to_string(), e))?;
        std::io::copy(&mut entry, &mut file).map_err(|e| PackwizError::io(dest.display().to_string(), e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_raw() {
        let a = archive_for("https://raw.githubusercontent.com/salem-5/Brassworks-SMP-Season-2/master/pack.toml").unwrap();
        assert_eq!(a.raw_prefix, "https://raw.githubusercontent.com/salem-5/Brassworks-SMP-Season-2/master/");
        assert_eq!(a.archive_url, "https://codeload.github.com/salem-5/Brassworks-SMP-Season-2/tar.gz/master");
        let b = archive_for("https://raw.githubusercontent.com/o/r/refs/heads/dev/pack/pack.toml").unwrap();
        assert_eq!(b.raw_prefix, "https://raw.githubusercontent.com/o/r/refs/heads/dev/");
        assert_eq!(b.archive_url, "https://codeload.github.com/o/r/tar.gz/refs/heads/dev");
        let c = archive_for("https://github.com/o/r/raw/main/sub/pack.toml").unwrap();
        assert_eq!(c.raw_prefix, "https://github.com/o/r/raw/main/");
    }

    #[test]
    fn parses_gitlab_and_gitea() {
        let g = archive_for("https://gitlab.com/group/sub/pack/-/raw/main/pack.toml").unwrap();
        assert_eq!(g.raw_prefix, "https://gitlab.com/group/sub/pack/-/raw/main/");
        assert_eq!(g.archive_url, "https://gitlab.com/group/sub/pack/-/archive/main/pack-main.tar.gz");
        let t = archive_for("https://codeberg.org/o/r/raw/branch/main/pack.toml").unwrap();
        assert_eq!(t.raw_prefix, "https://codeberg.org/o/r/raw/branch/main/");
        assert_eq!(t.archive_url, "https://codeberg.org/o/r/archive/main.tar.gz");
    }

    #[test]
    fn ignores_plain_hosts() {
        assert!(archive_for("https://pack.asteria.network/pack.toml").is_none());
        assert!(archive_for("file:///C:/pack/pack.toml").is_none());
    }

    #[test]
    fn extracts_with_stripped_root_and_rejects_traversal() {
        let mut tar_bytes = Vec::new();
        {
            let gz = flate2::write::GzEncoder::new(&mut tar_bytes, flate2::Compression::fast());
            let mut b = tar::Builder::new(gz);
            for (name, data) in [("repo-main/pack.toml", &b"name='x'"[..]), ("repo-main/mods/a b.pw.toml", b"m")] {
                let mut h = tar::Header::new_gnu();
                h.set_size(data.len() as u64);
                h.set_cksum();
                b.append_data(&mut h, name, data).unwrap();
            }
            b.into_inner().unwrap().finish().unwrap();
        }
        let dir = tempfile::tempdir().unwrap();
        extract_tar_gz(&tar_bytes[..], dir.path()).unwrap();
        let m = Mirror { prefix: "https://h/o/r/main/".into(), root: dir.path().to_path_buf() };
        assert_eq!(m.read("https://h/o/r/main/pack.toml").unwrap(), b"name='x'");
        assert_eq!(m.read("https://h/o/r/main/mods/a%20b.pw.toml").unwrap(), b"m");
        assert!(m.read("https://h/o/r/main/../secret").is_none());
        assert!(m.read("https://other/pack.toml").is_none());
        std::mem::forget(m);
    }
}

#[cfg(test)]
mod safe_join_tests {
    use super::safe_join;
    use std::path::Path;

    #[test]
    fn rejects_escaping_paths() {
        let root = Path::new("game");
        assert!(safe_join(root, "mods/a.jar").is_some());
        assert!(safe_join(root, "./config/x.toml").is_some());
        assert!(safe_join(root, "../evil.jar").is_none());
        assert!(safe_join(root, "mods/../../evil.jar").is_none());
        assert!(safe_join(root, "/etc/passwd").is_none());
        #[cfg(windows)]
        assert!(safe_join(root, "C:\\Windows\\evil.dll").is_none());
    }
}
