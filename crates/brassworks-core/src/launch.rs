use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};

use portablemc::base::{Event as BaseEvent, JvmPolicy};
use portablemc::fabric::{self, Event as FabricEvent};
use portablemc::forge::{self, Event as ForgeEvent, Loader, Version as ForgeVersion};
use portablemc::moj::{self, Event as MojEvent};
use portablemc::msa;
use packwiz::{SyncProgress, SyncStage};

use crate::account::{Account, AccountKind};
use crate::error::{CoreError, Result};
use crate::instance::{Instance, LoaderKind, LoaderVersion, PackSource};
use crate::modpack::Modpack;
use crate::paths::Paths;
use crate::progress::{LaunchProgress, LaunchStage, ProgressSink};
use crate::settings::LauncherSettings;

pub struct LaunchRequest<'a> {
    pub paths: &'a Paths,
    pub instance: &'a Instance,
    pub account: &'a Account,
    pub msa_account: Option<&'a msa::Account>,
    pub settings: &'a LauncherSettings,
    pub quick_play: Option<QuickPlay>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum QuickPlay {
    Server { ip: String },
    World { folder: String },
}

struct ProgressHandler<'a> {
    instance_id: String,
    sink: &'a mut ProgressSink,
    cancel: &'a dyn Fn() -> bool,
}

impl ProgressHandler<'_> {
    fn emit(&mut self, progress: LaunchProgress) {
        (self.sink)(progress);
    }

    fn is_cancelled(&self) -> bool {
        (self.cancel)()
    }

    fn stage(&mut self, stage: LaunchStage, message: impl Into<String>) {
        let p = LaunchProgress::new(&self.instance_id, stage, message);
        self.emit(p);
    }

    fn handle_base(&mut self, event: &BaseEvent) {
        match event {
            BaseEvent::LoadHierarchy { root_version } => {
                self.stage(LaunchStage::LoadingVersion, format!("Loading {root_version}"));
            }
            BaseEvent::LoadLibraries => {
                self.stage(LaunchStage::Downloading, "Resolving libraries");
            }
            BaseEvent::LoadAssets { .. } => {
                self.stage(LaunchStage::Downloading, "Resolving assets");
            }
            BaseEvent::LoadJvm { major_version } => {
                self.stage(
                    LaunchStage::PreparingJvm,
                    format!("Preparing Java {major_version}"),
                );
            }
            BaseEvent::DownloadProgress {
                count,
                total_count,
                size: _,
                total_size: _,
            } => {
                                                                                                                let p = LaunchProgress::new(
                    &self.instance_id,
                    LaunchStage::Downloading,
                    format!("Downloading {count}/{total_count} files"),
                )
                .with_progress(*count as u64, *total_count as u64);
                self.emit(p);
            }
            BaseEvent::ExtractedBinaries { .. } => {
                self.stage(LaunchStage::PreparingJvm, "Extracted native binaries");
            }
            _ => {}
        }
    }

    fn handle_moj(&mut self, event: &MojEvent) {
        match event {
            MojEvent::Base(base) => self.handle_base(base),
            MojEvent::FetchVersion { version } => {
                self.stage(LaunchStage::LoadingVersion, format!("Fetching {version}"));
            }
            _ => {}
        }
    }
}

impl forge::Handler for ProgressHandler<'_> {
    fn cancelled(&self) -> bool {
        self.is_cancelled()
    }
    fn on_event(&mut self, event: ForgeEvent) {
        match event {
            ForgeEvent::Mojang(moj) => self.handle_moj(&moj),
            ForgeEvent::FetchInstaller { version } => {
                self.stage(
                    LaunchStage::InstallingLoader,
                    format!("Fetching NeoForge installer {version}"),
                );
            }
            ForgeEvent::Installing { .. } => {
                self.stage(LaunchStage::InstallingLoader, "Installing mod loader");
            }
            ForgeEvent::InstallingGame => {
                self.stage(LaunchStage::InstallingLoader, "Installing base game");
            }
            ForgeEvent::FetchInstallerLibraries => {
                self.stage(LaunchStage::InstallingLoader, "Fetching loader libraries");
            }
            ForgeEvent::RunInstallerProcessor { name, .. } => {
                self.stage(
                    LaunchStage::InstallingLoader,
                    format!("Running processor {name}"),
                );
            }
            ForgeEvent::Installed => {
                self.stage(LaunchStage::InstallingLoader, "Mod loader installed");
            }
            _ => {}
        }
    }
}

