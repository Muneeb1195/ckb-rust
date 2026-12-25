//! Shared config directory resolution and atomic JSON I/O.

use std::fs;
use std::future::poll_fn;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::OnceLock;

use serde::de::DeserializeOwned;
use serde::Serialize;

const APP_DIR: &str = "ckb-rust";

static CONFIG_OVERRIDE: OnceLock<PathBuf> = OnceLock::new();

/// Explicitly override the config/state directory (used by `--system` and `--config-dir`).
/// Must be called before the first call to [`config_dir`].
pub fn set_config_dir(dir: PathBuf) {
    let _ = CONFIG_OVERRIDE.set(dir);
}

/// Resolve the config directory from explicit override, env var, or XDG base.
pub fn resolve_config_dir(
    override_dir: Option<&Path>,
    env_dir: Option<&Path>,
    xdg_base: &Path,
) -> PathBuf {
    if let Some(dir) = override_dir {
        return dir.to_path_buf();
    }
    if let Some(dir) = env_dir {
        if !dir.as_os_str().is_empty() {
            return dir.to_path_buf();
        }
    }
    xdg_base.join(APP_DIR)
}

/// Base `$XDG_CONFIG_HOME` directory (falling back to `$HOME/.config`).
pub fn xdg_config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from(".config"))
}

/// Resolved config directory (`--config-dir`/`--system` override,
/// `CKB_RUST_CONFIG_DIR` env var, or `$XDG_CONFIG_HOME/ckb-rust`).
pub fn config_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let env_dir = std::env::var_os("CKB_RUST_CONFIG_DIR").map(PathBuf::from);
        let base = xdg_config_home();
        resolve_config_dir(
            CONFIG_OVERRIDE.get().map(PathBuf::as_path),
            env_dir.as_deref(),
            &base,
        )
    })
    .as_path()
}

/// Read and deserialize a JSON file, returning `None` if missing or invalid.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Serialize `value` as pretty JSON and write it atomically via a `.tmp` file.
pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("cannot create config dir: {e}"))?;
    }
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| format!("cannot encode {}: {e}", path.display()))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("cannot replace {}: {e}", path.display()))?;
    Ok(())
}

/// Poll the next item from an `Unpin` `futures_core::Stream`.
pub async fn next_stream_item<S>(stream: &mut S) -> Option<S::Item>
where
    S: zbus::export::futures_core::Stream + Unpin,
{
    poll_fn(|cx| zbus::export::futures_core::Stream::poll_next(Pin::new(&mut *stream), cx)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("ckb-rust-config-{tag}-{nanos}"))
    }

    #[test]
    fn atomic_json_round_trip() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("sample.json");
        let data = vec!["alpha".to_string(), "beta".to_string()];
        write_json_atomic(&path, &data).unwrap();
        let loaded: Vec<String> = read_json(&path).unwrap();
        assert_eq!(loaded, data);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_config_dir_precedence() {
        let xdg = Path::new("/home/u/.config");
        let env = Path::new("/tmp/env-ckb");
        let ovr = Path::new("/var/lib/ckb-rust");
        assert_eq!(
            resolve_config_dir(Some(ovr), Some(env), xdg),
            PathBuf::from(ovr)
        );
        assert_eq!(
            resolve_config_dir(None, Some(env), xdg),
            PathBuf::from(env)
        );
        assert_eq!(
            resolve_config_dir(None, Some(Path::new("")), xdg),
            xdg.join("ckb-rust")
        );
        assert_eq!(resolve_config_dir(None, None, xdg), xdg.join("ckb-rust"));
    }
}
