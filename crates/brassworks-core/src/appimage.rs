#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::path::{Path, PathBuf};

pub const ORIG_PRELOAD_VAR: &str = "BRASSWORKS_ORIG_LD_PRELOAD";
const OPT_OUT_VAR: &str = "BRASSWORKS_BUNDLED_WAYLAND";
const HOST_LIBS: &[&str] = &["libwayland-client.so.0", "libwayland-cursor.so.0", "libwayland-egl.so.1"];

fn search_dirs() -> Vec<PathBuf> {
    let multiarch = format!("{}-linux-gnu", std::env::consts::ARCH);
    vec![
        Path::new("/usr/lib").join(&multiarch),
        Path::new("/lib").join(&multiarch),
        PathBuf::from("/usr/lib64"),
        PathBuf::from("/lib64"),
        PathBuf::from("/usr/lib"),
    ]
}

pub(crate) fn host_preload(appdir: &Path, existing: Option<&str>, exists: impl Fn(&Path) -> bool) -> Option<String> {
    let mut found = Vec::new();
    for lib in HOST_LIBS {
        if let Some(path) = search_dirs()
            .into_iter()
            .map(|d| d.join(lib))
            .find(|p| !p.starts_with(appdir) && exists(p))
        {
            found.push(path.to_string_lossy().into_owned());
        }
    }
    if found.is_empty() {
        return None;
    }
    if let Some(prev) = existing.filter(|p| !p.trim().is_empty()) {
        found.push(prev.to_string());
    }
    Some(found.join(":"))
}

#[cfg(target_os = "linux")]
pub fn use_host_wayland() {
    use std::os::unix::process::CommandExt;

    if std::env::var_os(ORIG_PRELOAD_VAR).is_some() || std::env::var_os(OPT_OUT_VAR).is_some() {
        return;
    }
    let Some(appdir) = std::env::var_os("APPDIR").filter(|v| !v.is_empty()) else {
        return;
    };
    if std::env::var_os("APPIMAGE").is_none() {
        return;
    }
    let existing = std::env::var("LD_PRELOAD").ok();
    let Some(preload) = host_preload(Path::new(&appdir), existing.as_deref(), Path::exists) else {
        return;
    };
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let err = std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .env("LD_PRELOAD", preload)
        .env(ORIG_PRELOAD_VAR, existing.unwrap_or_default())
        .exec();
    eprintln!("could not restart with host wayland libraries: {err}");
}

#[cfg(not(target_os = "linux"))]
pub fn use_host_wayland() {}

pub(crate) fn restore_preload(command: &mut std::process::Command) {
    let Some(orig) = std::env::var_os(ORIG_PRELOAD_VAR) else {
        return;
    };
    if orig.is_empty() {
        command.env_remove("LD_PRELOAD");
    } else {
        command.env("LD_PRELOAD", orig);
    }
    command.env_remove(ORIG_PRELOAD_VAR);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_host_libs_and_keeps_user_preload() {
        let appdir = Path::new("/tmp/.mount_bw");
        let multi = Path::new("/usr/lib").join(format!("{}-linux-gnu", std::env::consts::ARCH));
        let cursor = Path::new("/usr/lib64").join("libwayland-cursor.so.0");
        let have = |p: &Path| {
            p.starts_with(&multi) && !p.to_string_lossy().contains("cursor") || p == cursor
        };
        let out = host_preload(appdir, Some("/opt/x.so"), have).unwrap();
        let parts: Vec<&str> = out.split(':').collect();
        assert_eq!(parts.len(), 4);
        assert!(parts[0].ends_with("libwayland-client.so.0"));
        assert_eq!(parts[1], cursor.to_string_lossy());
        assert_eq!(parts[3], "/opt/x.so");
    }

    #[test]
    fn nothing_found_means_no_restart() {
        assert_eq!(host_preload(Path::new("/a"), None, |_| false), None);
    }

    #[test]
    fn ignores_libs_inside_the_appimage() {
        let appdir = Path::new("/usr/lib");
        assert_eq!(host_preload(appdir, None, |p| p.starts_with("/usr/lib/") && p.parent() == Some(Path::new("/usr/lib"))), None);
    }
}