impl fabric::Handler for ProgressHandler<'_> {
    fn cancelled(&self) -> bool {
        self.is_cancelled()
    }
    fn on_event(&mut self, event: FabricEvent) {
        match event {
            FabricEvent::Mojang(moj) => self.handle_moj(&moj),
            FabricEvent::FetchVersion {
                game_version,
                loader_version,
            } => {
                self.stage(
                    LaunchStage::InstallingLoader,
                    format!("Fetching loader {loader_version} for {game_version}"),
                );
            }
            _ => {}
        }
    }
}

fn forge_version(spec: &LoaderVersion, mc_version: &str) -> ForgeVersion {
    match spec {
        LoaderVersion::Stable => ForgeVersion::Stable(mc_version.to_string()),
        LoaderVersion::Unstable => ForgeVersion::Unstable(mc_version.to_string()),
        LoaderVersion::Exact(name) if name.trim().is_empty() => {
            ForgeVersion::Stable(mc_version.to_string())
        }
        LoaderVersion::Exact(name) => ForgeVersion::Name(name.clone()),
    }
}

fn fabric_loader_version(spec: &LoaderVersion) -> fabric::LoaderVersion {
    match spec {
        LoaderVersion::Stable => fabric::LoaderVersion::Stable,
        LoaderVersion::Unstable => fabric::LoaderVersion::Unstable,
        LoaderVersion::Exact(name) if name.trim().is_empty() => fabric::LoaderVersion::Stable,
        LoaderVersion::Exact(name) => fabric::LoaderVersion::Name(name.clone()),
    }
}

fn configure_mojang(
    req: &LaunchRequest,
    mojang: &mut moj::Installer,
    java_override: Option<&PathBuf>,
) -> Result<()> {
    let base = mojang.base_mut();

    base.set_main_dir(req.paths.shared_dir());
    base.set_mc_dir(req.paths.instance_game_dir(&req.instance.id));
    base.set_jvm_dir(req.paths.jvm_dir());

    base.set_launcher_name("BrassworksLauncher");
    base.set_launcher_version(env!("CARGO_PKG_VERSION"));

    let policy = match req.instance.java_path.as_deref() {
        Some(path) if !path.trim().is_empty() => JvmPolicy::Static(PathBuf::from(path)),
        _ => {
            let effective = req
                .instance
                .java_policy
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .unwrap_or(req.settings.java_policy.as_str());
            match effective {
                "system" => JvmPolicy::System,
                "custom" => match req.settings.java_path.as_deref() {
                    Some(path) if !path.trim().is_empty() => {
                        JvmPolicy::Static(PathBuf::from(path))
                    }
                    _ => match java_override {
                        Some(p) => JvmPolicy::Static(p.clone()),
                        None => JvmPolicy::MojangThenSystem,
                    },
                },
                _ => match java_override {
                    Some(p) => JvmPolicy::Static(p.clone()),
                    None => JvmPolicy::MojangThenSystem,
                },
            }
        }
    };
    base.set_jvm_policy(policy);

    match req.account.kind {
        AccountKind::Offline => {
            mojang.set_auth_offline_username(req.account.username.clone());
        }
        AccountKind::Microsoft => {
            let account = req.msa_account.ok_or_else(|| {
                CoreError::AuthExpired(
                    "Your Microsoft session is no longer available — please sign in again."
                        .to_string(),
                )
            })?;
            mojang.set_auth_msa(account);
        }
    }

    if let Some((w, h)) = req.instance.resolution.or(req.settings.default_resolution) {
        mojang.set_resolution(w, h);
    }

    Ok(())
}

fn jvm_args(req: &LaunchRequest) -> Vec<String> {
    let max = req
        .instance
        .max_memory_mb
        .unwrap_or(req.settings.default_max_memory_mb);
    let min = req
        .instance
        .min_memory_mb
        .unwrap_or(req.settings.default_min_memory_mb);

    let mut args = vec![format!("-Xmx{max}M"), format!("-Xms{min}M")];
    args.push("-Dbrassupdater.skip=true".to_string());
                    args.push("-Djdk.attach.allowAttachSelf=true".to_string());
    args.extend(req.instance.extra_jvm_args.iter().cloned());
    args
}

