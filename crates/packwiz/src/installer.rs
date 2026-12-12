use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256, Sha512};

use crate::curseforge::{self, Curseforge};
use crate::error::{PackwizError, Result};
use crate::manifest::{FileFailure, FileRecord, ManagedMod, Manifest};
use crate::model::{Index, MetaFile, Pack};
use crate::modrinth::Modrinth;
use crate::{Side, SyncOptions, SyncProgress, SyncStage};

struct Planned {
    dest: String,
    url: String,
    hash: String,
    hash_format: String,
    preserve: bool,
    meta: Option<ManagedMod>,
}

fn plan_metadata_quality(planned: &Planned) -> u8 {
    match &planned.meta {
        Some(meta)
            if meta.modrinth_id.is_some()
                || meta.curseforge_id.is_some()
                || !meta.source.is_empty() => 2,
        Some(_) => 1,
        None => 0,
    }
}

/// A malformed or older shared export can contain both a metafile and an
/// override that resolve to the same destination. Downloading both races two
/// writers and records duplicate content. Keep one destination, preferring the
/// entry that carries provider/version metadata.
fn deduplicate_plan(plan: Vec<Planned>) -> Vec<Planned> {
    let mut positions = HashMap::<String, usize>::new();
    let mut unique = Vec::<Planned>::with_capacity(plan.len());
    for planned in plan {
        if let Some(&position) = positions.get(&planned.dest) {
            if plan_metadata_quality(&planned) > plan_metadata_quality(&unique[position]) {
                unique[position] = planned;
            }
        } else {
            positions.insert(planned.dest.clone(), unique.len());
            unique.push(planned);
        }
    }
    unique
}

pub struct Installer {
    client: reqwest::blocking::Client,
        concurrency: usize,
    mirror: std::sync::Mutex<Option<std::sync::Arc<crate::mirror::Mirror>>>,
    mirror_failed: AtomicBool,
}

impl Default for Installer {
    fn default() -> Self {
        Self::new()
    }
}

impl Installer {
    pub fn new() -> Self {
        let client = reqwest::blocking::Client::builder()
            .user_agent("BrassworksLauncher/0.1 (+https://github.com/brassworks)")
            .connect_timeout(std::time::Duration::from_secs(8))
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .expect("build reqwest client");
        Self {
            client,
            concurrency: crate::DEFAULT_CONCURRENCY,
            mirror: std::sync::Mutex::new(None),
            mirror_failed: AtomicBool::new(false),
        }
    }

        pub fn with_concurrency(mut self, concurrency: usize) -> Self {
        self.concurrency = concurrency.max(1);
        self
    }

    pub fn modrinth(&self, cache_dir: impl Into<PathBuf>) -> Modrinth {
        Modrinth::new(self.client.clone(), cache_dir)
    }

    pub fn curseforge(
        &self,
        cache_dir: impl Into<PathBuf>,
        api_key: impl Into<String>,
    ) -> Curseforge {
        Curseforge::new(self.client.clone(), cache_dir, api_key)
    }


    fn send(&self, url: &str) -> Result<reqwest::blocking::Response> {
        crate::github::record(url);
        let resp = self.client.get(url).send().map_err(PackwizError::http)?;
        crate::github::observe(url, resp.status().as_u16(), resp.headers());
        if !resp.status().is_success() {
            return Err(PackwizError::Http(format!("GET {url} -> {}", resp.status())));
        }
        Ok(resp)
    }

    fn from_mirror(&self, url: &str) -> Option<Vec<u8>> {
        let mirror = self.mirror.lock().ok()?.clone()?;
        mirror.read(url)
    }

    fn ensure_mirror(&self, url: &str, stop: &AtomicBool) -> bool {
        let Some(archive) = crate::mirror::archive_for(url) else { return false };
        let Ok(mut slot) = self.mirror.lock() else { return false };
        if slot.as_ref().is_some_and(|m| m.prefix == archive.raw_prefix) {
            return true;
        }
        if self.mirror_failed.load(Ordering::Relaxed) {
            return false;
        }
        match crate::mirror::Mirror::fetch(&self.client, &archive, stop) {
            Ok(m) => {
                *slot = Some(std::sync::Arc::new(m));
                true
            }
            Err(_) => {
                self.mirror_failed.store(true, Ordering::Relaxed);
                false
            }
        }
    }

    fn wants_mirror(pack_url: &str, index: &Index, first_install: bool) -> bool {
        if crate::mirror::archive_for(pack_url).is_none() {
            return false;
        }
        let requests = index.files.len();
        let github = crate::github::is_github(pack_url);
        (first_install && requests >= MIRROR_FIRST_INSTALL_MIN)
            || (github && crate::github::would_exceed(requests))
            || (!github && requests > MIRROR_UPDATE_MIN)
    }

    fn plan_mirror(&self, pack_url: &str, index: &Index, first_install: bool) -> bool {
        Self::wants_mirror(pack_url, index, first_install)
            && self.ensure_mirror(pack_url, &AtomicBool::new(false))
    }

