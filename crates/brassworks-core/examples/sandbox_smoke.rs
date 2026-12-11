use std::io::Read;
use std::path::PathBuf;

use modrinth_sandbox::minecraft::{setup_minecraft_command, MinecraftCommand};
use modrinth_sandbox::{PathRule, SandboxEnv, SandboxStdio};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if modrinth_sandbox::helper::run_default()? {
        return Ok(());
    }
    let dir = PathBuf::from(std::env::args().nth(1).expect("usage: sandbox_smoke <dir>"));
    std::fs::create_dir_all(dir.join("natives"))?;
    std::fs::create_dir_all(dir.join("assets"))?;
    let secret = dir.join("secret").join("msa_accounts.json");
    let inside = dir.join("instance").join("options.txt");

    let mut c = MinecraftCommand::default();
    c.jre_path = dir.join("jre");
    c.classpath = vec![dir.join("probe.jar")];
    c.natives_path = dir.join("natives");
    c.assets_path = dir.join("assets");
    c.instance_path = dir.join("instance");
    c.persistent_dir = Some(dir.join("root").join("data"));
    c.launcher_files_dir = Some(dir.join("root").join("launcher"));
    c.path_rules = vec![PathRule::HardBlock(dir.join("secret"))];
    c.allow_network = false;
    c.main_class = "Probe".into();
    c.main_class_args = vec![secret.into_os_string().into(), inside.into_os_string().into()];
    c.stdout = SandboxStdio::Pipe;
    c.stderr = SandboxStdio::Pipe;

    let env = SandboxEnv::new().await?;
    let mut child = env.spawn(setup_minecraft_command(c).await?).await?;
    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out)?;
    let mut err = String::new();
    child.stderr.take().unwrap().read_to_string(&mut err)?;
    let status = child.wait().await?;
    println!("--- stdout\n{out}--- stderr\n{err}--- exit {:?}", status.code());
    let leaked = out.contains("TOP-SECRET-TOKEN");
    let ok = !leaked && out.contains("instance-ok") && out.contains("WRITE instance ok");
    println!("{}", if ok { "SANDBOX SMOKE: PASS" } else { "SANDBOX SMOKE: FAIL" });
    std::process::exit(if ok { 0 } else { 1 })
}
