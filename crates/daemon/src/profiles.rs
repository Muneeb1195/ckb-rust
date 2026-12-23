//! Saved lighting profiles persisted as JSON under the user's config dir.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::engine::EffectSpec;
use crate::input::BindingsConfig;

/// A named lighting look: an effect spec, brightness level, and optional
/// bundled key bindings + Control Wheel mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub effect: String,
    pub brightness: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bindings: Option<BindingsConfig>,
}

/// JSON-backed profile store. The file is created on first save.
#[derive(Debug, Clone)]
pub struct ProfileStore {
    path: PathBuf,
}

impl ProfileStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Standard location: `$XDG_CONFIG_HOME/ckb-parity/profiles.json`.
    pub fn user_default() -> Self {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from(".config"));
        Self::new(base.join("ckb-parity").join("profiles.json"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Load all profiles; a missing file is an empty list.
    pub fn load(&self) -> Result<Vec<Profile>, String> {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("cannot read profiles: {e}")),
        };
        let mut profiles: Vec<Profile> =
            serde_json::from_str(&text).map_err(|e| format!("invalid profiles file: {e}"))?;
        // Keep names sorted so the GUI and CLI show a stable order.
        profiles.sort_by_key(|p| p.name.to_lowercase());
        Ok(profiles)
    }

    fn save_all(&self, profiles: &[Profile]) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("cannot create config dir: {e}"))?;
        }
        let text = serde_json::to_string_pretty(profiles)
            .map_err(|e| format!("cannot encode profiles: {e}"))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, text).map_err(|e| format!("cannot write profiles: {e}"))?;
        fs::rename(&tmp, &self.path).map_err(|e| format!("cannot replace profiles: {e}"))?;
        Ok(())
    }

    /// Validate and add or replace a profile with the same name.
    pub fn upsert(&self, name: &str, effect: &str, brightness: u8) -> Result<Profile, String> {
        self.upsert_with_bindings(name, effect, brightness, None)
    }

    /// Validate and save a profile including optional key bindings & wheel mode.
    pub fn upsert_with_bindings(
        &self,
        name: &str,
        effect: &str,
        brightness: u8,
        bindings: Option<BindingsConfig>,
    ) -> Result<Profile, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("profile name cannot be empty".into());
        }
        if name.chars().count() > 48 {
            return Err("profile name is too long (max 48 characters)".into());
        }
        if brightness > 3 {
            return Err(format!("brightness {brightness} out of range (0-3)"));
        }
        let parsed =
            EffectSpec::parse(effect).ok_or_else(|| format!("unknown effect spec '{effect}'"))?;
        let profile = Profile {
            name: name.to_string(),
            effect: parsed.name(),
            brightness,
            bindings,
        };
        let mut profiles = self.load()?;
        match profiles.iter_mut().find(|p| p.name == profile.name) {
            Some(existing) => *existing = profile.clone(),
            None => profiles.push(profile.clone()),
        }
        profiles.sort_by_key(|p| p.name.to_lowercase());
        self.save_all(&profiles)?;
        Ok(profile)
    }

    pub fn get(&self, name: &str) -> Result<Profile, String> {
        self.load()?
            .into_iter()
            .find(|p| p.name == name)
            .ok_or_else(|| format!("no profile named '{name}'"))
    }

    pub fn delete(&self, name: &str) -> Result<(), String> {
        let mut profiles = self.load()?;
        let before = profiles.len();
        profiles.retain(|p| p.name != name);
        if profiles.len() == before {
            return Err(format!("no profile named '{name}'"));
        }
        self.save_all(&profiles)
    }

    /// Import a `ckb-next` `.ckb` profile file into this store.
    pub fn import_ckb(&self, name: &str, contents: &str) -> Result<Profile, String> {
        let (effect, brightness) = parse_ckb_profile(contents)?;
        self.upsert(name, &effect, brightness)
    }
}

