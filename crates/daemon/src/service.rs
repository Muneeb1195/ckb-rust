//! D-Bus service exposing attached devices, profiles and the effect engine.
//!
//! Interface `org.ckb.Rust.Daemon1` on `/org/ckb/Rust/Daemon`, owned as `org.ckb.Rust.Daemon`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use ckb_devices::keymap::Keymap;
use ckb_devices::protocol::bragi;
use zbus::interface;
use zbus::object_server::SignalEmitter;

use crate::engine::{EffectSpec, EngineHandle};
use crate::input::{Action, BindingStore, BindingsConfig, InputRouter, WheelMode, WheelProfile};
use crate::profiles::ProfileStore;

/// A device as seen over D-Bus.
#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub protocol: String,
    pub capabilities: String,
}

impl From<&ckb_devices::DeviceEntry> for DeviceInfo {
    fn from(e: &ckb_devices::DeviceEntry) -> Self {
        Self {
            id: format!("{:04x}:{:04x}", e.vid, e.pid),
            name: e.name.clone(),
            protocol: e.protocol.as_str().to_string(),
            capabilities: e
                .capabilities
                .iter()
                .map(|c| c.as_str())
                .collect::<Vec<_>>()
                .join(","),
        }
    }
}

/// Live USB enumeration of supported Corsair devices.
pub fn enumerate_devices() -> Vec<DeviceInfo> {
    let mut found = Vec::new();
    let Ok(list) = rusb::devices() else {
        return found;
    };
    for device in list.iter() {
        let Ok(desc) = device.device_descriptor() else {
            continue;
        };
        if let Some(entry) = ckb_devices::find(desc.vendor_id(), desc.product_id()) {
            let id = format!("{:04x}:{:04x}", entry.vid, entry.pid);
            if !found.iter().any(|d: &DeviceInfo| d.id == id) {
                found.push(DeviceInfo::from(entry));
            }
        }
    }
    found
}

/// Service state.
pub struct Manager {
    devices: Vec<DeviceInfo>,
    dynamic_devices: bool,
    engines: Arc<Mutex<HashMap<String, EngineHandle>>>,
    active_id: Mutex<String>,
    profiles: ProfileStore,
    bindings: BindingStore,
    router: Option<Arc<InputRouter>>,
    keymaps: Arc<Mutex<HashMap<String, String>>>,
    sync_all: std::sync::atomic::AtomicBool,
}

impl Manager {
    pub fn new(devices: Vec<DeviceInfo>, engine: Option<EngineHandle>) -> Self {
        let mut engines = HashMap::new();
        let active_id = if let Some(e) = engine {
            let id = devices
                .first()
                .map(|d| d.id.clone())
                .unwrap_or_else(|| "default".into());
            engines.insert(id.clone(), e);
            id
        } else {
            String::new()
        };
        Self::with_engines(
            devices,
            false,
            engines,
            HashMap::new(),
            None,
            active_id,
        )
    }

    pub fn with_keymap(
        devices: Vec<DeviceInfo>,
        engine: Option<EngineHandle>,
        keymap: Option<&Keymap>,
        router: Option<Arc<InputRouter>>,
    ) -> Self {
        let mut engines = HashMap::new();
        let mut keymaps = HashMap::new();
        let active_id = devices
            .first()
            .map(|d| d.id.clone())
            .unwrap_or_else(|| "default".into());
        if let Some(e) = engine {
            engines.insert(active_id.clone(), e);
        }
        if let Some(km) = keymap.and_then(|k| serde_json::to_string(k).ok()) {
            keymaps.insert(active_id.clone(), km);
        }
        Self::with_engines(devices, true, engines, keymaps, router, active_id)
    }

    pub fn with_engines(
        devices: Vec<DeviceInfo>,
        dynamic_devices: bool,
        engines: HashMap<String, EngineHandle>,
        keymaps: HashMap<String, String>,
        router: Option<Arc<InputRouter>>,
        active_id: String,
    ) -> Self {
        Self::with_shared_engines(
            devices,
            dynamic_devices,
            Arc::new(Mutex::new(engines)),
            Arc::new(Mutex::new(keymaps)),
            router,
            active_id,
        )
    }