pub(crate) fn apply_security_jvm_args(args: &mut Vec<String>, java_major: Option<u32>) {
    let x86_64 = cfg!(target_arch = "x86_64");
    if !x86_64 || java_major.is_none_or(|m| m < 17) {
        return;
    }
    args.retain(|a| a != "-XX:+UseBASE64Intrinsics");
    let unlock = "-XX:+UnlockDiagnosticVMOptions";
    let disable = "-XX:-UseBASE64Intrinsics";
    if !args.iter().any(|a| a == disable) {
        if !args.iter().any(|a| a == unlock) {
            args.push(unlock.to_string());
        }
        args.push(disable.to_string());
    }
}

trait InstallError: std::fmt::Debug {
    fn cancelled(&self) -> bool;
}
impl InstallError for forge::Error {
    fn cancelled(&self) -> bool {
        self.is_cancelled()
    }
}
impl InstallError for moj::Error {
    fn cancelled(&self) -> bool {
        self.is_cancelled()
    }
}
impl InstallError for fabric::Error {
    fn cancelled(&self) -> bool {
        self.is_cancelled()
    }
}

fn map_install_err<E: InstallError>(e: E) -> CoreError {
    if e.cancelled() {
        CoreError::Cancelled
    } else {
        CoreError::Launch(format!("{e:?}"))
    }
}

