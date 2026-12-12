use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};

use brassworks_core::Launcher;
use serde::Serialize;

use crate::discord::Discord;

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) launcher: Launcher,
    pub(crate) running: Arc<Mutex<HashSet<String>>>,
    pub(crate) children: Arc<Mutex<HashMap<String, brassworks_core::GameProcess>>>,
    pub(crate) cancels: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    pub(crate) discord: Arc<Discord>,
    pub(crate) pending_cli: Arc<Mutex<Option<String>>>,
    pub(crate) pending_open: Arc<Mutex<Option<String>>>,
    pub(crate) frontend_ready: Arc<AtomicBool>,
    pub(crate) login_gen: Arc<AtomicU64>,
}

impl AppState {
    pub(crate) fn arm_cancel(&self, id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut map) = self.cancels.lock() {
            map.insert(id.to_string(), flag.clone());
        }
        flag
    }

    pub(crate) fn ensure_idle(&self, id: &str) -> CmdResult<()> {
        if self.running.lock().map(|r| r.contains(id)).unwrap_or(false) {
            return Err("Close the game before changing this instance".to_string());
        }
        if self.cancels.lock().map(|c| c.contains_key(id)).unwrap_or(false) {
            return Err("This instance is busy, wait for the current task to finish".to_string());
        }
        Ok(())
    }
}

#[derive(Clone, Serialize)]
pub(crate) struct ExitInfo {
    pub(crate) instance_id: String,
    pub(crate) code: Option<i32>,
    pub(crate) error: Option<String>,
    pub(crate) needs_relogin: bool,
    pub(crate) cancelled: bool,
    pub(crate) started: bool,
}

pub(crate) type CmdResult<T> = Result<T, String>;

pub(crate) fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}