    fn load_pack_and_index(&self, pack_url: &str, first_install: bool) -> Result<(Pack, String, Index, MirrorGuard<'_>)> {
        let guard = MirrorGuard(self);
        let pack = self.fetch_pack(pack_url)?;
        let index_url = join_url(&base_url(pack_url), &pack.index.file);
        let index_text = self.get_text(&index_url)?;
        let index: Index = toml::from_str(&index_text).map_err(|e| PackwizError::toml("index.toml", e))?;
        if !self.plan_mirror(pack_url, &index, first_install) {
            return Ok((pack, index_text, index, guard));
        }
        let Ok(pack2) = self.fetch_pack(pack_url) else { return Ok((pack, index_text, index, guard)) };
        let index_url = join_url(&base_url(pack_url), &pack2.index.file);
        match self.get_text(&index_url).ok().and_then(|t| toml::from_str::<Index>(&t).ok().map(|i| (t, i))) {
            Some((text, idx)) => Ok((pack2, text, idx, guard)),
            None => Ok((pack, index_text, index, guard)),
        }
    }

    fn clear_mirror(&self) {
        if let Ok(mut slot) = self.mirror.lock() {
            *slot = None;
        }
        self.mirror_failed.store(false, Ordering::Relaxed);
    }

    fn rate_limit_fallback(&self, url: &str, err: &PackwizError, stop: &AtomicBool) -> Option<Vec<u8>> {
        let limited = matches!(err, PackwizError::Http(m) if m.ends_with("429 Too Many Requests") || m.contains("-> 403"))
            || (crate::github::is_github(url) && crate::github::is_blocked());
        if !limited || !self.ensure_mirror(url, stop) {
            return None;
        }
        self.from_mirror(url)
    }

    fn fetch_bytes(&self, url: &str, stop: &AtomicBool) -> Result<Vec<u8>> {
        if let Some(path) = local_path(url) {
            return std::fs::read(&path).map_err(|e| PackwizError::io(path.display().to_string(), e));
        }
        if let Some(bytes) = self.from_mirror(url) {
            return Ok(bytes);
        }
        match self.http_bytes(url, stop) {
            Ok(b) => Ok(b),
            Err(e) => self.rate_limit_fallback(url, &e, stop).ok_or(e),
        }
    }

    fn get_text(&self, url: &str) -> Result<String> {
        let bytes = self.fetch_bytes(url, &AtomicBool::new(false))?;
        String::from_utf8(bytes).map_err(|e| PackwizError::Other(format!("{url}: {e}")))
    }

    fn fetch_verified(&self, url: &str, file: &str, format: &str, hash: &str, stop: &AtomicBool) -> Result<Vec<u8>> {
        if let Some(bytes) = self.from_mirror(url) {
            if hash.is_empty() || verify_hash(file, format, hash, &bytes).is_ok() {
                return Ok(bytes);
            }
        }
        let bytes = match self.http_bytes(url, stop) {
            Ok(b) => b,
            Err(e) => self.rate_limit_fallback(url, &e, stop).ok_or(e)?,
        };
        if !hash.is_empty() {
            verify_hash(file, format, hash, &bytes)?;
        }
        Ok(bytes)
    }

    fn fetch_metafiles(&self, base: &str, index: &Index, paths: &[String]) -> Result<Vec<MetaFile>> {
        let entries: std::collections::HashMap<&str, &crate::IndexFile> =
            index.files.iter().map(|f| (f.file.as_str(), f)).collect();
        crate::parallel_run(
            paths,
            self.concurrency,
            || false,
            |path, stop| {
                let url = join_url(base, path);
                let (hash, format) = entries
                    .get(path.as_str())
                    .map(|e| (e.hash.as_str(), e.hash_format.as_deref().unwrap_or(&index.hash_format)))
                    .unwrap_or(("", ""));
                let bytes = if let Some(p) = local_path(&url) {
                    std::fs::read(&p).map_err(|e| PackwizError::io(p.display().to_string(), e))?
                } else {
                    self.fetch_verified(&url, path, format, hash, stop)?
                };
                let text = String::from_utf8_lossy(&bytes);
                toml::from_str::<MetaFile>(&text).map_err(|e| PackwizError::toml(path.clone(), e))
            },
            |_, _, _| {},
        )
        .into_iter()
        .collect()
    }

    fn get_bytes(&self, url: &str) -> Result<Vec<u8>> {
        self.fetch_bytes(url, &AtomicBool::new(false))
    }

