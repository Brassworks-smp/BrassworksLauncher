use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use modrinth_sandbox::api::{SandboxApiLauncher, SandboxApiService};
use modrinth_sandbox::minecraft::{setup_minecraft_command, MinecraftCommand, MinecraftLoggingConfig};
use modrinth_sandbox::{PathRule, SandboxChild, SandboxEnv, SandboxStdio};
use uuid::Uuid;

use crate::error::{CoreError, Result};
use crate::paths::Paths;

const API_PORT: u16 = 28882;
const LOG4J_ARG: &str = "-Dlog4j.configurationFile=";
const LIBRARY_PATH_ARG: &str = "-Djava.library.path=";

pub use modrinth_sandbox::helper::run_default as run_helper;

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("sandbox")
            .enable_all()
            .build()
            .expect("sandbox runtime")
    })
}

fn sandbox_env() -> std::result::Result<SandboxEnv, String> {
    static ENV: OnceLock<std::result::Result<SandboxEnv, String>> = OnceLock::new();
    ENV.get_or_init(|| runtime().block_on(SandboxEnv::new()).map_err(|e| format!("{e:#}")))
        .clone()
}

pub fn unavailable_reason() -> Option<String> {
    sandbox_env().err()
}

#[derive(Default)]
struct Sessions(Mutex<HashMap<Uuid, Arc<str>>>);

impl SandboxApiLauncher for Sessions {
    fn login(&self, uuid: Uuid, token: tokio::sync::oneshot::Sender<Arc<str>>) {
        if let Some(t) = self.0.lock().ok().and_then(|m| m.get(&uuid).cloned()) {
            let _ = token.send(t);
        }
    }
}

fn sessions() -> &'static Arc<Sessions> {
    static S: OnceLock<Arc<Sessions>> = OnceLock::new();
    S.get_or_init(Default::default)
}

fn service() -> &'static SandboxApiService {
    static S: OnceLock<SandboxApiService> = OnceLock::new();
    S.get_or_init(|| {
        let _guard = runtime().enter();
        SandboxApiService::new(API_PORT, sessions().clone())
    })
}

pub struct SandboxedGame {
    child: SandboxChild,
}

impl SandboxedGame {
    pub fn try_wait(&mut self) -> io::Result<Option<Option<i32>>> {
        self.child
            .try_wait()
            .map(|s| s.map(|s| s.code()))
            .map_err(|e| io::Error::other(format!("{e:#}")))
    }

    pub fn kill(&mut self) -> io::Result<()> {
        runtime()
            .block_on(self.child.kill())
            .map_err(|e| io::Error::other(format!("{e:#}")))
    }