pub fn launch_instance(
    req: LaunchRequest<'_>,
    cancel: &dyn Fn() -> bool,
    on_progress: &mut ProgressSink,
) -> Result<GameProcess> {
    req.paths.ensure_base()?;

    let instance_id = req.instance.id.clone();

    let mut updated_instance = None;
    let neoforge_override = match &req.instance.pack {
        PackSource::Packwiz { url, .. } => {
            sync_packwiz(&req, &instance_id, url, cancel, on_progress)?
        }
        PackSource::Modrinth { .. } | PackSource::Curseforge { .. } => {
            if req.instance.modpack_locked {
                updated_instance = sync_thirdparty(&req, &instance_id, cancel, on_progress)?;
            }
            None
        }
        PackSource::None => None,
    };
    let req = match &updated_instance {
        Some(instance) => LaunchRequest { instance, ..req },
        None => req,
    };

    if req.settings.global_files_enabled {
        (on_progress)(LaunchProgress::new(
            &instance_id,
            LaunchStage::Resolving,
            "Repairing global file links",
        ));
        crate::global_files::sync_instance(req.paths, req.instance)?;
    }

    let mut handler = ProgressHandler {
        instance_id: instance_id.clone(),
        sink: on_progress,
        cancel,
    };

    let java_override = resolve_java(&req, &mut handler);
    let java_override = java_override.as_ref();

    handler.stage(LaunchStage::Resolving, "Resolving loader version");

    let mut game = match req.instance.loader {
        LoaderKind::NeoForge | LoaderKind::Forge => {
            let loader = if req.instance.loader == LoaderKind::NeoForge {
                Loader::NeoForge
            } else {
                Loader::Forge
            };
            let version = match (req.instance.loader, &neoforge_override) {
                (LoaderKind::NeoForge, Some(nf)) => ForgeVersion::Name(nf.clone()),
                _ => forge_version(&req.instance.loader_version, &req.instance.minecraft_version),
            };
            let mut installer = forge::Installer::new(loader, version);
            configure_mojang(&req, installer.mojang_mut(), java_override)?;
            installer
                .install(&mut handler)
                .map_err(map_install_err)?
        }
        LoaderKind::Vanilla => {
            let mut installer = moj::Installer::new(req.instance.minecraft_version.clone());
            configure_mojang(&req, &mut installer, java_override)?;
            installer
                .install(MojOnly(&mut handler))
                .map_err(map_install_err)?
        }
        LoaderKind::Fabric | LoaderKind::Quilt => {
            let loader = if req.instance.loader == LoaderKind::Fabric {
                fabric::Loader::Fabric
            } else {
                fabric::Loader::Quilt
            };
            let mut installer = fabric::Installer::new(
                loader,
                req.instance.minecraft_version.clone(),
                fabric_loader_version(&req.instance.loader_version),
            );
            configure_mojang(&req, installer.mojang_mut(), java_override)?;
            installer
                .install(&mut handler)
                .map_err(map_install_err)?
        }
    };

    handler.stage(LaunchStage::Launching, "Starting Minecraft");

    if let Some(qp) = &req.quick_play {
        match qp {
            QuickPlay::Server { ip } => game
                .game_args
                .extend(["--quickPlayMultiplayer".to_string(), ip.clone()]),
            QuickPlay::World { folder } => game
                .game_args
                .extend(["--quickPlaySingleplayer".to_string(), folder.clone()]),
        }
    }

    let mut jvm = jvm_args(&req);
    jvm.extend(game.jvm_args.drain(..));
    let java_major = java::probe(&game.jvm_file).and_then(|(major, _)| major);
    apply_security_jvm_args(&mut jvm, java_major);
    game.jvm_args = jvm;

    let game_dir = req.paths.instance_game_dir(&req.instance.id);
    if use_sandbox(req.instance.sandbox, req.settings.sandbox, crate::sandbox::unavailable_reason) {
        let session = req.msa_account.map(|a| (a.uuid(), a.access_token().to_string()));
        let mut extra_read_write = Vec::new();
        if req.settings.global_files_enabled {
            extra_read_write.push(req.paths.global_files_dir());
        }
        let mut process = crate::sandbox::spawn(
            req.paths,
            crate::sandbox::GameSpec {
                instance_id: req.instance.id.clone(),
                jvm_file: game.jvm_file.clone(),
                jvm_args: std::mem::take(&mut game.jvm_args),
                main_class: game.main_class.clone(),
                game_args: std::mem::take(&mut game.game_args),
                instance_dir: game_dir.clone(),
                session,
                allow_network: true,
                extra_read_write,
            },
            &mut |message| handler.stage(LaunchStage::Launching, message),
        )?;
        drain_output(process.take_output(), &game_dir);
        handler.stage(LaunchStage::Running, "Minecraft is running (sandboxed)");
        return Ok(GameProcess::Sandboxed(process));
    }

    let mut command = game.command();
                                for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("DYLD_") {
            command.env_remove(&key);
        }
    }
    strip_appimage_env(&mut command);
    strip_injected_env(&mut command);
    crate::appimage::restore_preload(&mut command);
                            command.stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|e| {
        CoreError::Launch(format!("failed to spawn game process: {e}"))
    })?;

    let streams: Vec<Box<dyn Read + Send>> = [
        child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>),
        child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    .collect();
    drain_output(streams, &game_dir);

    handler.stage(LaunchStage::Running, "Minecraft is running");
    Ok(GameProcess::Native(child))
}

fn use_sandbox(instance: Option<bool>, global: bool, unavailable: impl Fn() -> Option<String>) -> bool {
    match instance {
        Some(explicit) => explicit,
        None if !global => false,
        None => match unavailable() {
            Some(reason) => {
                eprintln!("sandbox unavailable, launching unsandboxed: {reason}");
                false
            }
            None => true,
        },
    }
}

pub enum GameProcess {
    Native(Child),
    Sandboxed(crate::sandbox::SandboxedGame),
}

impl GameProcess {
    pub fn try_wait(&mut self) -> std::io::Result<Option<Option<i32>>> {
        match self {
            Self::Native(c) => c.try_wait().map(|s| s.map(|s| s.code())),
            Self::Sandboxed(c) => c.try_wait(),
        }
    }

    pub fn kill(&mut self) -> std::io::Result<()> {
        match self {
            Self::Native(c) => c.kill(),
            Self::Sandboxed(c) => c.kill(),
        }
    }

    pub fn is_sandboxed(&self) -> bool {
        matches!(self, Self::Sandboxed(_))
    }
}