    fn http_bytes(&self, url: &str, stop: &AtomicBool) -> Result<Vec<u8>> {
        use std::io::Read;
        if stop.load(Ordering::Relaxed) {
            return Err(PackwizError::Cancelled);
        }
        let mut resp = self.send(url)?;
        let mut buf = Vec::with_capacity(resp.content_length().unwrap_or(0) as usize);
        let mut chunk = [0u8; 65536];
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(PackwizError::Cancelled);
            }
            match resp.read(&mut chunk).map_err(PackwizError::http)? {
                0 => break,
                n => buf.extend_from_slice(&chunk[..n]),
            }
        }
        Ok(buf)
    }

    pub fn fetch_extension(&self, pack_url: &str, name: &str) -> Result<Option<String>> {
        let url = format!("{}{name}", base_url(pack_url));
        if let Some(path) = local_path(&url) {
            return match std::fs::read_to_string(&path) {
                Ok(text) => Ok(Some(text)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(PackwizError::io(path.display().to_string(), e)),
            };
        }
        if let Some(bytes) = self.from_mirror(&url) {
            return Ok(Some(String::from_utf8_lossy(&bytes).into_owned()));
        }
        crate::github::record(&url);
        let resp = self.client.get(&url).send().map_err(PackwizError::http)?;
        crate::github::observe(&url, resp.status().as_u16(), resp.headers());
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(PackwizError::Http(format!("GET {url} -> {}", resp.status())));
        }
        resp.text().map(Some).map_err(PackwizError::http)
    }

    pub fn fetch_pack(&self, pack_url: &str) -> Result<Pack> {
        let text = self.get_text(pack_url)?;
        toml::from_str(&text).map_err(|e| PackwizError::toml("pack.toml", e))
    }

    pub fn pack_icon_url(pack_url: &str) -> String {
        format!("{}icon.png", base_url(pack_url))
    }

    pub fn local_icon_path(pack_url: &str) -> Option<std::path::PathBuf> {
        let path = local_path(&Self::pack_icon_url(pack_url))?;
        path.exists().then_some(path)
    }

    pub fn find_pack_icon(&self, pack_url: &str) -> Option<String> {
        let url = Self::pack_icon_url(pack_url);
        let resp = self.send(&url).ok()?;
        let looks_image = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|ct| ct.starts_with("image/"))
            .unwrap_or(true);
        if !looks_image {
            return None;
        }
        Some(url)
    }

    pub fn github_pack_branches(&self, repo_url: &str) -> Result<Vec<PackwizBranch>> {
        let GithubRepo { owner, repo, spec } = parse_github_repo(repo_url)
            .ok_or_else(|| PackwizError::Http(format!("not a GitHub repo URL: {repo_url}")))?;

        let api = format!("https://api.github.com/repos/{owner}/{repo}/branches?per_page=100");
        crate::github::record(&api);
        let resp = self
            .client
            .get(&api)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send()
            .map_err(PackwizError::http)?;
        crate::github::observe(&api, resp.status().as_u16(), resp.headers());
        if !resp.status().is_success() {
            return Err(PackwizError::Http(format!(
                "GitHub branches {api} -> {}",
                resp.status()
            )));
        }
        let branches: serde_json::Value = resp.json().map_err(PackwizError::http)?;
        let names: Vec<String> = branches
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|b| b.get("name").and_then(|n| n.as_str()).map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        let path = resolve_path(spec.as_deref(), &names);
        let prefix = if path.is_empty() {
            String::new()
        } else {
            format!("{path}/")
        };
        let mut out = Vec::new();
        for name in names {
            let pack_url = format!(
                "https://raw.githubusercontent.com/{owner}/{repo}/{name}/{prefix}pack.toml"
            );
            if self.send(&pack_url).is_ok() {
                out.push(PackwizBranch { name, pack_url });
            }
        }
        Ok(out)
    }

    pub fn update_available(pack: &Pack, index_hash: &str, manifest: &Manifest) -> bool {
        manifest.pack_version != pack.version || manifest.index_hash != index_hash
    }


    pub fn sync(
        &self,
        opts: &SyncOptions,
        force: bool,
        cancel: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(SyncProgress),
    ) -> Result<Manifest> {
        let old = Manifest::load(&opts.manifest_path)?;

        let _mirror = MirrorGuard(self);
        emit(progress, SyncStage::Fetching, 0, 0, "Fetching pack.toml");
        let mut pack = self.fetch_pack(&opts.pack_url)?;

        let base = base_url(&opts.pack_url);
        let index_url = join_url(&base, &pack.index.file);
        emit(progress, SyncStage::Fetching, 0, 0, "Fetching index.toml");
        let index_text = self.get_text(&index_url)?;
        let mut index_hash = hex_digest("sha256", index_text.as_bytes());

                                                let selection_matches =
            flavors_match(&opts.flavors, &old.flavors) && optional_matches(&opts.optional, &old.optional);
        if !force
            && old.complete
            && !old.pack_version.is_empty()
            && old.pack_version == pack.version
            && old.index_hash == index_hash
            && selection_matches
        {
            emit(progress, SyncStage::Done, 0, 0, "Modpack up to date");
            return Ok(old);
        }

        let mut index: Index =
            toml::from_str(&index_text).map_err(|e| PackwizError::toml("index.toml", e))?;

        let first_install = old.files.is_empty();
        let mirrored = Self::wants_mirror(&opts.pack_url, &index, first_install) && {
            emit(progress, SyncStage::Fetching, 0, 0, "Downloading pack repository");
            self.ensure_mirror(&opts.pack_url, &AtomicBool::new(false))
        };
        if mirrored {
            if let Ok(p) = self.fetch_pack(&opts.pack_url) {
                if let Some((text, idx)) = self
                    .get_text(&join_url(&base, &p.index.file))
                    .ok()
                    .and_then(|t| toml::from_str::<Index>(&t).ok().map(|i| (t, i)))
                {
                    pack = p;
                    index_hash = hex_digest("sha256", text.as_bytes());
                    index = idx;
                }
            }
        }

                                let unsup_toml = if opts.unsup {
            if let Some(spec) = opts.public_key.as_deref().filter(|s| !s.trim().is_empty()) {
                emit(progress, SyncStage::Fetching, 0, 0, "Verifying signature");
                let key = crate::unsup::PublicKey::parse(spec)?;
                let pack_bytes = self.get_bytes(&opts.pack_url)?;
                let sig = self.get_bytes(&join_url(&base, "unsup.sig"))?;
                if !key.verify(&pack_bytes, &sig) {
                    return Err(PackwizError::Other(
                        "unsup.sig does not match the configured public key — refusing to install"
                            .to_string(),
                    ));
                }
            }
            match self.get_text(&join_url(&base, "unsup.toml")) {
                Ok(text) => {
                    toml::from_str(&text).map_err(|e| PackwizError::toml("unsup.toml", e))?
                }
                Err(_) => crate::unsup::UnsupToml::default(),
            }
        } else {
            crate::unsup::UnsupToml::default()
        };

                let metafile_paths: Vec<String> = index
            .files
            .iter()
            .filter(|f| f.metafile)
            .map(|f| f.file.clone())
            .collect();
        emit(
            progress,
            SyncStage::Resolving,
            0,
            metafile_paths.len() as u64,
            format!("Reading {} mods", metafile_paths.len()),
        );
        if cancel() {
            return Err(PackwizError::Cancelled);
        }
        let mut metas: std::collections::HashMap<String, MetaFile> = metafile_paths
            .iter()
            .cloned()
            .zip(self.fetch_metafiles(&base, &index, &metafile_paths)?)
            .collect();

                                let unsup_resolution = if opts.unsup {
            let refs: Vec<crate::unsup::MetafileRef> = metafile_paths
                .iter()
                .filter_map(|p| metas.get(p).map(|m| crate::unsup::MetafileRef::new(p.clone(), m)))
                .collect();
            Some(crate::unsup::resolve(&unsup_toml, &refs))
        } else {
            None
        };

        let mut plan: Vec<Planned> = Vec::with_capacity(index.files.len());
                        let mut selected_optional: Vec<String> = Vec::new();

        for entry in &index.files {
            if cancel() {
                return Err(PackwizError::Cancelled);
            }
            if entry.metafile {
                let Some(meta) = metas.remove(&entry.file) else {
                    continue;
                };

                if !opts.side.wants(&meta.side) {
                    continue;
                }

                if opts.unsup {
                    let flavors = unsup_resolution
                        .as_ref()
                        .and_then(|r| r.metafile_flavors.get(&entry.file))
                        .cloned()
                        .unwrap_or_default();
                    if !opts.keep_all_flavors
                        && !crate::unsup::keep_metafile(&flavors, &opts.flavors)
                    {
                        continue;
                    }
                } else if let Some(opt) = meta.option.as_ref().filter(|o| o.optional) {
                                        if !opts.optional.wants(&entry.file, opt.default) {
                        continue;
                    }
                    selected_optional.push(entry.file.clone());
                }

                let dest = sibling_path(&entry.file, &meta.filename);
                let category = top_dir(&dest);
                let modrinth = meta.update.as_ref().and_then(|u| u.modrinth.as_ref());
                let modrinth_id = modrinth.map(|m| m.mod_id.clone());
                let modrinth_version = modrinth
                    .map(|m| m.version.clone())
                    .filter(|v| !v.is_empty());
                let cf = meta.update.as_ref().and_then(|u| u.curseforge.as_ref());

                let url = match meta.download.url.clone() {
                    Some(url) => url,
                    None => match cf.filter(|c| c.file_id != 0) {
                        Some(c) => curseforge::cdn_url(c.file_id, &meta.filename),
                        None => continue,
                    },
                };

                let (source, curseforge_id, curseforge_file) = if cf.is_some() {
                    let c = cf.unwrap();
                    ("curseforge".to_string(), Some(c.project_id), Some(c.file_id))
                } else if modrinth_id.is_some() {
                    ("modrinth".to_string(), None, None)
                } else {
                    (String::new(), None, None)
                };

                plan.push(Planned {
                    dest: dest.clone(),
                    url,
                    hash: meta.download.hash.clone(),
                    hash_format: meta.download.hash_format.clone(),
                    preserve: false,
                    meta: Some(ManagedMod {
                        name: meta.name,
                        filename: meta.filename,
                        path: dest,
                        side: meta.side,
                        category,
                        modrinth_id,
                        modrinth_version,
                        source,
                        curseforge_id,
                        curseforge_file,
                    }),
                });
            } else {
                let hash_format = entry
                    .hash_format
                    .clone()
                    .unwrap_or_else(|| index.hash_format.clone());
                let meta = content_override_meta(&entry.file);
                plan.push(Planned {
                    dest: entry.file.clone(),
                    url: join_url(&base, &entry.file),
                    hash: entry.hash.clone(),
                    hash_format,
                    preserve: entry.preserve,
                    meta,
                });
            }
        }

        let plan = deduplicate_plan(plan);

                        let need: Vec<bool> = crate::parallel_run(
            &plan,
            self.concurrency,
            || cancel(),
            |p, _stop| self.needs_download(opts, &old, p, force),
            |_, _, _| {},
        );

                let todo: Vec<usize> = (0..plan.len()).filter(|&i| need[i]).collect();
        let total = todo.len() as u64;
        let outcomes = crate::parallel_run(
            &todo,
            self.concurrency,
            || cancel(),
            |&i, stop| {
                if stop.load(Ordering::Relaxed) {
                    return Err(None);                 }
                self.download_one(&opts.game_dir, &plan[i], stop)
                    .map_err(|e| Some(short_error(&e)))
            },
            |done, total, j| {
                emit(
                    progress,
                    SyncStage::Downloading,
                    done,
                    total,
                    format!("Downloading {}", file_stem(&plan[todo[j]].dest)),
                );
            },
        );

        let mut failed: Vec<String> = Vec::new();
        let mut failures: Vec<FileFailure> = Vec::new();
        for (j, outcome) in outcomes.iter().enumerate() {
            if let Err(Some(reason)) = outcome {
                let path = plan[todo[j]].dest.clone();
                failed.push(path.clone());
                failures.push(FileFailure {
                    path,
                    reason: reason.clone(),
                });
            }
        }
        if cancel() {
            self.write_manifest(
                opts,
                &pack,
                &index_hash,
                &plan,
                &failed,
                &failures,
                &selected_optional,
            )?;
            return Err(PackwizError::Cancelled);
        }

        let kept: BTreeSet<&str> = plan.iter().map(|p| p.dest.as_str()).collect();
        let stale: Vec<String> = old
            .files
            .keys()
            .filter(|k| !kept.contains(k.as_str()))
            .cloned()
            .collect();
        if !stale.is_empty() {
            emit(
                progress,
                SyncStage::Cleaning,
                0,
                stale.len() as u64,
                "Removing old files",
            );
            for path in &stale {
                if let Some(full) = crate::safe_join(&opts.game_dir, path) {
                    let _ = std::fs::remove_file(&full);
                }
            }
        }

        let manifest = self.write_manifest(
            opts,
            &pack,
            &index_hash,
            &plan,
            &failed,
            &failures,
            &selected_optional,
        )?;

        let msg = if failed.is_empty() {
            "Modpack up to date".to_string()
        } else {
            format!("Modpack ready — {} file(s) could not be downloaded", failed.len())
        };
        emit(progress, SyncStage::Done, total, total, msg);
        Ok(manifest)
    }

                pub fn inspect_optional(
        &self,
        pack_url: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<OptionalMod>> {
        let (_pack, _text, index, _mirror) = self.load_pack_and_index(pack_url, true)?;
        let base = base_url(pack_url);

        let paths: Vec<String> = index
            .files
            .iter()
            .filter(|f| f.metafile)
            .map(|f| f.file.clone())
            .collect();
        if cancel() {
            return Err(PackwizError::Cancelled);
        }
        let metas = self.fetch_metafiles(&base, &index, &paths)?;

        let mut out = Vec::new();
        for (path, meta) in paths.iter().zip(metas) {
            if !Side::Client.wants(&meta.side) {
                continue;
            }
            if let Some(opt) = meta.option.as_ref().filter(|o| o.optional) {
                out.push(OptionalMod {
                    path: path.clone(),
                    name: meta.name.clone(),
                    description: opt.description.clone().filter(|d| !d.trim().is_empty()),
                    default: opt.default,
                    side: meta.side.clone(),
                    category: top_dir(&sibling_path(path, &meta.filename)),
                });
            }
        }
        Ok(out)
    }

                pub fn inspect_unsup(
        &self,
        pack_url: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<crate::unsup::FlavorGroup>> {
        let (pack, _text, index, _mirror) = self.load_pack_and_index(pack_url, true)?;
        let base = base_url(pack_url);

        let unsup_toml = if crate::unsup::detect(&pack).is_some() {
            match self.get_text(&join_url(&base, "unsup.toml")) {
                Ok(text) => {
                    toml::from_str(&text).map_err(|e| PackwizError::toml("unsup.toml", e))?
                }
                Err(_) => crate::unsup::UnsupToml::default(),
            }
        } else {
            crate::unsup::UnsupToml::default()
        };

        let paths: Vec<String> = index
            .files
            .iter()
            .filter(|f| f.metafile)
            .map(|f| f.file.clone())
            .collect();
        if cancel() {
            return Err(PackwizError::Cancelled);
        }
        let metafiles: Vec<crate::unsup::MetafileRef> = paths
            .iter()
            .zip(self.fetch_metafiles(&base, &index, &paths)?)
            .map(|(path, meta)| crate::unsup::MetafileRef::new(path.clone(), &meta))
            .collect();

        Ok(crate::unsup::resolve(&unsup_toml, &metafiles).groups)
    }

    fn download_one(&self, game_dir: &Path, p: &Planned, stop: &AtomicBool) -> Result<()> {
        const ATTEMPTS: usize = 3;
        let mut last = PackwizError::Other("download failed".into());
        for attempt in 0..ATTEMPTS {
            if stop.load(Ordering::Relaxed) {
                return Err(PackwizError::Cancelled);
            }
            let fetched = match local_path(&p.url) {
                Some(path) => std::fs::read(&path).map_err(|e| PackwizError::io(path.display().to_string(), e)),
                None => self.fetch_verified(&p.url, &p.dest, &p.hash_format, &p.hash, stop),
            };
            match fetched {
                Ok(bytes) => {
                    verify_hash(&p.dest, &p.hash_format, &p.hash, &bytes)?;
                    return write_file(game_dir, &p.dest, &bytes);
                }
                Err(e @ PackwizError::HashMismatch { .. }) => return Err(e),
                Err(PackwizError::Cancelled) => return Err(PackwizError::Cancelled),
                Err(e) => {
                    last = e;
                    if attempt + 1 < ATTEMPTS {
                        std::thread::sleep(std::time::Duration::from_millis(
                            400 * (attempt as u64 + 1),
                        ));
                    }
                }
            }
        }
        Err(last)
    }

    fn write_manifest(
        &self,
        opts: &SyncOptions,
        pack: &Pack,
        index_hash: &str,
        plan: &[Planned],
        failed: &[String],
        failures: &[FileFailure],
        optional: &[String],
    ) -> Result<Manifest> {
        let mut manifest = Manifest {
            pack_version: pack.version.clone(),
            index_hash: index_hash.to_string(),
            minecraft_version: pack.versions.minecraft.clone(),
            neoforge_version: pack.versions.neoforge.clone(),
            failed: failed.to_vec(),
            failures: failures.to_vec(),
            optional: optional.to_vec(),
            flavors: {
                let mut f: Vec<String> = opts.flavors.iter().cloned().collect();
                f.sort();
                f
            },
            ..Default::default()
        };
        let mut present = 0usize;
        for p in plan {
            if opts.game_dir.join(&p.dest).exists() {
                manifest.files.insert(
                    p.dest.clone(),
                    FileRecord {
                        hash: p.hash.clone(),
                        hash_format: p.hash_format.clone(),
                    },
                );
                present += 1;
            }
            if let Some(m) = &p.meta {
                manifest.mods.push(m.clone());
            }
        }
        manifest.complete = failed.is_empty() && present == plan.len();
        manifest
            .mods
            .sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        manifest.save(&opts.manifest_path)?;
        Ok(manifest)
    }

    fn needs_download(&self, opts: &SyncOptions, old: &Manifest, p: &Planned, force: bool) -> bool {
        let full = opts.game_dir.join(&p.dest);
        let exists = full.exists();
        if p.preserve && exists {
            return false;
        }
        if force {
            return true;
        }
        match old.files.get(&p.dest) {
            Some(rec) if rec.hash == p.hash && !p.hash.is_empty() && exists => false,
            _ => true,
        }
    }
}


const MIRROR_FIRST_INSTALL_MIN: usize = 20;
const MIRROR_UPDATE_MIN: usize = 150;

struct MirrorGuard<'a>(&'a Installer);