    pub fn take_output(&mut self) -> Vec<Box<dyn io::Read + Send>> {
        [
            self.child.stdout.take().map(|s| Box::new(s) as Box<dyn io::Read + Send>),
            self.child.stderr.take().map(|s| Box::new(s) as Box<dyn io::Read + Send>),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

pub struct GameSpec {
    pub instance_id: String,
    pub jvm_file: PathBuf,
    pub jvm_args: Vec<String>,
    pub main_class: String,
    pub game_args: Vec<String>,
    pub instance_dir: PathBuf,
    pub session: Option<(Uuid, String)>,
    pub allow_network: bool,
    pub extra_read_write: Vec<PathBuf>,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct SplitArgs {
    pub classpath: Vec<PathBuf>,
    pub natives: Option<PathBuf>,
    pub log_config: Option<PathBuf>,
    pub rest: Vec<String>,
}

pub(crate) fn split_jvm_args(args: &[String]) -> SplitArgs {
    let mut out = SplitArgs::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "-cp" || a == "-classpath" || a == "--class-path" {
            if let Some(cp) = it.next() {
                out.classpath = std::env::split_paths(cp).filter(|p| !p.as_os_str().is_empty()).collect();
            }
        } else if let Some(p) = a.strip_prefix(LIBRARY_PATH_ARG) {
            out.natives = Some(PathBuf::from(p));
        } else if let Some(p) = a.strip_prefix(LOG4J_ARG) {
            out.log_config = Some(PathBuf::from(p));
        } else {
            out.rest.push(a.clone());
        }
    }
    out
}

const WRITABLE_DIR_PROPS: &[&str] = &["-Djna.tmpdir=", "-Dorg.lwjgl.system.SharedLibraryExtractPath=", "-Dio.netty.native.workdir="];

pub(crate) fn redirect_writable_dirs(args: &mut [String], dir: &Path) {
    for arg in args.iter_mut() {
        if let Some(prop) = WRITABLE_DIR_PROPS.iter().find(|p| arg.starts_with(**p)) {
            *arg = format!("{prop}{}", dir.display());
        }
    }
}

pub(crate) fn replace_access_token(args: &mut [String], token: &str) {
    if let Some(i) = args.iter().position(|a| a == "--accessToken") {
        if let Some(v) = args.get_mut(i + 1) {
            *v = token.to_string();
        }
    }
}

pub(crate) fn path_rules(paths: &Paths) -> Vec<PathRule> {
    vec![
        PathRule::SoftBlock(paths.root().to_path_buf()),
        PathRule::HardBlock(paths.accounts_file()),
        PathRule::HardBlock(paths.msa_db_file()),
        PathRule::HardBlock(paths.settings_file()),
        PathRule::SoftBlock(paths.instances_dir()),
        PathRule::UnblockRead(paths.instances_dir()),
    ]
}

pub(crate) fn container_name(instance_id: &str) -> String {
    let safe: String = instance_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' })
        .take(36)
        .collect();
    let hash = instance_id.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    format!("Brassworks.{safe}.{:08x}", hash as u32)
}

pub fn spawn(paths: &Paths, mut spec: GameSpec, on_stage: &mut dyn FnMut(String)) -> Result<SandboxedGame> {
    on_stage("Preparing the sandbox".into());
    let env = sandbox_env().map_err(|reason| {
        CoreError::Launch(format!(
            "Sandboxing is unavailable on this system: {reason}. Turn off the sandbox for this instance to launch it anyway."
        ))
    })?;

    let split = split_jvm_args(&spec.jvm_args);
    let natives = split
        .natives
        .clone()
        .ok_or_else(|| CoreError::Launch("sandbox: missing natives directory".into()))?;
    let jvm_file = dunce::canonicalize(&spec.jvm_file).unwrap_or_else(|_| spec.jvm_file.clone());
    let jre_path = jvm_file
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| CoreError::Launch("sandbox: cannot locate the Java runtime".into()))?
        .to_path_buf();

    let api_child = spec.session.as_ref().map(|(uuid, token)| {
        if let Ok(mut m) = sessions().0.lock() {
            m.insert(*uuid, Arc::from(token.as_str()));
        }
        let _guard = runtime().enter();
        service().clone().start(*uuid)
    });
    if let Some(child) = &api_child {
        replace_access_token(&mut spec.game_args, &child.get_dummy_access_token());
    }

    let sandbox_dir = paths.root().join("sandbox");
    let instance_data = sandbox_dir.join("instances").join(&spec.instance_id);
    let granted_marker = instance_data.join(".granted");
    let first_run = !granted_marker.exists();
    let shared = paths.shared_dir();
    let tmp_dir = instance_data.join("tmp");
    std::fs::create_dir_all(&tmp_dir).map_err(|e| CoreError::Launch(format!("sandbox: {e}")))?;
    let mut rest = split.rest;
    redirect_writable_dirs(&mut rest, &tmp_dir);
    let mut command = MinecraftCommand::default();
    command.sandbox_api_child = api_child;
    command.jre_path = jre_path;
    command.classpath = split.classpath;
    command.natives_path = natives;
    command.assets_path = shared.join("assets");
    command.logging_config = split.log_config.map(|path| MinecraftLoggingConfig {
        path,
        argument: format!("{LOG4J_ARG}${{path}}"),
    });
    command.instance_path = spec.instance_dir;
    command.persistent_dir = Some(instance_data.clone());
    command.launcher_files_dir = Some(sandbox_dir.join("launcher"));
    command.read_only_paths = vec![shared.join("libraries"), shared.join("versions")];
    command.read_write_paths = spec.extra_read_write;
    command.path_rules = path_rules(paths);
    command.allow_network = spec.allow_network;
    command.jvm_args = rest.into_iter().map(Into::into).collect();
    command.main_class = spec.main_class.into();
    command.main_class_args = spec.game_args.into_iter().map(Into::into).collect();
    command.extra_environment = [("BRASSWORKS_SANDBOX".into(), "1".into())].into_iter().collect();
    command.stdin = SandboxStdio::Null;
    command.stdout = SandboxStdio::Pipe;
    command.stderr = SandboxStdio::Pipe;

    let name = container_name(&spec.instance_id);
    let task = runtime().spawn(async move {
        let mut command = setup_minecraft_command(command).await?;
        command.app_container_name = name.into();
        command.app_container_description = "Minecraft instance sandbox for Brassworks Launcher".into();
        env.spawn(command).await
    });
    let base = if first_run {
        "Giving the sandbox access to this instance's files (first sandboxed launch, can take a minute)"
    } else {
        "Starting Minecraft in the sandbox"
    };
    on_stage(base.into());
    let started = std::time::Instant::now();
    let mut last = 0;
    while !task.is_finished() {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let secs = started.elapsed().as_secs();
        if secs >= 3 && secs != last {
            last = secs;
            on_stage(format!("{base} ({secs}s)"));
        }
    }
    let child = runtime()
        .block_on(task)
        .map_err(|e| CoreError::Launch(format!("sandbox task failed: {e}")))?
        .map_err(|e| CoreError::Launch(format!("failed to start sandboxed game: {e:#}")))?;
    let _ = std::fs::write(&granted_marker, b"");
    Ok(SandboxedGame { child })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_portablemc_jvm_args() {
        let sep = if cfg!(windows) { ";" } else { ":" };
        let args: Vec<String> = [
            "-Xmx4G".to_string(),
            "-Djava.library.path=/s/bin/abc".to_string(),
            "-Dlog4j.configurationFile=/s/log/client-1.12.xml".to_string(),
            "-p".to_string(),
            "/s/libraries/a.jar".to_string(),
            "-cp".to_string(),
            format!("/s/libraries/x.jar{sep}/s/versions/1.21.1.jar"),
        ]
        .into();
        let s = split_jvm_args(&args);
        assert_eq!(s.classpath, vec![PathBuf::from("/s/libraries/x.jar"), PathBuf::from("/s/versions/1.21.1.jar")]);
        assert_eq!(s.natives, Some(PathBuf::from("/s/bin/abc")));
        assert_eq!(s.log_config, Some(PathBuf::from("/s/log/client-1.12.xml")));
        assert_eq!(s.rest, ["-Xmx4G", "-p", "/s/libraries/a.jar"]);
    }

    #[test]
    fn redirects_native_extract_dirs() {
        let mut a: Vec<String> = ["-Djna.tmpdir=/n", "-Xmx2G", "-Dio.netty.native.workdir=/n", "-Dorg.lwjgl.system.SharedLibraryExtractPath=/n"].map(String::from).into();
        let dir = Path::new("/w");
        redirect_writable_dirs(&mut a, dir);
        assert_eq!(a[0], format!("-Djna.tmpdir={}", dir.display()));
        assert_eq!(a[1], "-Xmx2G");
        assert!(a.iter().filter(|x| x.ends_with("/w")).count() == 3);
    }

    #[test]
    fn container_names_are_unique_and_short() {
        let a = container_name("cobblemon-asteria");
        let b = container_name("cobblemon_asteria");
        assert_ne!(a, b);
        assert!(a.starts_with("Brassworks.cobblemon-asteria."));
        let long = container_name(&"x".repeat(200));
        assert!(long.len() <= 64, "{}", long.len());
    }

    #[test]
    fn swaps_access_token() {
        let mut a: Vec<String> = ["--username", "x", "--accessToken", "real", "--version", "1"].map(String::from).into();
        replace_access_token(&mut a, "dummy");
        assert_eq!(a[3], "dummy");
        assert!(!a.contains(&"real".to_string()));
    }

    #[test]
    fn credentials_are_hard_blocked() {
        let p = Paths::with_root("/data/bw");
        let rules = path_rules(&p);
        assert!(rules.contains(&PathRule::HardBlock(p.msa_db_file())));
        assert!(rules.contains(&PathRule::HardBlock(p.accounts_file())));
    }
}