fn strip_appimage_env(command: &mut std::process::Command) {
    #[cfg(target_os = "linux")]
    {
        let Some(appdir) = std::env::var_os("APPDIR") else {
            return;
        };
        let appdir = appdir.to_string_lossy().into_owned();
        if appdir.is_empty() {
            return;
        }
        for (key, value) in std::env::vars_os() {
            let value = value.to_string_lossy();
            if !value.contains(&appdir) {
                continue;
            }
            let kept: Vec<&str> = value
                .split(':')
                .filter(|p| !p.is_empty() && !p.starts_with(&appdir))
                .collect();
            if kept.is_empty() {
                command.env_remove(&key);
            } else {
                command.env(&key, kept.join(":"));
            }
        }
        for key in ["APPDIR", "APPIMAGE", "ARGV0", "OWD"] {
            command.env_remove(key);
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = command;
}

pub const INJECTED_ENV_VAR: &str = "BRASSWORKS_INJECTED_ENV";

fn strip_injected_env(command: &mut std::process::Command) {
    let Some(list) = std::env::var_os(INJECTED_ENV_VAR) else {
        return;
    };
    for key in list.to_string_lossy().split(',').map(str::trim).filter(|k| !k.is_empty()) {
        command.env_remove(key);
    }
    command.env_remove(INJECTED_ENV_VAR);
}

fn drain_output(streams: Vec<Box<dyn Read + Send>>, game_dir: &std::path::Path) {
    let log_dir = game_dir.join("logs");
    let _ = std::fs::create_dir_all(&log_dir);
    let file = std::fs::File::create(log_dir.join("game_output.log")).ok();
    let sink = Arc::new(Mutex::new(file));

    for stream in streams {
        let sink = sink.clone();
        std::thread::spawn(move || {
            let mut reader = stream;
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Ok(mut guard) = sink.lock() {
                            if let Some(f) = guard.as_mut() {
                                let _ = f.write_all(&buf[..n]);
                            }
                        }
                    }
                }
            }
        });
    }
}

fn resolve_java(req: &LaunchRequest, handler: &mut ProgressHandler) -> Option<PathBuf> {
    if req
        .instance
        .java_path
        .as_deref()
        .map(|p| !p.trim().is_empty())
        .unwrap_or(false)
    {
        return None;
    }
    let effective = req
        .instance
        .java_policy
        .as_deref()
        .filter(|p| !p.trim().is_empty())
        .unwrap_or(req.settings.java_policy.as_str());
    if effective != "auto" {
        return None;
    }
    let major = local_required_major(req.paths, &req.instance.minecraft_version)
        .unwrap_or_else(|| required_java_major(&req.instance.minecraft_version));
    handler.stage(LaunchStage::PreparingJvm, format!("Preparing Java {major}"));
    java::ensure_runtime(&req.paths.jvm_dir(), major).ok()
}

fn local_required_major(paths: &Paths, mc_version: &str) -> Option<u32> {
    let file = paths.shared_dir().join("versions").join(mc_version).join(format!("{mc_version}.json"));
    let version: serde_json::Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    version.get("javaVersion")?.get("majorVersion")?.as_u64().map(|n| n as u32)
}

fn required_java_major(mc_version: &str) -> u32 {
    fetch_required_major(mc_version).unwrap_or_else(|| java::major_for_minecraft(mc_version))
}

fn fetch_required_major(mc_version: &str) -> Option<u32> {
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .ok()?;
    let manifest: serde_json::Value = client
        .get("https://launchermeta.mojang.com/mc/game/version_manifest_v2.json")
        .send()
        .ok()?
        .json()
        .ok()?;
    let url = manifest
        .get("versions")?
        .as_array()?
        .iter()
        .find(|v| v.get("id").and_then(|i| i.as_str()) == Some(mc_version))?
        .get("url")?
        .as_str()?
        .to_string();
    let version: serde_json::Value = client.get(&url).send().ok()?.json().ok()?;
    version
        .get("javaVersion")?
        .get("majorVersion")?
        .as_u64()
        .map(|n| n as u32)
}