impl Drop for MirrorGuard<'_> {
    fn drop(&mut self) {
        self.0.clear_mirror();
    }
}

fn flavors_match(requested: &std::collections::HashSet<String>, recorded: &[String]) -> bool {
    requested.len() == recorded.len() && recorded.iter().all(|f| requested.contains(f))
}

fn optional_matches(requested: &crate::OptionalChoice, recorded: &[String]) -> bool {
    match requested {
        crate::OptionalChoice::Default => true,
        crate::OptionalChoice::Explicit(set) => {
            set.len() == recorded.len() && recorded.iter().all(|p| set.contains(p))
        }
    }
}

fn emit(
    progress: &mut dyn FnMut(SyncProgress),
    stage: SyncStage,
    current: u64,
    total: u64,
    message: impl Into<String>,
) {
    progress(SyncProgress {
        stage,
        current,
        total,
        message: message.into(),
    });
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct PackwizBranch {
    pub name: String,
    pub pack_url: String,
}

#[derive(Debug, Clone)]
pub struct OptionalMod {
        pub path: String,
    pub name: String,
    pub description: Option<String>,
    pub default: bool,
    pub side: String,
    pub category: String,
}

struct GithubRepo {
    owner: String,
    repo: String,
    spec: Option<String>,
}

fn parse_github_repo(input: &str) -> Option<GithubRepo> {
    let s = input.trim();
    let rest = s
        .strip_prefix("https://github.com/")
        .or_else(|| s.strip_prefix("http://github.com/"))
        .or_else(|| s.strip_prefix("github.com/"))
        .or_else(|| s.strip_prefix("https://raw.githubusercontent.com/"))
        .or_else(|| s.strip_prefix("http://raw.githubusercontent.com/"))?;
    let mut segs = rest.split('/').filter(|s| !s.is_empty());
    let owner = segs.next()?.to_string();
    let repo = segs.next()?.trim_end_matches(".git").to_string();
    if owner.is_empty() || repo.is_empty() {
        return None;
    }
    let tail: Vec<&str> = segs.collect();
    let spec = match tail.first() {
        Some(&"tree") | Some(&"blob") if tail.len() > 1 => Some(tail[1..].join("/")),
        Some(_) => Some(tail.join("/")),
        None => None,
    };
    Some(GithubRepo { owner, repo, spec })
}

fn resolve_path(spec: Option<&str>, branches: &[String]) -> String {
    let spec = match spec {
        Some(s) if !s.is_empty() => s.trim_matches('/'),
        _ => return String::new(),
    };
    let spec = spec.strip_suffix("/pack.toml").unwrap_or(spec);

    let mut best: Option<&str> = None;
    for b in branches {
        let matches = spec == b || spec.starts_with(&format!("{b}/"));
        if matches && best.map(|cur| b.len() > cur.len()).unwrap_or(true) {
            best = Some(b);
        }
    }
    let path = match best {
        Some(b) => spec.strip_prefix(b).unwrap_or("").trim_start_matches('/'),
        None => spec.split_once('/').map(|(_, rest)| rest).unwrap_or(""),
    };
    path.trim_matches('/').to_string()
}

fn base_url(url: &str) -> String {
    match url.rfind('/') {
        Some(i) => url[..=i].to_string(),
        None => String::new(),
    }
}

pub fn local_pack_url(pack_toml: &std::path::Path) -> String {
    let s = pack_toml.to_string_lossy().replace('\\', "/");
    if s.starts_with('/') {
        format!("file://{s}")
    } else {
        format!("file:///{s}")
    }
}

fn local_path(url: &str) -> Option<std::path::PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let decoded = percent_decode(rest);
    if cfg!(windows) {
        let trimmed = decoded.strip_prefix('/').unwrap_or(&decoded);
        Some(std::path::PathBuf::from(trimmed))
    } else {
        Some(std::path::PathBuf::from(decoded))
    }
}