    pub fn with_shared_engines(
        devices: Vec<DeviceInfo>,
        dynamic_devices: bool,
        engines: Arc<Mutex<HashMap<String, EngineHandle>>>,
        keymaps: Arc<Mutex<HashMap<String, String>>>,
        router: Option<Arc<InputRouter>>,
        active_id: String,
    ) -> Self {
        Self {
            devices,
            dynamic_devices,
            engines,
            active_id: Mutex::new(active_id),
            profiles: ProfileStore::user_default(),
            bindings: BindingStore::user_default(),
            router,
            keymaps,
            sync_all: std::sync::atomic::AtomicBool::new(false),
        }
    }

    pub fn register_engine(
        &self,
        id: String,
        handle: EngineHandle,
        keymap_json: Option<String>,
    ) {
        if let Ok(mut map) = self.engines.lock() {
            map.insert(id.clone(), handle);
        }
        if let Some(json) = keymap_json {
            if let Ok(mut km) = self.keymaps.lock() {
                km.insert(id, json);
            }
        }
    }

    pub fn remove_engine(&self, id: &str) -> Option<EngineHandle> {
        let removed = self.engines.lock().ok()?.remove(id);
        if let Ok(mut km) = self.keymaps.lock() {
            km.remove(id);
        }
        removed
    }

    pub fn all_engines(&self) -> Vec<(String, EngineHandle)> {
        self.engines
            .lock()
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default()
    }

    fn active_device_id(&self) -> String {
        self.active_id
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    fn current_devices(&self) -> Vec<DeviceInfo> {
        if self.dynamic_devices {
            enumerate_devices()
        } else {
            self.devices.clone()
        }
    }

    fn engine(&self) -> Result<EngineHandle, zbus::fdo::Error> {
        let id = self.active_device_id();
        self.engines
            .lock()
            .ok()
            .and_then(|m| m.get(&id).or_else(|| m.values().next()).cloned())
            .ok_or_else(|| {
                zbus::fdo::Error::Failed("engine not running (start ckb-rust-daemon with --engine)".into())
            })
    }

    fn optional_engine(&self) -> Option<EngineHandle> {
        let id = self.active_device_id();
        self.engines
            .lock()
            .ok()
            .and_then(|m| m.get(&id).or_else(|| m.values().next()).cloned())
    }

    /// Run an operation against the live `InputRouter` if running, or fall back
    /// to the persistent `BindingStore`.
    fn with_bindings<R>(
        &self,
        via_router: impl FnOnce(&InputRouter) -> Result<R, String>,
        via_store: impl FnOnce(&BindingStore) -> Result<R, String>,
    ) -> Result<R, zbus::fdo::Error> {
        let res = match &self.router {
            Some(router) => via_router(router),
            None => via_store(&self.bindings),
        };
        res.map_err(zbus::fdo::Error::Failed)
    }

    fn current_wheel_mode(&self) -> String {
        self.with_bindings(|r| Ok(r.config().active_wheel), |s| Ok(s.load()?.active_wheel))
            .unwrap_or_else(|_| "volume".into())
    }

    fn current_win_lock(&self) -> bool {
        self.router.as_ref().is_some_and(|r| r.win_lock())
    }

    async fn emit_state(&self, emitter: &SignalEmitter<'_>) {
        let eng = self.optional_engine();
        let effect = eng
            .as_ref()
            .map(EngineHandle::current)
            .unwrap_or_default();
        let pct = eng
            .as_ref()
            .map(EngineHandle::current_brightness_percent)
            .unwrap_or(100);
        crate::engine::save_last_state(&effect, pct);
        let wheel = self.current_wheel_mode();
        let lock = self.current_win_lock();
        let _ = Self::state_changed(emitter, &effect, pct, &wheel, lock).await;
    }
}

async fn run_engine<R: Send + 'static>(
    engine: EngineHandle,
    f: impl FnOnce(EngineHandle) -> Result<R, String> + Send + 'static,
) -> Result<R, zbus::fdo::Error> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f(engine));
    });
    rx.await
        .map_err(|_| zbus::fdo::Error::Failed("engine worker dropped response".into()))?
        .map_err(zbus::fdo::Error::Failed)
}

#[interface(name = "org.ckb.Rust.Daemon1")]
impl Manager {
    /// Attached supported devices, as (id, name, protocol, capabilities).
    async fn list_devices(&self) -> Vec<(String, String, String, String)> {
        self.current_devices()
            .into_iter()
            .map(|d| (d.id, d.name, d.protocol, d.capabilities))
            .collect()
    }