fn sync_thirdparty(
    req: &LaunchRequest,
    instance_id: &str,
    cancel: &dyn Fn() -> bool,
    on_progress: &mut ProgressSink,
) -> Result<Option<Instance>> {
    use packwiz::Installer;

    let installer = Installer::new();
    let modrinth = installer.modrinth(req.paths.modrinth_cache_dir());
    let cf_key = req
        .settings
        .curseforge_api_key
        .clone()
        .filter(|k| !k.trim().is_empty())
        .unwrap_or_else(|| crate::modpack::DEFAULT_CURSEFORGE_API_KEY.to_string());
    let cf = installer.curseforge(req.paths.curseforge_cache_dir(), cf_key);

    let optional = crate::packs::optional_set(&req.instance.optional_mods);
    let pinned = crate::packs::pinned_version(&req.instance.pack).unwrap_or_default().to_string();
    let installed = crate::packs::is_installed(req.paths, instance_id, &pinned, &optional);
    let online = crate::packs::pack_api_url(&req.instance.pack).is_none_or(crate::net::reachable);
    let mut pack = req.instance.pack.clone();

    if !online {
        if installed {
            (on_progress)(LaunchProgress::new(instance_id, LaunchStage::CheckingUpdates, "No internet connection, launching the installed version"));
            return Ok(None);
        }
        return Err(CoreError::Modpack("No internet connection. The modpack has to be downloaded once before it can be played offline.".into()));
    }

    if !req.instance.version_pinned {
        (on_progress)(LaunchProgress::new(instance_id, LaunchStage::CheckingUpdates, "Checking for modpack updates"));
        match crate::packs::latest_version(&pack, &req.instance.minecraft_version, &modrinth, &cf) {
            Ok(Some(latest)) if latest != pinned => {
                (on_progress)(LaunchProgress::new(instance_id, LaunchStage::CheckingUpdates, "Modpack update found"));
                pack = crate::packs::with_version(&pack, &latest);
            }
            Ok(_) => {}
            Err(e) if installed => {
                (on_progress)(LaunchProgress::new(instance_id, LaunchStage::CheckingUpdates, format!("Couldn't check for updates ({e}), launching the installed version")));
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        }
    }

    if pack == req.instance.pack && installed {
        (on_progress)(LaunchProgress::new(instance_id, LaunchStage::SyncingModpack, "Modpack up to date"));
        return Ok(None);
    }

    let mut sink = |sp: packwiz::SyncProgress| {
        let stage = match sp.stage {
            packwiz::SyncStage::Fetching => LaunchStage::CheckingUpdates,
            _ => LaunchStage::SyncingModpack,
        };
        let mut p = LaunchProgress::new(instance_id, stage, sp.message);
        if sp.total > 0 {
            p = p.with_progress(sp.current, sp.total);
        }
        (on_progress)(p);
    };
    let res = crate::packs::sync_pack(
        req.paths,
        instance_id,
        &pack,
        &optional,
        req.settings.download_concurrency,
        &modrinth,
        Some(&cf),
        cancel,
        &mut sink,
    )?;
    if pack == req.instance.pack {
        return Ok(None);
    }
    let mut updated = req.instance.clone();
    updated.pack = pack;
    updated.minecraft_version = res.minecraft_version;
    updated.loader = res.loader;
    updated.loader_version = res.loader_version.map(LoaderVersion::Exact).unwrap_or(LoaderVersion::Stable);
    crate::instance::InstanceManager::new(req.paths.clone()).update(&updated)?;
    Ok(Some(updated))
}

fn sync_packwiz(
    req: &LaunchRequest,
    instance_id: &str,
    _pack_url: &str,
    cancel: &dyn Fn() -> bool,
    on_progress: &mut ProgressSink,
) -> Result<Option<String>> {
            let cf_key = req
        .settings
        .curseforge_api_key
        .clone()
        .filter(|k| !k.trim().is_empty());
    let modpack = Modpack::for_instance(req.paths, req.instance, cf_key)
        .with_concurrency(req.settings.download_concurrency);

    let unlocked = !req.instance.modpack_locked;
    if unlocked && modpack.installed_neoforge().is_some() {
        (on_progress)(LaunchProgress::new(
            instance_id,
            LaunchStage::CheckingUpdates,
            "Modpack unlocked — skipping auto-update",
        ));
                        return Ok(None);
    }

    if !crate::net::reachable(_pack_url) {
        let installed = modpack.manifest().ok().filter(|m| !m.pack_version.is_empty());
        return match installed {
            Some(manifest) => {
                (on_progress)(LaunchProgress::new(instance_id, LaunchStage::CheckingUpdates, "No internet connection, launching the installed version"));
                Ok(if unlocked { None } else { manifest.neoforge_version })
            }
            None => Err(CoreError::Modpack("No internet connection. The modpack has to be downloaded once before it can be played offline.".into())),
        };
    }

    (on_progress)(LaunchProgress::new(
        instance_id,
        LaunchStage::CheckingUpdates,
        "Checking for modpack updates",
    ));

    let manifest = modpack.sync(false, cancel, &mut |sp: SyncProgress| {
        let stage = match sp.stage {
            SyncStage::Fetching => LaunchStage::CheckingUpdates,
            _ => LaunchStage::SyncingModpack,
        };
        let mut p = LaunchProgress::new(instance_id, stage, sp.message);
        if sp.total > 0 {
            p = p.with_progress(sp.current, sp.total);
        }
        (on_progress)(p);
    })?;

            Ok(if unlocked { None } else { manifest.neoforge_version })
}

struct MojOnly<'a, 'b>(&'a mut ProgressHandler<'b>);

impl moj::Handler for MojOnly<'_, '_> {
    fn cancelled(&self) -> bool {
        self.0.is_cancelled()
    }
    fn on_event(&mut self, event: MojEvent) {
        self.0.handle_moj(&event);
    }
}

#[cfg(test)]
mod launch_tests {
    use super::*;
    use crate::instance::LoaderVersion;
    use portablemc::fabric;
    use portablemc::forge::Version as ForgeV;

    #[test]
    fn forge_version_stable_uses_mc_version() {
        match forge_version(&LoaderVersion::Stable, "1.21.1") {
            ForgeV::Stable(v) => assert_eq!(v, "1.21.1"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn forge_version_unstable_uses_mc_version() {
        match forge_version(&LoaderVersion::Unstable, "1.20.4") {
            ForgeV::Unstable(v) => assert_eq!(v, "1.20.4"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn forge_version_exact_uses_name() {
        match forge_version(&LoaderVersion::Exact("47.1.0".to_string()), "1.20.1") {
            ForgeV::Name(v) => assert_eq!(v, "47.1.0"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn fabric_loader_version_channels() {
        assert_eq!(
            fabric_loader_version(&LoaderVersion::Stable),
            fabric::LoaderVersion::Stable
        );
        assert_eq!(
            fabric_loader_version(&LoaderVersion::Unstable),
            fabric::LoaderVersion::Unstable
        );
        assert_eq!(
            fabric_loader_version(&LoaderVersion::Exact("0.16.0".to_string())),
            fabric::LoaderVersion::Name("0.16.0".to_string())
        );
    }
}

#[cfg(test)]
mod sandbox_choice_tests {
    use super::use_sandbox;

    #[test]
    fn explicit_choice_wins_and_default_falls_back() {
        let missing = || Some("no bwrap".to_string());
        let fine = || None;
        assert!(use_sandbox(Some(true), false, missing));
        assert!(!use_sandbox(Some(false), true, fine));
        assert!(use_sandbox(None, true, fine));
        assert!(!use_sandbox(None, true, missing));
        assert!(!use_sandbox(None, false, fine));
    }
}

#[cfg(test)]
mod security_tests {
    use super::apply_security_jvm_args;

    #[test]
    fn base64_intrinsics_disabled_once_on_modern_java() {
        let mut args = vec!["-XX:+UnlockDiagnosticVMOptions".to_string(), "-XX:+UseBASE64Intrinsics".to_string()];
        apply_security_jvm_args(&mut args, Some(21));
        if cfg!(target_arch = "x86_64") {
            assert_eq!(args, ["-XX:+UnlockDiagnosticVMOptions", "-XX:-UseBASE64Intrinsics"]);
            apply_security_jvm_args(&mut args, Some(21));
            assert_eq!(args.len(), 2);
        }
    }

    #[test]
    fn java_8_untouched() {
        let mut args = Vec::new();
        apply_security_jvm_args(&mut args, Some(8));
        apply_security_jvm_args(&mut args, None);
        assert!(args.is_empty());
    }
}