pub(crate) fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let hex = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn join_url(base: &str, rel: &str) -> String {
    let encoded: Vec<String> = rel.split('/').map(encode_segment).collect();
    format!("{base}{}", encoded.join("/"))
}

fn encode_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for b in seg.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn sibling_path(meta_path: &str, filename: &str) -> String {
    match meta_path.rfind('/') {
        Some(i) => format!("{}/{}", &meta_path[..i], filename),
        None => filename.to_string(),
    }
}

fn content_override_meta(path: &str) -> Option<ManagedMod> {
    let category = top_dir(path);
    let is_content = matches!(category.as_str(), "mods" | "resourcepacks" | "shaderpacks");
    let is_archive = path.ends_with(".jar") || path.ends_with(".zip");
    if !is_content || !is_archive {
        return None;
    }
    let filename = file_stem(path).to_string();
    Some(ManagedMod {
        name: filename.clone(),
        filename,
        path: path.to_string(),
        side: "both".to_string(),
        category,
        modrinth_id: None,
        modrinth_version: None,
        source: String::new(),
        curseforge_id: None,
        curseforge_file: None,
    })
}

fn top_dir(path: &str) -> String {
    match path.find('/') {
        Some(i) => path[..i].to_string(),
        None => String::new(),
    }
}

fn file_stem(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn short_error(e: &PackwizError) -> String {
    match e {
        PackwizError::HashMismatch { .. } => "hash mismatch".to_string(),
        PackwizError::Http(msg) => msg.clone(),
        other => other.to_string(),
    }
}

fn write_file(game_dir: &Path, rel: &str, bytes: &[u8]) -> Result<()> {
    let full = crate::safe_join(game_dir, rel)
        .ok_or_else(|| PackwizError::Other(format!("unsafe file path in pack: {rel}")))?;
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| PackwizError::io(parent.display().to_string(), e))?;
    }
    std::fs::write(&full, bytes).map_err(|e| PackwizError::io(full.display().to_string(), e))
}

