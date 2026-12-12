use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

fn default_locale() -> String {
    "en".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherSettings {
    pub default_max_memory_mb: u32,
    pub default_min_memory_mb: u32,
    pub java_path: Option<String>,
    pub java_policy: String,
    pub keep_open: bool,
    pub theme: String,
    #[serde(default)]
    pub accent_color: Option<String>,
    pub pack_url: Option<String>,
    pub dev_mode: bool,
    pub curseforge_api_key: Option<String>,
    #[serde(default)]
    pub github_token: Option<String>,
    #[serde(default)]
    pub forge_tokens: std::collections::BTreeMap<String, String>,
    pub selected_instance: Option<String>,

    pub pre_launch_command: Option<String>,
    pub post_exit_command: Option<String>,
    pub launch_behavior: String,
    pub default_resolution: Option<(u16, u16)>,
    pub start_minimized: bool,

    pub console_on_launch: bool,
    pub console_on_crash: bool,
    pub console_on_quit: bool,

    pub record_playtime: bool,
    pub show_playtime: bool,
    pub sandbox: bool,
    pub playtime_in_hours: bool,

    pub discord_rpc: bool,
    pub reduce_motion: bool,

        #[serde(default = "default_locale")]
    pub locale: String,

            #[serde(default)]
    pub pseudo_localize: bool,

            #[serde(default)]
    pub high_contrast: bool,

    #[serde(default)]
    pub close_to_tray: bool,

    #[serde(default = "default_true", alias = "show_featured_servers")]
    pub show_featured: bool,

    #[serde(default)]
    pub global_files_enabled: bool,

    #[serde(default)]
    pub instance_folders: Vec<InstanceFolder>,

    #[serde(default)]
    pub folders_above_instances: bool,

    #[serde(default)]
    pub advanced_mode: bool,

    pub auto_update: bool,
    pub last_version: Option<String>,

            pub download_concurrency: usize,

    #[serde(default = "default_download_folders")]
    pub manual_download_folders: Vec<String>,
}

pub fn default_download_dir() -> Option<String> {
    dirs::download_dir().map(|p| p.to_string_lossy().to_string())
}

fn default_download_folders() -> Vec<String> {
    default_download_dir().into_iter().collect()
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct InstanceFolder {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub collapsed: bool,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            default_max_memory_mb: 4096,
            default_min_memory_mb: 512,
            java_path: None,
            java_policy: "auto".to_string(),
            keep_open: true,
            theme: "brass-grey".to_string(),
            accent_color: None,
            pack_url: None,
            dev_mode: false,
            curseforge_api_key: None,
            github_token: None,
            forge_tokens: std::collections::BTreeMap::new(),
            selected_instance: None,

            pre_launch_command: None,
            post_exit_command: None,
            launch_behavior: "keep".to_string(),
            default_resolution: None,
            start_minimized: false,

            console_on_launch: false,
            console_on_crash: true,
            console_on_quit: false,

            record_playtime: true,
            show_playtime: true,
            sandbox: false,
            playtime_in_hours: false,

            discord_rpc: true,
            reduce_motion: false,
            locale: default_locale(),
            pseudo_localize: false,
            high_contrast: false,
            close_to_tray: false,
            show_featured: true,
            global_files_enabled: false,
            instance_folders: Vec::new(),
            folders_above_instances: false,
            advanced_mode: false,

            auto_update: true,
            last_version: None,
            download_concurrency: packwiz::DEFAULT_CONCURRENCY,
            manual_download_folders: default_download_folders(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LauncherSettings;

    #[test]
    fn global_files_are_disabled_by_default() {
        assert!(!LauncherSettings::default().global_files_enabled);
    }

    #[test]
    fn older_settings_disable_global_files_when_the_field_is_missing() {
        let settings: LauncherSettings = serde_json::from_str("{}").unwrap();
        assert!(!settings.global_files_enabled);
    }
}