/// Parse a `ckb-next` `.ckb` text/INI profile into `(canonical_effect_spec, brightness_0_3)`.
///
/// Recognizes `key:rrggbb` or `key=rrggbb` (with optional leading `#`) and
/// uniform `all:rrggbb` entries.
pub fn parse_ckb_profile(contents: &str) -> Result<(String, u8), String> {
    let mut pairs = std::collections::BTreeMap::new();
    let mut all_color: Option<String> = None;

    for raw in contents.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') || line.starts_with(';') {
            continue;
        }
        let sep = match (line.find(':'), line.find('=')) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => continue,
        };
        let key = line[..sep].trim().to_ascii_lowercase();
        let val = line[sep + 1..].trim().trim_start_matches('#').to_ascii_lowercase();
        if key.is_empty() || val.len() != 6 || !val.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        if key == "all" {
            all_color = Some(format!("#{val}"));
        } else {
            pairs.insert(key, format!("#{val}"));
        }
    }

    let spec = if !pairs.is_empty() {
        let body = pairs
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(";");
        format!("perkey:{body}")
    } else if let Some(hex) = all_color {
        format!("static:{hex}")
    } else {
        return Err("no recognizable RGB entries found in .ckb file".into());
    };

    let parsed = EffectSpec::parse(&spec)
        .ok_or_else(|| "imported .ckb entries could not be parsed".to_string())?;
    Ok((parsed.name(), 3))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str) -> ProfileStore {
        let dir = std::env::temp_dir().join(format!(
            "ckb-profiles-test-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        ProfileStore::new(dir.join("profiles.json"))
    }

    #[test]
    fn missing_file_is_empty() {
        let store = temp_store("missing");
        assert!(store.load().unwrap().is_empty());
    }

    #[test]
    fn upsert_get_delete_round_trip() {
        let store = temp_store("roundtrip");
        assert!(store.upsert("", "static:#ff0000", 2).is_err());
        assert!(store.upsert("bad", "nope", 2).is_err());
        assert!(store.upsert("bad", "static:#ff0000", 4).is_err());

        let saved = store.upsert(" Evening ", "breathing:#4F8CFF", 2).unwrap();
        assert_eq!(saved.name, "Evening");
        assert_eq!(saved.effect, "breathing:#4f8cff");
        store.upsert("Work", "rainbow", 3).unwrap();
        // Same name replaces instead of duplicating.
        store.upsert("Evening", "wave:#00ff88", 1).unwrap();

        let all = store.load().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].name, "Evening");
        assert_eq!(all[0].effect, "wave:#00ff88");
        assert_eq!(all[1].name, "Work");
        assert_eq!(store.get("Work").unwrap().brightness, 3);

        store.delete("Evening").unwrap();
        assert_eq!(store.load().unwrap().len(), 1);
        assert!(store.delete("Evening").is_err());
        let _ = fs::remove_dir_all(store.path().parent().unwrap());
    }

    #[test]
    fn imports_ckb_profile_colors() {
        let sample = "
# sample ckb-next export
[RGB]
w:ff0000
a:00ff00
s=#0000ff
d=ffff00
";
        let (spec, bright) = parse_ckb_profile(sample).unwrap();
        assert_eq!(bright, 3);
        assert_eq!(spec, "perkey:a=#00ff00;d=#ffff00;s=#0000ff;w=#ff0000");

        let (uniform, _) = parse_ckb_profile("all:4f8cff\n").unwrap();
        assert_eq!(uniform, "static:#4f8cff");
        assert!(parse_ckb_profile("[empty]\n# nothing\n").is_err());
    }

    #[test]
    fn profile_bundles_bindings_and_loads_legacy_json() {
        let store = temp_store("bindings");
        // Legacy JSON without `bindings` field loads cleanly.
        let legacy = r#"[{"name":"Old","effect":"rainbow","brightness":2}]"#;
        fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        fs::write(store.path(), legacy).unwrap();
        assert_eq!(store.get("Old").unwrap().bindings, None);

        let mut cfg = BindingsConfig::default();
        cfg.bindings
            .insert("g1".into(), crate::input::Action::CycleProfile);
        cfg.wheel_mode = crate::input::WheelMode::Brightness;
        store
            .upsert_with_bindings("Game", "static:#ff0000", 3, Some(cfg.clone()))
            .unwrap();
        assert_eq!(store.get("Game").unwrap().bindings, Some(cfg));
        let _ = fs::remove_dir_all(store.path().parent().unwrap());
    }
}