pub fn sha512_hex(data: &[u8]) -> String {
    hex_digest("sha512", data)
}

pub fn sha1_hex(data: &[u8]) -> String {
    hex_digest("sha1", data)
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex_digest("sha256", data)
}

fn hex_digest(format: &str, data: &[u8]) -> String {
    match format {
        "sha512" => {
            let mut h = Sha512::new();
            h.update(data);
            hex::encode(h.finalize())
        }
        "sha1" => {
            use sha1::Sha1;
            let mut h = Sha1::new();
            h.update(data);
            hex::encode(h.finalize())
        }
        _ => {
            let mut h = Sha256::new();
            h.update(data);
            hex::encode(h.finalize())
        }
    }
}

fn verify_hash(file: &str, format: &str, expected: &str, data: &[u8]) -> Result<()> {
    if expected.is_empty() {
        return Ok(());
    }
    if !matches!(format, "sha256" | "sha512" | "sha1") {
        return Ok(());
    }
    let actual = hex_digest(format, data);
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(PackwizError::HashMismatch {
            file: file.to_string(),
            expected: expected.to_string(),
            actual,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planned(dest: &str, source: Option<&str>) -> Planned {
        Planned {
            dest: dest.to_string(),
            url: format!("https://example.com/{dest}"),
            hash: String::new(),
            hash_format: "sha256".to_string(),
            preserve: false,
            meta: source.map(|source| ManagedMod {
                name: dest.to_string(),
                filename: file_stem(dest).to_string(),
                path: dest.to_string(),
                side: "both".to_string(),
                category: top_dir(dest),
                modrinth_id: (source == "modrinth").then(|| "project".to_string()),
                modrinth_version: None,
                source: source.to_string(),
                curseforge_id: None,
                curseforge_file: None,
            }),
        }
    }

    #[test]
    fn duplicate_destinations_prefer_provider_metadata() {
        let plan = deduplicate_plan(vec![
            planned("mods/example.jar", Some("")),
            planned("config/example.toml", None),
            planned("mods/example.jar", Some("modrinth")),
        ]);
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].dest, "mods/example.jar");
        assert_eq!(plan[0].meta.as_ref().unwrap().source, "modrinth");
        assert_eq!(plan[1].dest, "config/example.toml");
    }

    #[test]
    fn percent_decode_handles_unicode_and_plain() {
        assert_eq!(percent_decode("mods/a.jar"), "mods/a.jar");
        assert_eq!(percent_decode("a%20b"), "a b");
        assert_eq!(percent_decode("%E4%BD%A0"), "你");
    }

    #[test]
    fn local_pack_url_roundtrips_to_readable_path() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("pack.toml");
        std::fs::write(&pack, b"name = \"x\"").unwrap();
        let url = local_pack_url(&pack);
        assert!(url.starts_with("file://"));
        let installer = Installer::new();
        assert_eq!(installer.get_text(&url).unwrap(), "name = \"x\"");
    }

    #[test]
    fn local_icon_path_found_only_when_present() {
        let dir = tempfile::tempdir().unwrap();
        let url = local_pack_url(&dir.path().join("pack.toml"));
        assert!(Installer::local_icon_path(&url).is_none());
        std::fs::write(dir.path().join("icon.png"), b"png").unwrap();
        let found = Installer::local_icon_path(&url).unwrap();
        assert_eq!(found, dir.path().join("icon.png"));
    }

    #[test]
    fn local_path_reads_encoded_segments() {
        let dir = tempfile::tempdir().unwrap();
        let base = local_pack_url(&dir.path().join("pack.toml"));
        let base = base_url(&base);
        let nested = dir.path().join("mods");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("你好.jar"), b"hi").unwrap();
        let url = join_url(&base, "mods/你好.jar");
        assert_eq!(Installer::new().get_bytes(&url).unwrap(), b"hi");
    }

            #[test]
    #[ignore = "network: inspects the real BlanketCon 25 unsup pack"]
    fn inspect_unsup_against_real_pack() {
        let _g = crate::github::test_lock();
        let url = "https://raw.githubusercontent.com/ModFest/blanketcon-25/HEAD/pack/pack.toml";
        let groups = Installer::new().inspect_unsup(url, &|| false).unwrap();
                assert!(groups.iter().any(|g| g.id == "axiom"));
        assert!(groups.iter().any(|g| g.id == "worldedit"));
        let axiom = groups.iter().find(|g| g.id == "axiom").unwrap();
        assert!(axiom.choices.iter().any(|c| c.id == "axiom_accept"));
        assert!(!axiom.is_boolean(), "named multi-choice group, not a toggle");
    }
}

#[cfg(test)]
mod mirror_live_tests {
    use super::*;

    #[test]
    #[ignore = "network: downloads the Brassworks pack repository"]
    fn preflight_uses_repo_archive() {
        let _g = crate::github::test_lock();
        crate::github::reset_for_tests();
        let url = "https://raw.githubusercontent.com/salem-5/Brassworks-SMP-Season-2/master/pack.toml";
        let before = crate::github::remaining();
        let start = std::time::Instant::now();
        let opts = Installer::new().inspect_optional(url, &|| false).unwrap();
        let used = before - crate::github::remaining();
        eprintln!("optional={} github_requests={used} took={:?}", opts.len(), start.elapsed());
        assert!(used <= 4, "used {used} GitHub requests");
    }
}
