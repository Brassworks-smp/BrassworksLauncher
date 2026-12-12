mod curseforge;
mod mrpack;
pub mod layered;

use std::collections::HashSet;
use std::io::{Cursor, Read};
use std::path::Path;

use packwiz::{sha1_hex, sha512_hex, Curseforge, FileRecord, ManagedMod, Manifest, Modrinth};
use serde::Serialize;

use crate::error::{CoreError, Result};
use crate::instance::{LoaderKind, PackSource};
use crate::paths::Paths;

pub use packwiz::{SyncProgress, SyncStage};

#[derive(Debug, Clone)]
pub struct PackResult {
    pub name: String,
    pub version: String,
    pub minecraft_version: String,
    pub loader: LoaderKind,
    pub loader_version: Option<String>,
    pub icon_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BlockedMod {
    pub id: String,
    pub project_id: String,
    pub file_id: String,
    pub filename: String,
    pub name: String,
    pub url: String,
    pub required: bool,
    pub sha1: Option<String>,
    pub folder: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Preflight {
    pub optional: Vec<OptionalComponent>,
    pub blocked: Vec<BlockedMod>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OptionalComponent {
            pub id: String,
    pub name: String,
    pub description: Option<String>,
            pub default: bool,
    pub side: String,
    pub category: String,
}

pub fn prettify_name(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    let mut stem = file
        .strip_suffix(".jar")
        .or_else(|| file.strip_suffix(".zip"))
        .unwrap_or(file);
        let lower = stem.to_lowercase();
    const MARKERS: [&str; 8] = ["fabric", "forge", "neoforge", "quilt", "-mc", "+mc", "_mc", "mc1."];
    let mut cut = stem.len();
    for m in MARKERS {
        if let Some(i) = lower.find(m) {
            cut = cut.min(i);
        }
    }
        for (i, ch) in stem.char_indices() {
        if (ch == '-' || ch == '_' || ch == ' ' || ch == '+')
            && stem[i + ch.len_utf8()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit())
        {
            cut = cut.min(i);
            break;
        }
    }
    stem = stem[..cut].trim_matches(|c| c == '-' || c == '_' || c == ' ' || c == '+');
    if stem.is_empty() {
        stem = file;
    }
    let spaced = stem.replace(['_', '-'], " ");
    let cleaned = spaced
        .split_whitespace()
        .map(capitalize_first)
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.is_empty() {
        file.to_string()
    } else {
        cleaned
    }
}

fn capitalize_first(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

type Progress<'a> = &'a mut dyn FnMut(SyncProgress);

fn note(progress: Progress, stage: SyncStage, message: impl Into<String>) {
    progress(SyncProgress {
        stage,
        current: 0,
        total: 0,
        message: message.into(),
    });
}

fn fetch_archive(
    paths: &Paths,
    source: &str,
    version_id: &str,
    url: &str,
    modrinth: &Modrinth,
    cancel: &dyn Fn() -> bool,
    progress: Progress,
) -> Result<Vec<u8>> {
    let cache = paths.modpack_archive_cache(source, version_id);
    if let Ok(bytes) = std::fs::read(&cache) {
        if !bytes.is_empty() {
            return Ok(bytes);
        }
    }
    note(progress, SyncStage::Fetching, "Downloading modpack");
    let bytes = modrinth.download_progress(url, cancel, &mut |current, total| {
        progress(SyncProgress {
            stage: SyncStage::Fetching,
            current,
            total,
            message: "Downloading modpack".to_string(),
        });
    })?;
    cache_archive(&cache, &bytes);
    Ok(bytes)
}

/// Best-effort persist of a freshly downloaded archive. Written atomically (via
/// a temp sibling + rename) so a crash mid-write never leaves a truncated zip
/// that a later read would mistake for a complete pack.
fn cache_archive(path: &Path, bytes: &[u8]) {
    let Some(dir) = path.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let tmp = path.with_extension("part");
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

/// Drop a cached archive once an install/sync has consumed it.
fn clear_archive_cache(paths: &Paths, source: &str, version_id: &str) {
    let _ = std::fs::remove_file(paths.modpack_archive_cache(source, version_id));
}

/// Best-effort removal of cached archives left behind by preflights that never
/// led to an install, so the cache directory does not grow without bound.
fn prune_archive_cache(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let cutoff = std::time::SystemTime::now() - std::time::Duration::from_secs(24 * 60 * 60);
    for entry in entries.flatten() {
        if let Ok(modified) = entry.metadata().and_then(|m| m.modified()) {
            if modified < cutoff {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Layer {
    pub owned: HashSet<String>,
    pub remove: Vec<String>,
    pub drop_curseforge: HashSet<i64>,
    pub drop_modrinth: HashSet<String>,
}

impl Layer {
    pub fn owns(&self, rel: &str) -> bool {
        self.owned.contains(rel)
    }

    pub fn skips(&self, rel: &str) -> bool {
        self.owns(rel) || self.remove.iter().any(|p| glob_match(p, rel))
    }

    pub fn key(&self) -> String {
        let mut parts: Vec<String> = self.owned.iter().cloned().collect();
        parts.extend(self.remove.iter().map(|r| format!("-{r}")));
        parts.extend(self.drop_curseforge.iter().map(|p| format!("cf:{p}")));
        parts.extend(self.drop_modrinth.iter().map(|p| format!("mr:{p}")));
        parts.sort();
        sha512_hex(parts.join("\n").as_bytes())
    }
}

pub fn glob_match(pattern: &str, path: &str) -> bool {
    fn go(p: &[u8], s: &[u8]) -> bool {
        match p.first() {
            None => s.is_empty(),
            Some(b'*') if p.get(1) == Some(&b'*') => {
                let rest = p[2..].strip_prefix(b"/").unwrap_or(&p[2..]);
                (0..=s.len()).any(|i| go(rest, &s[i..]))
            }
            Some(b'*') => (0..=s.len())
                .take_while(|&i| i == 0 || s[i - 1] != b'/')
                .any(|i| go(&p[1..], &s[i..])),
            Some(b'?') => !s.is_empty() && s[0] != b'/' && go(&p[1..], &s[1..]),
            Some(c) => s.first() == Some(c) && go(&p[1..], &s[1..]),
        }
    }
    let pattern = pattern.trim().trim_start_matches("./").replace('\\', "/");
    go(pattern.as_bytes(), path.as_bytes())
}

fn manifest_path(paths: &Paths, instance_id: &str, layer: Option<&Layer>) -> std::path::PathBuf {
    match layer {
        Some(_) => paths.base_manifest(instance_id),
        None => paths.modpack_manifest(instance_id),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn sync_pack(
    paths: &Paths,
    instance_id: &str,
    pack: &PackSource,
    optional: &OptionalSet,
    concurrency: usize,
    modrinth: &Modrinth,
    cf: Option<&Curseforge>,
    cancel: &dyn Fn() -> bool,
    progress: Progress,
) -> Result<PackResult> {
    sync_layer(paths, instance_id, pack, optional, concurrency, modrinth, cf, None, cancel, progress)
}

#[allow(clippy::too_many_arguments)]
pub fn sync_layer(
    paths: &Paths,
    instance_id: &str,
    pack: &PackSource,
    optional: &OptionalSet,
    concurrency: usize,
    modrinth: &Modrinth,
    cf: Option<&Curseforge>,
    layer: Option<&Layer>,
    cancel: &dyn Fn() -> bool,
    progress: Progress,
) -> Result<PackResult> {
    match pack {
        PackSource::Modrinth { version_id, .. } => {
            let rv = modrinth
                .resolve_version(version_id)?
                .ok_or_else(|| CoreError::Modpack("Modpack version not found".to_string()))?;
            mrpack::sync(paths, instance_id, &rv.url, version_id, optional, concurrency, modrinth, layer, cancel, progress)
        }
        PackSource::Curseforge {
            project_id,
            file_id,
        } => {
            let cf = cf.ok_or_else(|| {
                CoreError::Modpack("A CurseForge API key is required".to_string())
            })?;
            let rv = cf
                .resolve_version(project_id, file_id)?
                .ok_or_else(|| CoreError::Modpack("Modpack file not found".to_string()))?;
            curseforge::sync(
                paths, instance_id, &rv.url, project_id, file_id, optional, concurrency, cf,
                modrinth, layer, cancel, progress,
            )
        }
        _ => Err(CoreError::Modpack(
            "This instance has no downloadable modpack".to_string(),
        )),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn install_file(
    paths: &Paths,
    instance_id: &str,
    source: &str,
    bytes: Vec<u8>,
    optional: &OptionalSet,
    concurrency: usize,
    modrinth: &Modrinth,
    cf: Option<&Curseforge>,
    cancel: &dyn Fn() -> bool,
    progress: Progress,
) -> Result<PackResult> {
    if source == "curseforge" {
        let cf = cf.ok_or_else(|| {
            CoreError::Modpack("A CurseForge API key is required".to_string())
        })?;
        curseforge::install_bytes(paths, instance_id, "manual", bytes, optional, concurrency, cf, modrinth, None, cancel, progress)
    } else {
        mrpack::install_bytes(paths, instance_id, "manual", bytes, optional, concurrency, modrinth, None, cancel, progress)
    }
}

fn blocked_from_bytes(
    source: &str,
    bytes: &[u8],
    cf: Option<&Curseforge>,
) -> Result<Vec<BlockedMod>> {
    if source != "curseforge" {
        return Ok(Vec::new());
    }
    let cf = cf
        .ok_or_else(|| CoreError::Modpack("A CurseForge API key is required".to_string()))?;
    curseforge::blocked_bytes(bytes.to_vec(), cf)
}

pub fn preflight_file(
    source: &str,
    bytes: Vec<u8>,
    cf: Option<&Curseforge>,
) -> Result<Preflight> {
    let optional = inspect_bytes(source, bytes.clone(), cf)?;
    let blocked = blocked_from_bytes(source, &bytes, cf)?;
    Ok(Preflight { optional, blocked })
}

#[allow(clippy::too_many_arguments)]
pub fn preflight_remote(
    paths: &Paths,
    source: &str,
    project_id: &str,
    version_id: &str,
    modrinth: &Modrinth,
    cf: Option<&Curseforge>,
    cancel: &dyn Fn() -> bool,
    progress: Progress,
) -> Result<Preflight> {
    prune_archive_cache(&paths.modpack_cache_dir());

    let url = if source == "curseforge" {
        let cf = cf
            .ok_or_else(|| CoreError::Modpack("A CurseForge API key is required".to_string()))?;
        cf.resolve_version(project_id, version_id)?
            .ok_or_else(|| CoreError::Modpack("Modpack file not found".to_string()))?
            .url
    } else {
        modrinth
            .resolve_version(version_id)?
            .ok_or_else(|| CoreError::Modpack("Modpack version not found".to_string()))?
            .url
    };

    note(progress, SyncStage::Fetching, "download");
    let bytes = modrinth.download_progress(&url, cancel, &mut |current, total| {
        progress(SyncProgress {
            stage: SyncStage::Fetching,
            current,
            total,
            message: "download".to_string(),
        });
    })?;

    // Stash the archive so the install that follows this preflight reuses it
    // instead of downloading the same bytes a second time.
    cache_archive(&paths.modpack_archive_cache(source, version_id), &bytes);

    if cancel() {
        return Err(CoreError::Cancelled);
    }
    note(progress, SyncStage::Resolving, "optional");
    let optional = inspect_bytes(source, bytes.clone(), cf)?;

    if cancel() {
        return Err(CoreError::Cancelled);
    }
    note(progress, SyncStage::Resolving, "blocked");
    let blocked = blocked_from_bytes(source, &bytes, cf)?;

    note(progress, SyncStage::Done, "done");
    Ok(Preflight { optional, blocked })
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct ManualWant {
    pub filename: String,
    #[serde(default)]
    pub sha1: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct ManualPick {
    pub filename: String,
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

pub(crate) fn normalize_filename(name: &str) -> String {
    let decoded = name.replace("%20", " ").replace("%2B", "+").replace("%2b", "+");
    let lower = decoded.to_lowercase();
    let (stem, ext) = match lower.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && e.len() <= 8 => (s.to_string(), e.to_string()),
        _ => (lower.clone(), String::new()),
    };
    let stem = strip_copy_suffix(&stem);
    let keep = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    format!("{}.{}", keep(stem), keep(&ext))
}

fn strip_copy_suffix(stem: &str) -> &str {
    let t = stem.trim_end();
    if let Some(open) = t.rfind('(') {
        let inner = &t[open + 1..];
        if let Some(num) = inner.strip_suffix(')') {
            if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                return t[..open].trim_end();
            }
        }
    }
    t
}

fn cached_sha1(path: &Path, meta: &std::fs::Metadata) -> Option<String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    type Key = (std::path::PathBuf, u64, Option<std::time::SystemTime>);
    static CACHE: OnceLock<Mutex<HashMap<Key, String>>> = OnceLock::new();
    let key: Key = (path.to_path_buf(), meta.len(), meta.modified().ok());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(h) = cache.lock().ok()?.get(&key) {
        return Some(h.clone());
    }
    let hash = sha1_hex(&std::fs::read(path).ok()?);
    cache.lock().ok()?.insert(key, hash.clone());
    Some(hash)
}

const HASH_SCAN_MAX_BYTES: u64 = 512 * 1024 * 1024;
const HASH_SCAN_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(3 * 24 * 3600);

pub fn match_manual_file<'a>(path: &Path, wanted: &'a [ManualWant]) -> Option<&'a ManualWant> {
    let name = path.file_name()?.to_string_lossy().to_string();
    let norm = normalize_filename(&name);
    if let Some(w) = wanted
        .iter()
        .find(|w| normalize_filename(&w.filename) == norm)
        .filter(|w| validate_manual_file(path, w.sha1.as_deref()))
    {
        return Some(w);
    }
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > HASH_SCAN_MAX_BYTES {
        return None;
    }
    let hash = cached_sha1(path, &meta)?;
    wanted.iter().find(|w| {
        w.sha1
            .as_deref()
            .is_some_and(|h| !h.is_empty() && h.eq_ignore_ascii_case(&hash))
    })
}

pub fn scan_manual_mods(
    folders: &[String],
    wanted: &[ManualWant],
) -> std::collections::HashMap<String, String> {
    use std::collections::HashMap;
    let by_norm: HashMap<String, &ManualWant> = wanted
        .iter()
        .map(|w| (normalize_filename(&w.filename), w))
        .collect();
    let any_hash = wanted.iter().any(|w| w.sha1.as_deref().is_some_and(|h| !h.is_empty()));
    let now = std::time::SystemTime::now();
    let mut found: HashMap<String, String> = HashMap::new();
    let mut leftovers = Vec::new();
    for folder in folders {
        let Ok(entries) = std::fs::read_dir(folder) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if is_partial_download(&name) {
                continue;
            }
            if let Some(want) = by_norm.get(&normalize_filename(&name)) {
                if !found.contains_key(&want.filename)
                    && validate_manual_file(&path, want.sha1.as_deref())
                {
                    found.insert(want.filename.clone(), path.to_string_lossy().to_string());
                    continue;
                }
            }
            let recent = meta
                .modified()
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .is_none_or(|age| age <= HASH_SCAN_MAX_AGE);
            if any_hash && recent && meta.len() > 0 && meta.len() <= HASH_SCAN_MAX_BYTES {
                leftovers.push((path, meta));
            }
        }
    }
    for (path, meta) in leftovers {
        if found.len() == wanted.len() {
            break;
        }
        let Some(hash) = cached_sha1(&path, &meta) else { continue };
        if let Some(w) = wanted.iter().find(|w| {
            !found.contains_key(&w.filename)
                && w.sha1.as_deref().is_some_and(|h| h.eq_ignore_ascii_case(&hash))
        }) {
            found.insert(w.filename.clone(), path.to_string_lossy().to_string());
        }
    }
    found
}

fn is_partial_download(name: &str) -> bool {
    let lower = name.to_lowercase();
    [".crdownload", ".part", ".partial", ".download", ".tmp"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

pub fn validate_manual_file(path: &Path, expected_sha1: Option<&str>) -> bool {
    match std::fs::read(path) {
        Ok(bytes) => check_manual_bytes(&bytes, &path.to_string_lossy(), expected_sha1).is_ok(),
        Err(_) => false,
    }
}

pub(crate) fn check_manual_bytes(
    bytes: &[u8],
    filename: &str,
    expected_sha1: Option<&str>,
) -> std::result::Result<(), String> {
    if bytes.is_empty() {
        return Err("manual download is empty (0 bytes) — please download it again".to_string());
    }
    if let Some(sha1) = expected_sha1.filter(|h| !h.is_empty()) {
        if !sha1_hex(bytes).eq_ignore_ascii_case(sha1) {
            return Err(
                "manual download doesn't match the expected file — please download it again"
                    .to_string(),
            );
        }
    }
    let is_archive = filename
        .rsplit('.')
        .next()
        .map(|ext| ext.eq_ignore_ascii_case("jar") || ext.eq_ignore_ascii_case("zip"))
        .unwrap_or(false);
    if is_archive && open_zip(bytes.to_vec()).is_err() {
        return Err(
            "manual download is corrupt or incomplete — please download it again".to_string(),
        );
    }
    Ok(())
}

pub fn place_manual_mods(paths: &Paths, instance_id: &str, picks: &[ManualPick]) -> Result<()> {
    let game_dir = paths.instance_game_dir(instance_id);
    let mut skipped = Vec::new();
    for pick in picks {
        let Some(filename) = Path::new(&pick.filename).file_name() else { continue };
        let folder = match pick.folder.as_deref() {
            Some(f @ ("resourcepacks" | "shaderpacks")) => f,
            _ => "mods",
        };
        let Some(src) = pick.path.as_deref().filter(|p| !p.is_empty()) else {
            skipped.push(format!("{folder}/{}", filename.to_string_lossy()));
            continue;
        };
        let dir = game_dir.join(folder);
        std::fs::create_dir_all(&dir).map_err(|e| CoreError::io(&dir, e))?;
        let dest = dir.join(filename);
        std::fs::copy(src, &dest).map_err(|e| CoreError::io(&dest, e))?;
    }
    let manifest_path = paths.modpack_manifest(instance_id);
    let mut manifest = Manifest::load(&manifest_path)?;
    manifest.skipped = skipped;
    manifest.save(&manifest_path)?;
    Ok(())
}

pub(super) enum FileOutcome {
        AlreadyCurrent,
        Installed(String),
        Failed(String),
}

pub type OptionalSet = HashSet<String>;

pub fn optional_set(selection: &Option<Vec<String>>) -> OptionalSet {
    selection.iter().flatten().cloned().collect()
}

pub(crate) fn optional_key(optional: &OptionalSet) -> String {
    let mut ids: Vec<&str> = optional.iter().map(String::as_str).collect();
    ids.sort_unstable();
    ids.join("\n")
}

pub fn pinned_version(pack: &PackSource) -> Option<&str> {
    match pack {
        PackSource::Modrinth { version_id, .. } => Some(version_id),
        PackSource::Curseforge { file_id, .. } => Some(file_id),
        _ => None,
    }
}

pub fn with_version(pack: &PackSource, version: &str) -> PackSource {
    match pack {
        PackSource::Modrinth { project_id, .. } => PackSource::Modrinth {
            project_id: project_id.clone(),
            version_id: version.to_string(),
        },
        PackSource::Curseforge { project_id, .. } => PackSource::Curseforge {
            project_id: project_id.clone(),
            file_id: version.to_string(),
        },
        other => other.clone(),
    }
}

pub fn latest_version(
    pack: &PackSource,
    minecraft_version: &str,
    modrinth: &Modrinth,
    cf: &Curseforge,
) -> Result<Option<String>> {
    let mut versions = match pack {
        PackSource::Modrinth { project_id: Some(project_id), .. } => modrinth.project_versions(project_id)?,
        PackSource::Curseforge { project_id, .. } => {
            let mut files = cf.project_files(project_id)?;
            files.sort_by_key(|v| std::cmp::Reverse(v.version_id.parse::<u64>().unwrap_or(0)));
            files
        }
        _ => return Ok(None),
    };
    versions.retain(|v| v.game_versions.is_empty() || v.game_versions.iter().any(|g| g == minecraft_version));
    Ok(versions.into_iter().next().map(|v| v.version_id))
}

pub fn pack_api_url(pack: &PackSource) -> Option<&'static str> {
    match pack {
        PackSource::Modrinth { .. } => Some("https://api.modrinth.com/"),
        PackSource::Curseforge { .. } => Some("https://api.curseforge.com/"),
        _ => None,
    }
}

pub(crate) const MANUAL_REASON: &str = "manual download required (author disabled third-party downloads)";

pub fn is_installed(paths: &Paths, instance_id: &str, version_id: &str, optional: &OptionalSet) -> bool {
    let Ok(manifest) = Manifest::load(&paths.modpack_manifest(instance_id)) else {
        return false;
    };
    if manifest.pack_version.is_empty()
        || manifest.pack_version != version_id
        || manifest.failures.iter().any(|f| f.reason != MANUAL_REASON)
        || manifest.failed.len() != manifest.failures.len()
        || manifest.index_hash != optional_key(optional)
    {
        return false;
    }
    let game = paths.instance_game_dir(instance_id);
    manifest
        .files
        .keys()
        .all(|p| game.join(p).exists() || game.join(format!("{p}.disabled")).exists())
}

pub fn inspect_bytes(
    source: &str,
    bytes: Vec<u8>,
    cf: Option<&Curseforge>,
) -> Result<Vec<OptionalComponent>> {
    if source == "curseforge" {
        let cf = cf.ok_or_else(|| {
            CoreError::Modpack("A CurseForge API key is required".to_string())
        })?;
        curseforge::inspect_bytes(bytes, cf)
    } else {
        mrpack::inspect_bytes(bytes)
    }
}

pub fn inspect_remote(
    source: &str,
    project_id: &str,
    version_id: &str,
    modrinth: &Modrinth,
    cf: Option<&Curseforge>,
) -> Result<Vec<OptionalComponent>> {
    if source == "curseforge" {
        let cf = cf.ok_or_else(|| {
            CoreError::Modpack("A CurseForge API key is required".to_string())
        })?;
        let rv = cf
            .resolve_version(project_id, version_id)?
            .ok_or_else(|| CoreError::Modpack("Modpack file not found".to_string()))?;
        let bytes = modrinth.download(&rv.url)?;
        curseforge::inspect_bytes(bytes, cf)
    } else {
        let rv = modrinth
            .resolve_version(version_id)?
            .ok_or_else(|| CoreError::Modpack("Modpack version not found".to_string()))?;
        let bytes = modrinth.download(&rv.url)?;
        mrpack::inspect_bytes(bytes)
    }
}


fn open_zip(bytes: Vec<u8>) -> Result<zip::ZipArchive<Cursor<Vec<u8>>>> {
    zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| CoreError::Modpack(format!("open modpack archive: {e}")))
}

fn read_entry_string(archive: &mut zip::ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Result<String> {
    let mut file = archive
        .by_name(name)
        .map_err(|_| CoreError::Modpack(format!("modpack is missing {name}")))?;
    let mut s = String::new();
    file.read_to_string(&mut s)
        .map_err(|e| CoreError::Modpack(format!("read {name}: {e}")))?;
    Ok(s)
}

fn extract_overrides(
    archive: &mut zip::ZipArchive<Cursor<Vec<u8>>>,
    prefix: &str,
    game_dir: &Path,
    manifest: &mut Manifest,
    layer: Option<&Layer>,
) -> Result<()> {
    let prefix = format!("{}/", prefix.trim_end_matches('/'));
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| CoreError::Modpack(format!("read archive entry: {e}")))?;
        if entry.is_dir() {
            continue;
        }
        let Some(name) = entry.enclosed_name().map(|p| p.to_string_lossy().to_string()) else {
            continue;
        };
        let Some(rel) = name.strip_prefix(&prefix) else {
            continue;
        };
        if rel.is_empty() || layer.is_some_and(|l| l.skips(rel)) {
            continue;
        }
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|e| CoreError::Modpack(format!("read {name}: {e}")))?;
        write_tracked(game_dir, rel, &bytes, manifest)?;
        record_content(manifest, rel, "local", None, None);
    }
    Ok(())
}

pub(super) fn record_content(
    manifest: &mut Manifest,
    rel: &str,
    source: &str,
    modrinth: Option<(String, String)>,
    curseforge: Option<(i64, i64)>,
) {
    let folder = rel.split('/').next().unwrap_or("");
    if !matches!(folder, "mods" | "resourcepacks" | "shaderpacks") {
        return;
    }
    if !(rel.ends_with(".jar") || rel.ends_with(".zip")) {
        return;
    }
    if manifest.mods.iter().any(|m| m.path == rel) {
        return;
    }
    let filename = rel.rsplit('/').next().unwrap_or(rel).to_string();
    let (modrinth_id, modrinth_version) = match modrinth {
        Some((p, v)) => (Some(p), Some(v)),
        None => (None, None),
    };
    let (curseforge_id, curseforge_file) = match curseforge {
        Some((p, f)) => (Some(p), Some(f)),
        None => (None, None),
    };
    manifest.mods.push(ManagedMod {
        name: filename.clone(),
        filename,
        path: rel.to_string(),
        side: "client".to_string(),
        category: folder.to_string(),
        modrinth_id,
        modrinth_version,
        source: source.to_string(),
        curseforge_id,
        curseforge_file,
    });
}

fn write_bytes(game_dir: &Path, rel: &str, bytes: &[u8]) -> Result<()> {
    let dest = packwiz::safe_join(game_dir, rel)
        .ok_or_else(|| CoreError::Modpack(format!("unsafe file path in pack: {rel}")))?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| CoreError::io(parent, e))?;
    }
    std::fs::write(&dest, bytes).map_err(|e| CoreError::io(&dest, e))
}

fn write_tracked(game_dir: &Path, rel: &str, bytes: &[u8], manifest: &mut Manifest) -> Result<()> {
    write_bytes(game_dir, rel, bytes)?;
    manifest.files.insert(
        rel.to_string(),
        FileRecord {
            hash: sha512_hex(bytes),
            hash_format: "sha512".to_string(),
        },
    );
    Ok(())
}

pub(super) fn side_label(client: &str, server: &str) -> String {
    let client_ok = client != "unsupported";
    let server_ok = server != "unsupported";
    match (client_ok, server_ok) {
        (true, false) => "client",
        (false, true) => "server",
        _ => "both",
    }
    .to_string()
}

fn already_current(game_dir: &Path, rel: &str, expected: Option<&str>) -> bool {
    let Some(expected) = expected else {
        return false;
    };
    let Some(path) = packwiz::safe_join(game_dir, rel) else {
        return false;
    };
    match std::fs::read(&path) {
        Ok(bytes) => !bytes.is_empty() && sha512_hex(&bytes).eq_ignore_ascii_case(expected),
        Err(_) => false,
    }
}

fn cleanup_stale(game_dir: &Path, old: &Manifest, new: &Manifest, layer: Option<&Layer>) {
    for path in old.files.keys() {
        if !new.files.contains_key(path) && !layer.is_some_and(|l| l.owns(path)) {
            if let Some(full) = packwiz::safe_join(game_dir, path) {
                let _ = std::fs::remove_file(full);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_check_needs_same_version_options_and_files() {
        let root = std::env::temp_dir().join(format!("bw-installed-{}", std::process::id()));
        let paths = Paths::with_root(&root);
        let game = paths.instance_game_dir("p");
        std::fs::create_dir_all(game.join("mods")).unwrap();
        std::fs::write(game.join("mods/a.jar"), b"a").unwrap();
        std::fs::write(game.join("mods/b.jar.disabled"), b"b").unwrap();
        let mut optional = OptionalSet::new();
        optional.insert("x".into());
        let mut m = Manifest { pack_version: "42".into(), complete: true, index_hash: optional_key(&optional), ..Manifest::default() };
        for f in ["mods/a.jar", "mods/b.jar"] {
            m.files.insert(f.into(), FileRecord { hash: String::new(), hash_format: "sha1".into() });
        }
        std::fs::create_dir_all(paths.modpack_manifest("p").parent().unwrap()).unwrap();
        m.save(&paths.modpack_manifest("p")).unwrap();

        assert!(is_installed(&paths, "p", "42", &optional));
        m.failed = vec!["mods/c.jar".into()];
        m.failures = vec![packwiz::FileFailure { path: "mods/c.jar".into(), reason: MANUAL_REASON.into() }];
        m.save(&paths.modpack_manifest("p")).unwrap();
        assert!(is_installed(&paths, "p", "42", &optional));
        m.failures[0].reason = "timed out".into();
        m.save(&paths.modpack_manifest("p")).unwrap();
        assert!(!is_installed(&paths, "p", "42", &optional));
        m.failures[0].reason = MANUAL_REASON.into();
        m.save(&paths.modpack_manifest("p")).unwrap();
        assert!(!is_installed(&paths, "p", "43", &optional));
        assert!(!is_installed(&paths, "p", "42", &OptionalSet::new()));
        std::fs::remove_file(game.join("mods/a.jar")).unwrap();
        assert!(!is_installed(&paths, "p", "42", &optional));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn normalizes_browser_renamed_files() {
        let want = normalize_filename("Better Leaves 1.21 [v9.2].zip");
        for got in [
            "Better Leaves 1.21 [v9.2].zip",
            "Better+Leaves+1.21+[v9.2].zip",
            "Better_Leaves_1.21_[v9.2].zip",
            "Better%20Leaves%201.21%20[v9.2].zip",
            "better leaves 1.21 [v9.2] (1).zip",
        ] {
            assert_eq!(normalize_filename(got), want, "{got}");
        }
        assert_ne!(normalize_filename("Better Leaves.jar"), normalize_filename("Better Leaves.zip"));
    }

    #[test]
    fn matches_manual_file_by_hash_when_name_differs() {
        let dir = std::env::temp_dir().join(format!("bw-manual-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("totally different name.txt");
        std::fs::write(&path, b"shader options").unwrap();
        let wanted = vec![ManualWant {
            filename: "Complementary Shaders.txt".into(),
            sha1: Some(sha1_hex(b"shader options")),
        }];
        assert_eq!(
            match_manual_file(&path, &wanted).map(|w| w.filename.as_str()),
            Some("Complementary Shaders.txt")
        );
        let found = scan_manual_mods(&[dir.to_string_lossy().to_string()], &wanted);
        assert_eq!(found.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_empty_manual_download() {
        assert!(check_manual_bytes(&[], "mod.jar", None).is_err());
    }

    #[test]
    fn rejects_hash_mismatch_manual_download() {
        let zip = minimal_zip();
        let bad = sha1_hex(b"different");
        assert!(check_manual_bytes(&zip, "mod.jar", Some(&bad)).is_err());
        let good = sha1_hex(&zip);
        assert!(check_manual_bytes(&zip, "mod.jar", Some(&good)).is_ok());
    }

    #[test]
    fn rejects_corrupt_archive_but_allows_non_archive() {
        assert!(check_manual_bytes(b"not a zip", "mod.jar", None).is_err());
        assert!(check_manual_bytes(b"some text", "notes.txt", None).is_ok());
    }

    fn minimal_zip() -> Vec<u8> {
        use std::io::Write;
        let mut buf = Vec::new();
        {
            let mut w = zip::ZipWriter::new(Cursor::new(&mut buf));
            w.start_file::<_, ()>("a.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(b"hi").unwrap();
            w.finish().unwrap();
        }
        buf
    }

    #[test]
    fn prettifies_mod_filenames() {
        assert_eq!(prettify_name("mods/iris-1.7.6+mc1.20.1.jar"), "Iris");
        assert_eq!(prettify_name("mods/bobby-5.0.1.jar"), "Bobby");
                assert_eq!(
            prettify_name("mods/AmbientSounds_FABRIC_v6.1.11_mc1.20.1.jar"),
            "AmbientSounds"
        );
        assert_eq!(
            prettify_name("mods/skinlayers3d-fabric-1.9.2-mc1.20.1.jar"),
            "Skinlayers3d"
        );
                assert_eq!(prettify_name("mods/cool_mod.jar"), "Cool Mod");
    }

    #[test]
    fn side_label_collapses_env_pairs() {
        assert_eq!(side_label("optional", "unsupported"), "client");
        assert_eq!(side_label("unsupported", "required"), "server");
        assert_eq!(side_label("required", "required"), "both");
        assert_eq!(side_label("", ""), "both");
    }

    #[test]
    fn optional_set_from_selection() {
        assert!(optional_set(&None).is_empty());
        assert!(optional_set(&Some(vec![])).is_empty());
        let set = optional_set(&Some(vec!["a".into(), "b".into()]));
        assert!(set.contains("a") && set.contains("b") && set.len() == 2);
    }

            #[test]
    #[ignore = "network: downloads the steam-n-rails modpack from modrinth.com"]
    fn steam_n_rails_has_eight_optional() {
        let cache = std::env::temp_dir().join("bw-test-mr-cache");
        let modrinth = packwiz::Installer::new().modrinth(&cache);
        let versions = modrinth.project_versions("steam-n-rails-modpack").unwrap();
        let latest = versions.first().expect("pack has versions");
        let comps = inspect_remote(
            "modrinth",
            "steam-n-rails-modpack",
            &latest.version_id,
            &modrinth,
            None,
        )
        .unwrap();
        assert_eq!(comps.len(), 8, "steam-n-rails ships 8 optional client mods");
        assert!(comps.iter().all(|c| !c.default), "all opt-in by default");
        assert!(comps.iter().any(|c| c.name == "Iris"));
    }

            #[test]
    #[ignore = "network: installs the steam-n-rails modpack from modrinth.com"]
    fn install_respects_optional_selection() {
        let tmp = std::env::temp_dir().join(format!("bw-test-install-{}", std::process::id()));
        let paths = crate::paths::Paths::with_root(&tmp);
        let cache = tmp.join("cache");
        let modrinth = packwiz::Installer::new().modrinth(&cache);

        let versions = modrinth.project_versions("steam-n-rails-modpack").unwrap();
        let vid = versions.first().unwrap().version_id.clone();

                let comps =
            inspect_remote("modrinth", "steam-n-rails-modpack", &vid, &modrinth, None).unwrap();
        let iris = comps.iter().find(|c| c.name == "Iris").unwrap().id.clone();
        let chosen: OptionalSet = std::iter::once(iris.clone()).collect();

        let pack = PackSource::Modrinth {
            project_id: Some("steam-n-rails-modpack".into()),
            version_id: vid.clone(),
        };
        sync_pack(
            &paths,
            "test-inst",
            &pack,
            &chosen,
            8,
            &modrinth,
            None,
            &|| false,
            &mut |_| {},
        )
        .unwrap();

        let game_dir = paths.instance_game_dir("test-inst");
        assert!(game_dir.join(&iris).exists(), "selected optional Iris installed");
        for c in &comps {
            if c.id != iris {
                assert!(
                    !game_dir.join(&c.id).exists(),
                    "unselected optional {} must be skipped",
                    c.id
                );
            }
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

#[cfg(test)]
mod packs_more {
    use super::{capitalize_first, optional_set, prettify_name};

    #[test]
    fn capitalize_first_basic() {
        assert_eq!(capitalize_first("foo"), "Foo");
        assert_eq!(capitalize_first("f"), "F");
        assert_eq!(capitalize_first(""), "");
        assert_eq!(capitalize_first("ABC"), "ABC");
        assert_eq!(capitalize_first("123"), "123");
    }

    #[test]
    fn prettify_strips_loader_and_version_noise() {
        assert_eq!(prettify_name("mods/sodium-fabric-0.5.8+mc1.21.jar"), "Sodium");
        assert_eq!(prettify_name("jei_1.21.1-19.0.0.jar"), "Jei");
        assert_eq!(prettify_name("create-1.20.1-0.5.1.f.jar"), "Create");
    }

    #[test]
    fn prettify_keeps_clean_names() {
        assert_eq!(prettify_name("iris.jar"), "Iris");
        assert_eq!(prettify_name("Some Cool Mod.jar"), "Some Cool Mod");
        assert_eq!(prettify_name("my_cool_mod.jar"), "My Cool Mod");
    }

    #[test]
    fn prettify_handles_zip_and_no_extension() {
        assert_eq!(prettify_name("packs/Faithful.zip"), "Faithful");
        assert_eq!(prettify_name("MyMod"), "MyMod");
    }

    #[test]
    fn prettify_takes_last_path_segment() {
        assert_eq!(prettify_name("a/b/c/cool-mod.jar"), "Cool Mod");
    }

    #[test]
    fn optional_set_none_is_empty() {
        assert!(optional_set(&None).is_empty());
    }

    #[test]
    fn optional_set_collects_ids() {
        let set = optional_set(&Some(vec!["a".to_string(), "b".to_string(), "a".to_string()]));
        assert_eq!(set.len(), 2);
        assert!(set.contains("a"));
        assert!(set.contains("b"));
    }
}
