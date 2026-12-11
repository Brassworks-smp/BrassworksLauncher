#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    match brassworks_core::sandbox::run_helper() {
        Ok(true) => return,
        Ok(false) => {}
        Err(e) => {
            eprintln!("sandbox helper failed: {e:#}");
            std::process::exit(1);
        }
    }
    brassworks_launcher_lib::run()
}