    /// Number of supported devices currently attached.
    async fn device_count(&self) -> u32 {
        self.current_devices().len() as u32
    }

    /// ID (`vid:pid`) of the currently selected engine device.
    async fn active_device(&self) -> String {
        self.active_device_id()
    }

    /// Switch the active engine target device by `vid:pid`.
    async fn set_active_device(&self, id: String) -> Result<String, zbus::fdo::Error> {
        let norm = id.trim().to_ascii_lowercase();
        let exists = self.engines.lock().is_ok_and(|m| m.contains_key(&norm));
        if !exists {
            return Err(zbus::fdo::Error::InvalidArgs(format!(
                "no engine available for device '{id}'"
            )));
        }
        if let Ok(mut active) = self.active_id.lock() {
            *active = norm.clone();
        }
        Ok(norm)
    }

    /// Whether lighting & brightness changes fan out to all attached devices.
    async fn get_sync_all(&self) -> bool {
        self.sync_all.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Enable or disable syncing lighting & brightness across all devices.
    async fn set_sync_all(&self, enabled: bool) {
        self.sync_all
            .store(enabled, std::sync::atomic::Ordering::Relaxed);
    }

    /// Set the running effect: off, rainbow, static:#rrggbb, breathing:#rrggbb,
    /// wave, gradient, pulse, comet, visor, raindrops, reactive, ripple, audio,
    /// perkey, thermal, load, or a composite. Returns the canonical effect name.
    async fn set_effect(
        &self,
        spec: String,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<String, zbus::fdo::Error> {
        let parsed = EffectSpec::parse(&spec).ok_or_else(|| {
            zbus::fdo::Error::InvalidArgs(format!(
                "unknown effect spec '{spec}' (use off, rainbow, static:#rrggbb, breathing:#rrggbb, ...)"
            ))
        })?;
        let name = parsed.name();
        let active_id = self.active_device_id();
        let engine = self.engine()?;
        let res = run_engine(engine, {
            let p = parsed.clone();
            move |e| e.set(p)
        })
        .await;
        if self.sync_all.load(std::sync::atomic::Ordering::Relaxed) {
            for (id, other) in self.all_engines() {
                if id != active_id {
                    let p = parsed.clone();
                    let _ = run_engine(other, move |e| e.set(p)).await;
                }
            }
        }
        res?;
        self.emit_state(&emitter).await;
        Ok(name)
    }

    /// Name of the effect currently applied.
    async fn current_effect(&self) -> String {
        self.optional_engine()
            .as_ref()
            .map(EngineHandle::current)
            .unwrap_or_default()
    }

    /// Set the hardware brightness level (0-3).
    async fn set_brightness(&self, level: u8) -> Result<(), zbus::fdo::Error> {
        if level > 3 {
            return Err(zbus::fdo::Error::InvalidArgs(format!(
                "brightness {level} out of range (0-3)"
            )));
        }
        let active_id = self.active_device_id();
        let engine = self.engine()?;
        let res = run_engine(engine, move |e| e.brightness(level)).await;
        if self.sync_all.load(std::sync::atomic::Ordering::Relaxed) {
            for (id, other) in self.all_engines() {
                if id != active_id {
                    let _ = run_engine(other, move |e| e.brightness(level)).await;
                }
            }
        }
        res?;
        if let Some(router) = &self.router {
            router.on_brightness_changed();
        }
        Ok(())
    }

    /// Current brightness level (0-3).
    async fn current_brightness(&self) -> u8 {
        self.optional_engine()
            .as_ref()
            .map(EngineHandle::current_brightness)
            .unwrap_or_default()
    }

    /// Set the hardware brightness percentage (0-100).
    async fn set_brightness_percent(
        &self,
        pct: u8,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), zbus::fdo::Error> {
        if pct > 100 {
            return Err(zbus::fdo::Error::InvalidArgs(format!(
                "brightness {pct}% out of range (0-100)"
            )));
        }
        let active_id = self.active_device_id();
        let engine = self.engine()?;
        let res = run_engine(engine, move |e| e.brightness_percent(pct)).await;
        if self.sync_all.load(std::sync::atomic::Ordering::Relaxed) {
            for (id, other) in self.all_engines() {
                if id != active_id {
                    let _ = run_engine(other, move |e| e.brightness_percent(pct)).await;
                }
            }
        }
        res?;
        if let Some(router) = &self.router {
            router.on_brightness_changed();
        }
        self.emit_state(&emitter).await;
        Ok(())
    }

    /// Current brightness percentage (0-100).
    async fn current_brightness_percent(&self) -> u8 {
        self.optional_engine()
            .as_ref()
            .map(EngineHandle::current_brightness_percent)
            .unwrap_or(100)
    }

    /// JSON-encoded key bindings and Control Wheel mode.
    async fn get_bindings(&self) -> Result<String, zbus::fdo::Error> {
        let cfg: BindingsConfig = self.with_bindings(|r| Ok(r.config()), |s| s.load())?;
        serde_json::to_string(&cfg).map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }

    /// Set or replace a key binding from a JSON-encoded [`Action`].
    async fn set_binding(
        &self,
        key_id: String,
        action_json: String,
    ) -> Result<(), zbus::fdo::Error> {
        let action: Action = serde_json::from_str(&action_json)
            .map_err(|e| zbus::fdo::Error::InvalidArgs(format!("invalid action JSON: {e}")))?;
        self.with_bindings(
            |r| r.set_binding(&key_id, action.clone()).map(|_| ()),
            |s| s.set_binding(&key_id, action.clone()).map(|_| ()),
        )
    }

    /// Remove a custom key binding.
    async fn clear_binding(&self, key_id: String) -> Result<(), zbus::fdo::Error> {
        self.with_bindings(
            |r| r.clear_binding(&key_id).map(|_| ()),
            |s| s.clear_binding(&key_id).map(|_| ()),
        )
    }

    /// Set the active Control Wheel profile by ID (built-in or custom).
    async fn set_wheel_mode(
        &self,
        mode: String,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), zbus::fdo::Error> {
        let id = mode.trim().to_string();
        let fallback = WheelMode::parse(&id);
        let ok = self.with_bindings(
            |r| {
                if r.set_active_wheel(&id).is_ok() {
                    Ok(true)
                } else if let Some(parsed) = fallback {
                    r.set_wheel_mode(parsed).map(|_| true)
                } else {
                    Ok(false)
                }
            },
            |s| {
                if s.set_active_wheel(&id).is_ok() {
                    Ok(true)
                } else if let Some(parsed) = fallback {
                    s.set_wheel_mode(parsed).map(|_| true)
                } else {
                    Ok(false)
                }
            },
        )?;
        if !ok {
            return Err(zbus::fdo::Error::InvalidArgs(format!(
                "unknown wheel profile '{id}'"
            )));
        }
        self.emit_state(&emitter).await;
        Ok(())
    }

    /// Replace and persist the full list of customizable Control Wheel profiles.
    async fn save_wheel_profiles(
        &self,
        profiles_json: String,
        active_id: String,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), zbus::fdo::Error> {
        let profiles: Vec<WheelProfile> = serde_json::from_str(&profiles_json)
            .map_err(|e| zbus::fdo::Error::InvalidArgs(format!("invalid wheel profiles: {e}")))?;
        self.with_bindings(
            |r| r.save_wheel_profiles(profiles.clone(), &active_id).map(|_| ()),
            |s| s.save_wheel_profiles(profiles.clone(), &active_id).map(|_| ()),
        )?;
        self.emit_state(&emitter).await;
        Ok(())
    }

    /// Device details for the active engine device:
    /// `(app version, bootloader version, poll-rate index)`.
    async fn device_details(&self) -> Result<(u32, u32, u8), zbus::fdo::Error> {
        let engine = self.engine()?.clone();
        run_engine(engine, |e| e.identity()).await
    }

    /// Set the polling rate in Hz (125, 250, 500, 1000, 2000, 4000 or 8000).
    async fn set_poll_rate(&self, hz: u32) -> Result<(), zbus::fdo::Error> {
        let index = u16::try_from(hz)
            .ok()
            .and_then(bragi::poll_index)
            .ok_or_else(|| {
                zbus::fdo::Error::InvalidArgs(format!(
                    "unsupported polling rate {hz} Hz (use 125, 250, 500, 1000, 2000, 4000 or 8000)"
                ))
            })?;
        let engine = self.engine()?.clone();
        run_engine(engine, move |e| e.set_poll_rate(index).map(|_| ())).await
    }

    /// `(battery_percent, battery_status)` for wireless devices; `(0, 0)` otherwise.
    async fn battery_status(&self) -> (u8, u8) {
        let Some(engine) = self.optional_engine() else {
            return (0, 0);
        };
        run_engine(engine, |e| e.battery())
            .await
            .unwrap_or((0, 0))
    }

    /// Current Win-Lock state.
    async fn get_win_lock(&self) -> bool {
        self.router.as_ref().is_some_and(|r| r.win_lock())
    }

    /// Toggle Win-Lock state.
    async fn set_win_lock(
        &self,
        locked: bool,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), zbus::fdo::Error> {
        let router = self.router.as_ref().ok_or_else(|| {
            zbus::fdo::Error::Failed("input router not running (start with --engine)".into())
        })?;
        router.set_win_lock(locked);
        self.emit_state(&emitter).await;
        Ok(())
    }

    /// Get mouse angle snapping.
    async fn get_angle_snap(&self) -> Result<bool, zbus::fdo::Error> {
        let engine = self.engine()?;
        run_engine(engine, |e| e.angle_snap()).await
    }

    /// Toggle mouse angle snapping.
    async fn set_angle_snap(&self, enabled: bool) -> Result<(), zbus::fdo::Error> {
        let engine = self.engine()?;
        run_engine(engine, move |e| e.set_angle_snap(enabled).map(|_| ())).await
    }

    /// Get mouse DPI as `(stage 0..=4, x_dpi, y_dpi)`.
    async fn get_dpi(&self) -> Result<(u8, u16, u16), zbus::fdo::Error> {
        let engine = self.engine()?;
        run_engine(engine, |e| e.dpi()).await
    }

    /// Set mouse DPI stage (`0..=4`) and X/Y DPI (`100..=26000`).
    async fn set_dpi(&self, stage: u8, x: u16, y: u16) -> Result<(), zbus::fdo::Error> {
        let engine = self.engine()?;
        run_engine(engine, move |e| e.set_dpi(stage, x, y).map(|_| ())).await
    }

    /// JSON-encoded physical keymap and LED layout for the active device.
    /// Returns an empty string when no keymap is registered for the device.
    async fn get_keymap(&self) -> String {
        let id = self.active_device_id();
        self.keymaps
            .lock()
            .ok()
            .and_then(|m| m.get(&id).or_else(|| m.values().next()).cloned())
            .unwrap_or_default()
    }

    /// Saved profiles, as (name, effect, brightness).
    async fn list_profiles(&self) -> Result<Vec<(String, String, u8)>, zbus::fdo::Error> {
        let profiles = self.profiles.load().map_err(zbus::fdo::Error::Failed)?;
        Ok(profiles
            .into_iter()
            .map(|p| (p.name, p.effect, p.brightness))
            .collect())
    }

    /// Save (or replace) a named profile including current bindings and wheel
    /// mode. Returns the stored canonical effect.
    async fn save_profile(
        &self,
        name: String,
        spec: String,
        brightness: u8,
    ) -> Result<String, zbus::fdo::Error> {
        let cfg = self.with_bindings(|r| Ok(r.config()), |s| s.load()).ok();
        let profile = self
            .profiles
            .upsert_with_bindings(&name, &spec, brightness, cfg)
            .map_err(zbus::fdo::Error::InvalidArgs)?;
        Ok(profile.effect)
    }

    /// Delete a saved profile.
    async fn delete_profile(&self, name: String) -> Result<(), zbus::fdo::Error> {
        self.profiles
            .delete(&name)
            .map_err(zbus::fdo::Error::Failed)
    }

    /// Apply a saved profile (brightness and effect). Returns the effect name.
    async fn apply_profile(
        &self,
        name: String,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<String, zbus::fdo::Error> {
        let profile = self.profiles.get(&name).map_err(zbus::fdo::Error::Failed)?;
        let parsed = EffectSpec::parse(&profile.effect).ok_or_else(|| {
            zbus::fdo::Error::Failed(format!(
                "profile '{name}' has an unsupported effect '{}'",
                profile.effect
            ))
        })?;
        let engine = self.engine()?.clone();
        let out = parsed.name();
        let brightness = profile.brightness;
        run_engine(engine, move |e| {
            e.brightness(brightness)?;
            e.set(parsed)
        })
        .await?;
        if let Some(cfg) = profile.bindings {
            let _ = self.with_bindings(
                |r| r.apply_config(cfg.clone()),
                |s| s.save(&cfg),
            );
        }
        self.emit_state(&emitter).await;
        Ok(out)
    }

    /// Import a `ckb-next` `.ckb` profile text into the profile store.
    async fn import_ckb_profile(
        &self,
        name: String,
        contents: String,
    ) -> Result<String, zbus::fdo::Error> {
        let profile = self
            .profiles
            .import_ckb(&name, &contents)
            .map_err(zbus::fdo::Error::InvalidArgs)?;
        Ok(profile.effect)
    }

    /// Return `(name, app_match)` pairs for all saved profiles.
    async fn list_profile_rules(&self) -> Result<Vec<(String, String)>, zbus::fdo::Error> {
        let profiles = self.profiles.load().map_err(zbus::fdo::Error::Failed)?;
        Ok(profiles
            .into_iter()
            .map(|p| (p.name, p.app_match.unwrap_or_default()))
            .collect())
    }

    /// Set or clear the comma-separated process match rule for auto-switching.
    async fn set_profile_app_match(
        &self,
        name: String,
        pattern: String,
    ) -> Result<(), zbus::fdo::Error> {
        self.profiles
            .set_app_match(&name, &pattern)
            .map(|_| ())
            .map_err(zbus::fdo::Error::InvalidArgs)
    }

    /// Accept live PipeWire volume/mute state from the user-session tray helper
    /// when the daemon runs as a root system service.
    async fn report_volume(&self, pct: u8, muted: bool) {
        if let Some(router) = &self.router {
            router.set_external_volume(pct, muted);
        }
    }

    /// Emitted whenever lighting, brightness, wheel mode, or Win-Lock changes
    /// so frontends stay synced in real time.
    #[zbus(signal)]
    pub async fn state_changed(
        emitter: &SignalEmitter<'_>,
        effect: &str,
        brightness_pct: u8,
        wheel_mode: &str,
        win_lock: bool,
    ) -> zbus::Result<()>;

    /// Emitted when supported Corsair devices are plugged in or removed.
    #[zbus(signal)]
    pub async fn devices_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    /// Emitted when running as a root system service so the user-session tray
    /// helper executes `Action::Command` bindings as the logged-in user.
    #[zbus(signal)]
    pub async fn run_user_command(
        emitter: &SignalEmitter<'_>,
        command: &str,
    ) -> zbus::Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_converts_to_dbus_info() {
        let entry = ckb_devices::find(0x1b1c, 0x1bc5).expect("K100 in table");
        let info = DeviceInfo::from(entry);
        assert_eq!(info.id, "1b1c:1bc5");
        assert_eq!(info.protocol, "bragi");
        assert!(info.capabilities.contains("per_key_rgb"));
    }

    #[test]
    fn manager_without_engine_reports_error() {
        let m = Manager::new(Vec::new(), None);
        assert!(m.engine().is_err());
    }

    #[test]
    fn poll_rate_mapping() {
        assert_eq!(bragi::poll_index(125), Some(1));
        assert_eq!(bragi::poll_index(250), Some(2));
        assert_eq!(bragi::poll_index(500), Some(3));
        assert_eq!(bragi::poll_index(1000), Some(4));
        assert_eq!(bragi::poll_index(2000), Some(5));
        assert_eq!(bragi::poll_index(4000), Some(6));
        assert_eq!(bragi::poll_index(8000), Some(7));
        assert_eq!(bragi::poll_index(333), None);
    }

    #[test]
    fn manager_registers_and_removes_engines_dynamically() {
        let m = Manager::new(Vec::new(), None);
        assert!(m.engine().is_err());
        let handle = crate::engine::spawn(0x1b1c, 0x1bc5);
        m.register_engine("1b1c:1bc5".into(), handle, Some("{}".into()));
        assert_eq!(m.all_engines().len(), 1);
        assert!(m.engine().is_ok());
        let removed = m.remove_engine("1b1c:1bc5").expect("engine removed");
        removed.shutdown();
        assert!(m.all_engines().is_empty());
        assert!(m.engine().is_err());
    }

    #[tokio::test]
    async fn sync_all_fans_out_effect_to_all_engines() {
        let m = Manager::new(Vec::new(), None);
        assert!(!m.get_sync_all().await);
        m.set_sync_all(true).await;
        assert!(m.get_sync_all().await);
    }
}
