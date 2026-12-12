use std::path::Path;

use packwiz::Manifest;
use serde::{Deserialize, Serialize};

use super::Layer;
use crate::error::{CoreError, Result};
use crate::instance::PackSource;

pub const FILE: &str = "brassworks.toml";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BaseSpec {
    pub base: BasePack,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BasePack {
    pub source: String,
    pub project: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<String>,
}

impl BaseSpec {
    pub fn parse(text: &str) -> Result<Self> {
        let spec: BaseSpec = toml::from_str(text)
            .map_err(|e| CoreError::Modpack(format!("{FILE} is invalid: {e}")))?;
        let base = &spec.base;
        if !matches!(base.source.as_str(), "curseforge" | "modrinth") {
            return Err(CoreError::Modpack(format!(
                "{FILE}: base source must be \"curseforge\" or \"modrinth\", not \"{}\"",
                base.source
            )));
        }
        if base.project.trim().is_empty() || base.version.trim().is_empty() {
            return Err(CoreError::Modpack(format!(
                "{FILE}: the base pack needs a project and a pinned version"
            )));
        }
        Ok(spec)
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }

    pub fn pack_source(&self) -> PackSource {
        let b = &self.base;
        if b.source == "curseforge" {
            PackSource::Curseforge {
                project_id: b.project.clone(),
                file_id: b.version.clone(),
            }
        } else {
            PackSource::Modrinth {
                project_id: Some(b.project.clone()),
                version_id: b.version.clone(),
            }
        }
    }

    pub fn from_pack(pack: &PackSource, name: Option<String>) -> Option<Self> {
        let (source, project, version) = match pack {
            PackSource::Curseforge { project_id, file_id } => {
                ("curseforge", project_id.clone(), file_id.clone())
            }
            PackSource::Modrinth { project_id: Some(p), version_id } => {
                ("modrinth", p.clone(), version_id.clone())
            }
            _ => return None,
        };
        Some(BaseSpec {
            base: BasePack {
                source: source.to_string(),
                project,
                version,
                name,
                remove: Vec::new(),
            },
        })
    }
}

pub fn layer_for(overlay: &Manifest, spec: &BaseSpec) -> Layer {
    let mut layer = Layer {
        remove: spec.base.remove.clone(),
        ..Layer::default()
    };
    for path in overlay.files.keys() {
        layer.owned.insert(path.clone());
    }
    for m in &overlay.mods {
        layer.owned.insert(m.path.clone());
        if let Some(id) = m.curseforge_id {
            layer.drop_curseforge.insert(id);
        }
        if let Some(id) = &m.modrinth_id {
            layer.drop_modrinth.insert(id.clone());
        }
    }
    layer
}

pub fn base_current(old: &Manifest, spec: &BaseSpec, key: &str, game_dir: &Path) -> bool {
    if old.pack_version != spec.base.version || old.index_hash != key {
        return false;
    }
    if old.failures.iter().any(|f| f.reason != super::MANUAL_REASON) {
        return false;
    }
    old.files.keys().all(|rel| {
        packwiz::safe_join(game_dir, rel).is_some_and(|p| {
            p.exists() || p.with_file_name(format!("{}.disabled", p.file_name().unwrap_or_default().to_string_lossy())).exists()
        })
    })
}

pub fn remove_base(game_dir: &Path, base: &Manifest, overlay: &Manifest) {
    for rel in base.files.keys() {
        if overlay.files.contains_key(rel) {
            continue;
        }
        if let Some(path) = packwiz::safe_join(game_dir, rel) {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use packwiz::{FileRecord, ManagedMod};

    const SPEC: &str = r#"
[base]
source = "curseforge"
project = "925200"
version = "6145797"
name = "All the Mods 10"
remove = ["mods/ftb-*.jar", "config/foo.toml"]
"#;

    #[test]
    fn parses_and_round_trips() {
        let spec = BaseSpec::parse(SPEC).unwrap();
        assert_eq!(spec.base.project, "925200");
        assert_eq!(
            spec.pack_source(),
            PackSource::Curseforge { project_id: "925200".into(), file_id: "6145797".into() }
        );
        assert_eq!(BaseSpec::parse(&spec.to_toml()).unwrap(), spec);
    }

    #[test]
    fn rejects_bad_specs() {
        assert!(BaseSpec::parse("[base]\nsource = \"ftb\"\nproject = \"1\"\nversion = \"2\"").is_err());
        assert!(BaseSpec::parse("[base]\nsource = \"modrinth\"\nproject = \"\"\nversion = \"2\"").is_err());
        assert!(BaseSpec::parse("nope").is_err());
    }

    #[test]
    fn overlay_owns_its_files_and_replaces_projects() {
        let spec = BaseSpec::parse(SPEC).unwrap();
        let mut overlay = Manifest::default();
        overlay.files.insert(
            "config/jei.toml".into(),
            FileRecord { hash: "x".into(), hash_format: "sha256".into() },
        );
        overlay.mods.push(ManagedMod {
            name: "JEI".into(),
            filename: "jei-new.jar".into(),
            path: "mods/jei-new.jar".into(),
            side: "both".into(),
            category: "mods".into(),
            modrinth_id: Some("u6dRKJwZ".into()),
            modrinth_version: None,
            source: "modrinth".into(),
            curseforge_id: Some(238222),
            curseforge_file: None,
        });
        let layer = layer_for(&overlay, &spec);
        assert!(layer.skips("config/jei.toml"));
        assert!(layer.skips("mods/jei-new.jar"));
        assert!(layer.skips("mods/ftb-chunks-2.0.jar"));
        assert!(layer.skips("config/foo.toml"));
        assert!(!layer.skips("mods/ftb/other.jar"));
        assert!(!layer.skips("mods/create.jar"));
        assert!(layer.drop_curseforge.contains(&238222));
        assert!(layer.drop_modrinth.contains("u6dRKJwZ"));
    }

    #[test]
    fn base_is_current_only_for_same_version_layer_and_files() {
        let dir = tempfile::tempdir().unwrap();
        let spec = BaseSpec::parse(SPEC).unwrap();
        let mut m = Manifest { pack_version: "6145797".into(), index_hash: "k".into(), ..Manifest::default() };
        m.files.insert("mods/a.jar".into(), FileRecord { hash: "h".into(), hash_format: "sha512".into() });
        assert!(!base_current(&m, &spec, "k", dir.path()));
        std::fs::create_dir_all(dir.path().join("mods")).unwrap();
        std::fs::write(dir.path().join("mods/a.jar.disabled"), b"x").unwrap();
        assert!(base_current(&m, &spec, "k", dir.path()));
        assert!(!base_current(&m, &spec, "other", dir.path()));
        m.pack_version = "1".into();
        assert!(!base_current(&m, &spec, "k", dir.path()));
    }
}
