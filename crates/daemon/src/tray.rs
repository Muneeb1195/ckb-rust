//! Daemon-hosted system tray icon via `org.kde.StatusNotifierItem` and
//! `com.canonical.dbusmenu`.
//!
//! Runs directly on the daemon's existing `zbus` session connection so no GUI
//! toolkit or WebKitGTK process stays resident when the window is closed.
//! Left-click opens `ckb-rust-gui`; right-click provides quick actions for profiles,
//! brightness, hardware mode, and quitting the daemon.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::Notify;
use zbus::fdo::DBusProxy;
use zbus::interface;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use crate::engine::{EffectSpec, EngineHandle};
use crate::profiles::ProfileStore;

const SNI_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
const BUS_NAME: &str = "org.ckb.Rust.Daemon";
const GUI_BUS_NAME: &str = "org.ckb.Rust.Gui";
const GUI_BUS_PATH: &str = "/org/ckb/Rust/Gui";
const GUI_BUS_IFACE: &str = "org.ckb.Rust.Gui1";
const WATCHER_NAME: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";

const MENU_ROOT: i32 = 0;
const MENU_OPEN: i32 = 1;
const MENU_SEP_TOP: i32 = 2;
const MENU_PROFILES: i32 = 10;
const MENU_BRIGHTNESS: i32 = 20;
const MENU_BRIGHTNESS_BASE: i32 = 21; // 21..=24 -> levels 0..=3
const MENU_HARDWARE: i32 = 30;
const MENU_SEP_BOTTOM: i32 = 31;
const MENU_QUIT: i32 = 40;
const MENU_PROFILES_EMPTY: i32 = 99;
const MENU_PROFILE_BASE: i32 = 100;

const BRIGHT_LABELS: [&str; 4] = ["Off (0)", "Low (1)", "Medium (2)", "High (3)"];

/// Canonical DBusMenu node: `(id, properties, children)`.
pub type MenuItem = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);
type Pixmap = (i32, i32, Vec<u8>);
type ToolTip = (String, Vec<Pixmap>, String, String);

/// Format an effect spec string into a concise human-readable label for the tray tooltip.
fn format_effect_label(spec: &str) -> String {
    let trimmed = spec.trim();
    if trimmed.is_empty() || trimmed == "off" {
        return "Hardware mode".to_string();
    }
    if let Some(rest) = trimmed.strip_prefix("perkey:") {
        let count = rest.split(';').filter(|s| !s.is_empty()).count();
        return format!("Per-Key ({count} keys)");
    }
    if trimmed.contains(',') {
        let count = trimmed.split(',').filter(|s| !s.is_empty()).count();
        return format!("Composite ({count} layers)");
    }
    let head = trimmed.split(':').next().unwrap_or(trimmed).to_ascii_lowercase();
    match head.as_str() {
        "static" | "solid" => "Solid".into(),
        "rainbow" => "Rainbow".into(),
        "breathing" => "Breathing".into(),
        "wave" => "Wave".into(),
        "gradient" => "Gradient".into(),
        "pulse" => "Pulse".into(),
        "comet" => "Comet".into(),
        "visor" => "Visor".into(),
        "raindrops" => "Raindrops".into(),
        "reactive" => "Reactive".into(),
        "ripple" => "Ripple".into(),
        "audio" => "Audio".into(),
        "screen" => "Screen".into(),
        "thermal" => "Thermal".into(),
        "load" => "CPU Load".into(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => "Custom".into(),
            }
        }
    }
}

/// Cached snapshot of the remote daemon state so sync D-Bus properties
/// (`tool_tip`, `get_layout`) never block.
#[derive(Debug, Clone)]
struct RemoteCache {
    device_name: String,
    current_effect: String,
    active_profile: Option<String>,
    brightness_level: u8,
    brightness_pct: u8,
    profile_names: Vec<String>,
    connected: bool,
}

impl Default for RemoteCache {
    fn default() -> Self {
        Self {
            device_name: "ckb-rust".into(),
            current_effect: "off".into(),
            active_profile: None,
            brightness_level: 3,
            brightness_pct: 100,
            profile_names: Vec::new(),
            connected: false,
        }
    }
}

#[derive(Clone)]
enum TrayBackend {
    Local {
        device_name: String,
        engine: Option<EngineHandle>,
        profiles: ProfileStore,
    },
    Remote {
        conn: zbus::Connection,
        cache: Arc<Mutex<RemoteCache>>,
        rt: tokio::runtime::Handle,
    },
}

/// Shared state for the tray item and its DBusMenu.
#[derive(Clone)]
pub struct TrayState {
    backend: TrayBackend,
    shutdown: Arc<Notify>,
    revision: Arc<AtomicU32>,
    profile_names: Arc<Mutex<Vec<String>>>,
    session_conn: Option<zbus::Connection>,
}

impl TrayState {
    pub fn new(
        device_name: String,
        engine: Option<EngineHandle>,
        profiles: ProfileStore,
        shutdown: Arc<Notify>,
    ) -> Self {
        Self {
            backend: TrayBackend::Local {
                device_name,
                engine,
                profiles,
            },
            shutdown,
            revision: Arc::new(AtomicU32::new(1)),
            profile_names: Arc::new(Mutex::new(Vec::new())),
            session_conn: None,
        }
    }

    fn new_remote(
        conn: zbus::Connection,
        cache: Arc<Mutex<RemoteCache>>,
        rt: tokio::runtime::Handle,
        shutdown: Arc<Notify>,
    ) -> Self {
        Self {
            backend: TrayBackend::Remote { conn, cache, rt },
            shutdown,
            revision: Arc::new(AtomicU32::new(1)),
            profile_names: Arc::new(Mutex::new(Vec::new())),
            session_conn: None,
        }
    }

    fn with_session_conn(mut self, conn: zbus::Connection) -> Self {
        self.session_conn = Some(conn);
        self
    }

    fn is_remote(&self) -> bool {
        matches!(self.backend, TrayBackend::Remote { .. })
    }

    fn controls_enabled(&self) -> bool {
        match &self.backend {
            TrayBackend::Local { engine, .. } => engine.is_some(),
            TrayBackend::Remote { cache, .. } => cache.lock().is_ok_and(|c| c.connected),
        }
    }

    fn current_brightness(&self) -> u8 {
        match &self.backend {
            TrayBackend::Local { engine, .. } => engine
                .as_ref()
                .map(EngineHandle::current_brightness)
                .unwrap_or(3),
            TrayBackend::Remote { cache, .. } => {
                cache.lock().map(|c| c.brightness_level).unwrap_or(3)
            }
        }
    }

    fn tooltip_description(&self) -> String {
        match &self.backend {
            TrayBackend::Local {
                device_name,
                engine,
                profiles,
            } => {
                let Some(eng) = engine.as_ref() else {
                    return format!("{device_name} — Engine inactive");
                };
                let eff = eng.current();
                if eff.is_empty() || eff == "off" {
                    return format!("{device_name} — Hardware mode");
                }
                let summary = profiles
                    .load()
                    .ok()
                    .and_then(|list| list.into_iter().find(|p| p.effect == eff).map(|p| p.name))
                    .unwrap_or_else(|| format_effect_label(&eff));
                let pct = eng.current_brightness_percent();
                format!("{device_name} — {summary} · {pct}%")
            }
            TrayBackend::Remote { cache, .. } => {
                let Ok(c) = cache.lock() else {
                    return "ckb-rust".to_string();
                };
                if !c.connected {
                    return "ckb-rust — Daemon offline".to_string();
                }
                if c.current_effect.is_empty() || c.current_effect == "off" {
                    return format!("{} — Hardware mode", c.device_name);
                }
                let summary = c
                    .active_profile
                    .clone()
                    .unwrap_or_else(|| format_effect_label(&c.current_effect));
                format!("{} — {summary} · {}%", c.device_name, c.brightness_pct)
            }
        }
    }

    fn refresh_profiles(&self) -> Vec<String> {
        let names: Vec<String> = match &self.backend {
            TrayBackend::Local { profiles, .. } => profiles
                .load()
                .unwrap_or_default()
                .into_iter()
                .map(|p| p.name)
                .collect(),
            TrayBackend::Remote { cache, .. } => cache
                .lock()
                .map(|c| c.profile_names.clone())
                .unwrap_or_default(),
        };
        if let Ok(mut cached) = self.profile_names.lock() {
            *cached = names.clone();
        }
        names
    }

    async fn sync_remote(&self) {
        let TrayBackend::Remote { conn, cache, .. } = &self.backend else {
            return;
        };
        let Ok(proxy) = daemon_proxy(conn).await else {
            if let Ok(mut c) = cache.lock() {
                c.connected = false;
            }
            return;
        };
        let devices = proxy
            .call::<_, _, Vec<(String, String, String, String)>>("ListDevices", &())
            .await;
        let Ok(devices) = devices else {
            if let Ok(mut c) = cache.lock() {
                c.connected = false;
            }
            return;
        };
        let device_name = devices
            .first()
            .map(|(_, name, _, _)| name.clone())
            .unwrap_or_else(|| "No device".to_string());
        let effect = proxy
            .call::<_, _, String>("CurrentEffect", &())
            .await
            .unwrap_or_else(|_| "off".into());
        let pct = proxy
            .call::<_, _, u8>("CurrentBrightnessPercent", &())
            .await
            .unwrap_or(100);
        let level = crate::engine::percent_to_level(pct);
        let profiles_raw = proxy
            .call::<_, _, Vec<(String, String, u8)>>("ListProfiles", &())
            .await
            .unwrap_or_default();
        let active_profile = profiles_raw
            .iter()
            .find(|(_, eff, _)| eff == &effect)
            .map(|(name, _, _)| name.clone());
        let profiles = profiles_raw
            .into_iter()
            .map(|(name, _, _)| name)
            .collect::<Vec<_>>();

        if let Ok(mut c) = cache.lock() {
            c.device_name = device_name;
            c.current_effect = effect;
            c.active_profile = active_profile;
            c.brightness_level = level;
            c.brightness_pct = pct;
            c.profile_names = profiles.clone();
            c.connected = true;
        }
        if let Ok(mut cached) = self.profile_names.lock() {
            *cached = profiles;
        }
    }

    fn profile_name_at(&self, id: i32) -> Option<String> {
        let idx = usize::try_from(id.checked_sub(MENU_PROFILE_BASE)?).ok()?;
        let cached = self.profile_names.lock().ok()?;
        cached.get(idx).cloned()
    }

    fn item_props(&self, id: i32) -> HashMap<String, OwnedValue> {
        let enabled = self.controls_enabled();
        let mut p = HashMap::new();
        match id {
            MENU_ROOT => {
                insert_str(&mut p, "children-display", "submenu");
            }
            MENU_OPEN => {
                insert_str(&mut p, "label", "Open ckb");
                insert_str(&mut p, "icon-name", "input-keyboard");
                insert_bool(&mut p, "enabled", true);
            }
            MENU_SEP_TOP | MENU_SEP_BOTTOM => {
                insert_str(&mut p, "type", "separator");
            }
            MENU_PROFILES => {
                insert_str(&mut p, "label", "Profiles");
                insert_str(&mut p, "children-display", "submenu");
                insert_bool(&mut p, "enabled", enabled);
            }
            MENU_PROFILES_EMPTY => {
                insert_str(&mut p, "label", "No saved profiles");
                insert_bool(&mut p, "enabled", false);
            }
            MENU_BRIGHTNESS => {
                insert_str(&mut p, "label", "Brightness");
                insert_str(&mut p, "children-display", "submenu");
                insert_bool(&mut p, "enabled", enabled);
            }
            MENU_BRIGHTNESS_BASE..=24 => {
                let level = (id - MENU_BRIGHTNESS_BASE) as u8;
                let active = self.current_brightness() == level;
                insert_str(&mut p, "label", BRIGHT_LABELS[usize::from(level)]);
                insert_str(&mut p, "toggle-type", "radio");
                insert_i32(&mut p, "toggle-state", if active { 1 } else { 0 });
                insert_bool(&mut p, "enabled", enabled);
            }
            MENU_HARDWARE => {
                insert_str(&mut p, "label", "Hardware Mode (Off)");
                insert_bool(&mut p, "enabled", enabled);
            }
            MENU_QUIT => {
                let label = if self.is_remote() {
                    "Quit Tray"
                } else {
                    "Quit Daemon"
                };
                insert_str(&mut p, "label", label);
                insert_str(&mut p, "icon-name", "application-exit");
                insert_bool(&mut p, "enabled", true);
            }
            other if other >= MENU_PROFILE_BASE => {
                if let Some(name) = self.profile_name_at(other) {
                    insert_str(&mut p, "label", &name);
                    insert_bool(&mut p, "enabled", enabled);
                }
            }
            _ => {}
        }
        p
    }

    fn build_layout(&self, parent_id: i32) -> MenuItem {
        match parent_id {
            MENU_PROFILES => {
                let names = self.refresh_profiles();
                let children = if names.is_empty() {
                    vec![menu_item_value((
                        MENU_PROFILES_EMPTY,
                        self.item_props(MENU_PROFILES_EMPTY),
                        Vec::new(),
                    ))]
                } else {
                    names
                        .iter()
                        .enumerate()
                        .map(|(i, _)| {
                            let id = MENU_PROFILE_BASE + i as i32;
                            menu_item_value((id, self.item_props(id), Vec::new()))
                        })
                        .collect()
                };
                (MENU_PROFILES, self.item_props(MENU_PROFILES), children)
            }
            MENU_BRIGHTNESS => {
                let children = (0..4)
                    .map(|lvl| {
                        let id = MENU_BRIGHTNESS_BASE + lvl;
                        menu_item_value((id, self.item_props(id), Vec::new()))
                    })
                    .collect();
                (MENU_BRIGHTNESS, self.item_props(MENU_BRIGHTNESS), children)
            }
            _ => {
                let profiles_node = self.build_layout(MENU_PROFILES);
                let brightness_node = self.build_layout(MENU_BRIGHTNESS);
                let children = vec![
                    menu_item_value((MENU_OPEN, self.item_props(MENU_OPEN), Vec::new())),
                    menu_item_value((MENU_SEP_TOP, self.item_props(MENU_SEP_TOP), Vec::new())),
                    menu_item_value(profiles_node),
                    menu_item_value(brightness_node),
                    menu_item_value((MENU_HARDWARE, self.item_props(MENU_HARDWARE), Vec::new())),
                    menu_item_value((
                        MENU_SEP_BOTTOM,
                        self.item_props(MENU_SEP_BOTTOM),
                        Vec::new(),
                    )),
                    menu_item_value((MENU_QUIT, self.item_props(MENU_QUIT), Vec::new())),
                ];
                (MENU_ROOT, self.item_props(MENU_ROOT), children)
            }
        }
    }

    fn handle_click(&self, id: i32) {
        match id {
            MENU_OPEN => toggle_or_launch_gui(self.session_conn.clone(), "Show"),
            MENU_QUIT => self.shutdown.notify_one(),
            MENU_BRIGHTNESS_BASE..=24 => {
                let level = (id - MENU_BRIGHTNESS_BASE) as u8;
                match &self.backend {
                    TrayBackend::Local { engine, .. } => {
                        if let Some(engine) = engine {
                            if let Err(e) = engine.brightness(level) {
                                eprintln!("tray: set brightness {level} failed: {e}");
                            }
                        }
                    }
                    TrayBackend::Remote { conn, rt, .. } => {
                        let conn = conn.clone();
                        let state = self.clone();
                        rt.spawn(async move {
                            if let Ok(p) = daemon_proxy(&conn).await {
                                let _ = p.call::<_, _, ()>("SetBrightness", &(level,)).await;
                            }
                            state.sync_remote().await;
                        });
                    }
                }
            }
            MENU_HARDWARE => match &self.backend {
                TrayBackend::Local { engine, .. } => {
                    if let Some(engine) = engine {
                        if let Err(e) = engine.set(EffectSpec::Off) {
                            eprintln!("tray: switch to hardware mode failed: {e}");
                        }
                    }
                }
                TrayBackend::Remote { conn, rt, .. } => {
                    let conn = conn.clone();
                    let state = self.clone();
                    rt.spawn(async move {
                        if let Ok(p) = daemon_proxy(&conn).await {
                            let _ = p.call::<_, _, String>("SetEffect", &("off",)).await;
                        }
                        state.sync_remote().await;
                    });
                }
            },
            other if other >= MENU_PROFILE_BASE => {
                let Some(name) = self.profile_name_at(other) else {
                    return;
                };
                match &self.backend {
                    TrayBackend::Local {
                        engine, profiles, ..
                    } => {
                        let Some(engine) = engine else {
                            return;
                        };
                        match profiles.get(&name) {
                            Ok(profile) => {
                                if let Some(spec) = EffectSpec::parse(&profile.effect) {
                                    if let Err(e) = engine.brightness(profile.brightness) {
                                        eprintln!("tray: profile '{name}' brightness failed: {e}");
                                    }
                                    if let Err(e) = engine.set(spec) {
                                        eprintln!("tray: profile '{name}' effect failed: {e}");
                                    }
                                } else {
                                    eprintln!(
                                        "tray: profile '{name}' has unsupported effect '{}'",
                                        profile.effect
                                    );
                                }
                            }
                            Err(e) => eprintln!("tray: cannot load profile '{name}': {e}"),
                        }
                    }
                    TrayBackend::Remote { conn, rt, .. } => {
                        let conn = conn.clone();
                        let state = self.clone();
                        rt.spawn(async move {
                            if let Ok(p) = daemon_proxy(&conn).await {
                                let _ = p.call::<_, _, String>("ApplyProfile", &(&name,)).await;
                            }
                            state.sync_remote().await;
                        });
                    }
                }
            }
            _ => {}
        }
    }
}

fn insert_str(map: &mut HashMap<String, OwnedValue>, key: &str, value: &str) {
    if let Ok(v) = OwnedValue::try_from(Value::from(value)) {
        map.insert(key.to_string(), v);
    }
}

fn insert_bool(map: &mut HashMap<String, OwnedValue>, key: &str, value: bool) {
    map.insert(key.to_string(), OwnedValue::from(value));
}

fn insert_i32(map: &mut HashMap<String, OwnedValue>, key: &str, value: i32) {
    map.insert(key.to_string(), OwnedValue::from(value));
}

fn menu_item_value(item: MenuItem) -> OwnedValue {
    OwnedValue::try_from(Value::from(item)).expect("MenuItem converts to OwnedValue")
}

const SESSION_ENV_KEYS: [&str; 8] = [
    "WAYLAND_DISPLAY",
    "DISPLAY",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_TYPE",
    "XDG_RUNTIME_DIR",
    "XAUTHORITY",
    "DBUS_SESSION_BUS_ADDRESS",
    "QT_QPA_PLATFORM",
];

fn parse_systemd_env(output: &str) -> Vec<(String, String)> {
    output
        .lines()
        .filter_map(|line| {
            let (key, val) = line.split_once('=')?;
            if SESSION_ENV_KEYS.contains(&key) && !val.is_empty() {
                Some((key.to_string(), val.to_string()))
            } else {
                None
            }
        })
        .collect()
}

fn session_display_env() -> Vec<(String, String)> {
    let mut env = Command::new("systemctl")
        .args(["--user", "show-environment"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| parse_systemd_env(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default();

    let has_display = env
        .iter()
        .any(|(k, _)| k == "WAYLAND_DISPLAY" || k == "DISPLAY")
        || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
        || std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());

    if !has_display {
        let runtime_dir = env
            .iter()
            .find(|(k, _)| k == "XDG_RUNTIME_DIR")
            .map(|(_, v)| PathBuf::from(v))
            .or_else(|| std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from));
        if let Some(dir) = runtime_dir {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let s = name.to_string_lossy();
                    if s.starts_with("wayland-") && !s.ends_with(".lock") {
                        env.push(("WAYLAND_DISPLAY".into(), s.into_owned()));
                        break;
                    }
                }
            }
        }
    }

    env
}

async fn call_gui_method(session: &zbus::Connection, method: &str) -> bool {
    session
        .call_method(Some(GUI_BUS_NAME), GUI_BUS_PATH, Some(GUI_BUS_IFACE), method, &())
        .await
        .is_ok()
}

fn toggle_or_launch_gui(session: Option<zbus::Connection>, method: &'static str) {
    if let Some(conn) = session {
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                if !call_gui_method(&conn, method).await {
                    launch_gui();
                }
            });
            return;
        }
    }
    launch_gui();
}

/// Resolve and spawn `ckb-rust-gui` detached from the daemon.
pub fn launch_gui() {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("ckb-rust-gui"));
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(PathBuf::from(home).join(".local/bin/ckb-rust-gui"));
    }
    let bin = candidates
        .into_iter()
        .find(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("ckb-rust-gui"));

    match Command::new(&bin)
        .envs(session_display_env())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
    {
        Ok(_) => {}
        Err(e) => eprintln!("tray: failed to launch {}: {e}", bin.display()),
    }
}

/// `org.kde.StatusNotifierItem` implementation.
pub struct StatusNotifierItem {
    state: TrayState,
}

#[interface(name = "org.kde.StatusNotifierItem")]
impl StatusNotifierItem {
    #[zbus(property)]
    fn category(&self) -> &'static str {
        "Hardware"
    }

    #[zbus(property)]
    fn id(&self) -> &'static str {
        "ckb-rust"
    }

    #[zbus(property)]
    fn title(&self) -> &'static str {
        "ckb-rust"
    }

    #[zbus(property)]
    fn status(&self) -> &'static str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> u32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> &'static str {
        "input-keyboard"
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Pixmap> {
        Vec::new()
    }

    #[zbus(property)]
    fn overlay_icon_name(&self) -> &'static str {
        ""
    }

    #[zbus(property)]
    fn overlay_icon_pixmap(&self) -> Vec<Pixmap> {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_icon_name(&self) -> &'static str {
        ""
    }

    #[zbus(property)]
    fn attention_icon_pixmap(&self) -> Vec<Pixmap> {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_movie_name(&self) -> &'static str {
        ""
    }

    #[zbus(property)]
    fn tool_tip(&self) -> ToolTip {
        (
            "input-keyboard".into(),
            Vec::new(),
            "ckb".into(),
            self.state.tooltip_description(),
        )
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from(MENU_PATH).expect("static menu path is valid")
    }

    async fn activate(&self, _x: i32, _y: i32) {
        if let Some(ref conn) = self.state.session_conn {
            if call_gui_method(conn, "Toggle").await {
                return;
            }
        }
        launch_gui();
    }

    async fn secondary_activate(&self, _x: i32, _y: i32) {
        match &self.state.backend {
            TrayBackend::Local { engine, .. } => {
                if let Some(engine) = engine {
                    let current = engine.current();
                    if !current.is_empty() && current != "off" {
                        let _ = engine.set(EffectSpec::Off);
                        return;
                    }
                }
                launch_gui();
            }
            TrayBackend::Remote { conn, cache, .. } => {
                let is_on = cache
                    .lock()
                    .is_ok_and(|c| !c.current_effect.is_empty() && c.current_effect != "off");
                if is_on {
                    if let Ok(p) = daemon_proxy(conn).await {
                        let _ = p.call::<_, _, String>("SetEffect", &("off",)).await;
                    }
                    self.state.sync_remote().await;
                    return;
                }
                launch_gui();
            }
        }
    }

    async fn context_menu(&self, _x: i32, _y: i32) {
        // Desktop hosts read the DBusMenu exported at `/MenuBar`.
    }

    async fn scroll(&self, delta: i32, _orientation: String) {
        let current = self.state.current_brightness();
        let next = if delta > 0 {
            current.saturating_add(1).min(3)
        } else if delta < 0 {
            current.saturating_sub(1)
        } else {
            current
        };
        if next == current {
            return;
        }
        match &self.state.backend {
            TrayBackend::Local { engine, .. } => {
                if let Some(engine) = engine {
                    let _ = engine.brightness(next);
                }
            }
            TrayBackend::Remote { conn, .. } => {
                if let Ok(p) = daemon_proxy(conn).await {
                    let _ = p.call::<_, _, ()>("SetBrightness", &(next,)).await;
                }
                self.state.sync_remote().await;
            }
        }
    }

    #[zbus(signal)]
    async fn new_title(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_status(emitter: &SignalEmitter<'_>, status: &str) -> zbus::Result<()>;
}

/// `com.canonical.dbusmenu` implementation.
pub struct DbusMenu {
    state: TrayState,
}

#[interface(name = "com.canonical.dbusmenu")]
impl DbusMenu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &'static str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &'static str {
        "normal"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    async fn get_layout(
        &self,
        parent_id: i32,
        _recursion_depth: i32,
        _property_names: Vec<String>,
    ) -> (u32, MenuItem) {
        let rev = self.state.revision.load(Ordering::Relaxed);
        (rev, self.state.build_layout(parent_id))
    }

    async fn get_group_properties(
        &self,
        ids: Vec<i32>,
        _property_names: Vec<String>,
    ) -> Vec<(i32, HashMap<String, OwnedValue>)> {
        self.state.refresh_profiles();
        ids.into_iter()
            .map(|id| (id, self.state.item_props(id)))
            .collect()
    }

    async fn get_property(&self, id: i32, name: String) -> zbus::fdo::Result<OwnedValue> {
        if id >= MENU_PROFILE_BASE {
            self.state.refresh_profiles();
        }
        self.state
            .item_props(id)
            .remove(&name)
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs(format!("no property '{name}' on {id}")))
    }

    async fn event(&self, id: i32, event_id: String, _data: OwnedValue, _timestamp: u32) {
        if event_id == "clicked" {
            self.state.handle_click(id);
        }
    }

    async fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
        for (id, event_id, _, _) in events {
            if event_id == "clicked" {
                self.state.handle_click(id);
            }
        }
        Vec::new()
    }

    async fn about_to_show(&self, _id: i32) -> bool {
        if self.state.is_remote() {
            self.state.sync_remote().await;
        } else {
            self.state.refresh_profiles();
        }
        self.state.revision.fetch_add(1, Ordering::Relaxed);
        true
    }

    async fn about_to_show_group(&self, ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        if self.state.is_remote() {
            self.state.sync_remote().await;
        } else {
            self.state.refresh_profiles();
        }
        self.state.revision.fetch_add(1, Ordering::Relaxed);
        (ids, Vec::new())
    }

    #[zbus(signal)]
    async fn layout_updated(
        emitter: &SignalEmitter<'_>,
        revision: u32,
        parent: i32,
    ) -> zbus::Result<()>;
}

async fn daemon_proxy(conn: &zbus::Connection) -> zbus::Result<zbus::Proxy<'static>> {
    zbus::Proxy::new(
        conn,
        BUS_NAME,
        "/org/ckb/Rust/Daemon",
        "org.ckb.Rust.Daemon1",
    )
    .await
}

async fn connect_daemon_bus() -> zbus::Result<zbus::Connection> {
    if let Ok(sys) = zbus::Connection::system().await {
        if let Ok(dbus) = DBusProxy::new(&sys).await {
            if let Ok(bus_name) = zbus::names::BusName::try_from(BUS_NAME) {
                if dbus.name_has_owner(bus_name).await.unwrap_or(false) {
                    return Ok(sys);
                }
            }
        }
    }
    zbus::Connection::session().await
}

fn push_volume_if_available(conn: &zbus::Connection, rt: &tokio::runtime::Handle) {
    let conn = conn.clone();
    let rt = rt.clone();
    std::thread::spawn(move || {
        let out = Command::new("wpctl")
            .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok();
        let Some(out) = out.filter(|o| o.status.success()) else {
            return;
        };
        let text = String::from_utf8_lossy(&out.stdout);
        let Some((pct, muted)) = crate::input::parse_wpctl_volume(&text) else {
            return;
        };
        rt.spawn(async move {
            if let Ok(p) = daemon_proxy(&conn).await {
                let _ = p.call::<_, _, ()>("ReportVolume", &(pct, muted)).await;
            }
        });
    });
}

async fn watch_watcher(conn: zbus::Connection, service_name: String) {
    let Ok(dbus) = DBusProxy::new(&conn).await else {
        return;
    };
    let Ok(mut stream) = dbus.receive_name_owner_changed().await else {
        return;
    };
    while let Some(signal) = crate::config::next_stream_item(&mut stream).await {
        let Ok(args) = signal.args() else {
            continue;
        };
        if args.name.as_str() == WATCHER_NAME && args.new_owner.is_some() {
            if let Err(e) = notify_watcher_for(&conn, &service_name).await {
                eprintln!("tray: re-register failed: {e}");
            } else {
                println!("tray: re-registered with {WATCHER_NAME}");
            }
        }
    }
}

async fn notify_watcher_for(conn: &zbus::Connection, service_name: &str) -> zbus::Result<()> {
    conn.call_method(
        Some(WATCHER_NAME),
        WATCHER_PATH,
        Some(WATCHER_NAME),
        "RegisterStatusNotifierItem",
        &(service_name,),
    )
    .await?;
    Ok(())
}

/// Export the StatusNotifierItem and DBusMenu interfaces and register with the
/// desktop's `StatusNotifierWatcher`. Automatically re-registers if the watcher
/// restarts (e.g. `plasmashell` reload).
pub async fn register(
    conn: &zbus::Connection,
    device_name: String,
    engine: Option<EngineHandle>,
    profiles: ProfileStore,
    shutdown: Arc<Notify>,
) -> zbus::Result<()> {
    let state = TrayState::new(device_name, engine, profiles, shutdown)
        .with_session_conn(conn.clone());
    conn.object_server()
        .at(SNI_PATH, StatusNotifierItem { state: state.clone() })
        .await?;
    conn.object_server()
        .at(MENU_PATH, DbusMenu { state })
        .await?;

    match notify_watcher_for(conn, BUS_NAME).await {
        Ok(()) => println!("tray: registered {BUS_NAME} with {WATCHER_NAME}"),
        Err(e) => eprintln!("tray: {WATCHER_NAME} unavailable ({e}); will register when it appears"),
    }

    tokio::spawn(watch_watcher(conn.clone(), BUS_NAME.to_string()));
    Ok(())
}

/// Run the lightweight user-session tray companion connected to the system
/// (or fallback session) `org.ckb.Rust.Daemon` service.
pub async fn run_tray_only() -> Result<(), Box<dyn std::error::Error>> {
    const TRAY_BUS_NAME: &str = "org.ckb.Rust.Tray";
    let session = zbus::Connection::session().await?;
    let reply = session
        .request_name_with_flags(
            TRAY_BUS_NAME,
            zbus::fdo::RequestNameFlags::DoNotQueue.into(),
        )
        .await?;
    if reply != zbus::fdo::RequestNameReply::PrimaryOwner {
        return Err(format!("another ckb-rust tray is already running ({reply:?})").into());
    }

    let daemon_conn = connect_daemon_bus().await?;
    let cache = Arc::new(Mutex::new(RemoteCache::default()));
    let rt = tokio::runtime::Handle::current();
    let shutdown = Arc::new(Notify::new());
    let state = TrayState::new_remote(daemon_conn.clone(), cache, rt.clone(), shutdown.clone())
        .with_session_conn(session.clone());
    state.sync_remote().await;
    push_volume_if_available(&daemon_conn, &rt);

    session
        .object_server()
        .at(SNI_PATH, StatusNotifierItem { state: state.clone() })
        .await?;
    session
        .object_server()
        .at(MENU_PATH, DbusMenu { state: state.clone() })
        .await?;

    match notify_watcher_for(&session, TRAY_BUS_NAME).await {
        Ok(()) => println!("tray: registered {TRAY_BUS_NAME} with {WATCHER_NAME}"),
        Err(e) => eprintln!("tray: {WATCHER_NAME} unavailable ({e}); will register when it appears"),
    }
    tokio::spawn(watch_watcher(session.clone(), TRAY_BUS_NAME.to_string()));

    // Watch `StateChanged` to refresh cache, tooltip, and PipeWire volume/mute state.
    let state_ev = state.clone();
    let rt_ev = rt.clone();
    let session_ev = session.clone();
    tokio::spawn(async move {
        loop {
            if let Ok(conn_ev) = connect_daemon_bus().await {
                if let Ok(proxy) = daemon_proxy(&conn_ev).await {
                    if let Ok(mut stream) = proxy.receive_signal("StateChanged").await {
                        state_ev.sync_remote().await;
                        if let Ok(iface) = session_ev
                            .object_server()
                            .interface::<_, StatusNotifierItem>(SNI_PATH)
                            .await
                        {
                            let _ = StatusNotifierItem::new_tool_tip(iface.signal_emitter()).await;
                        }
                        push_volume_if_available(&conn_ev, &rt_ev);
                        while crate::config::next_stream_item(&mut stream).await.is_some() {
                            state_ev.sync_remote().await;
                            if let Ok(iface) = session_ev
                                .object_server()
                                .interface::<_, StatusNotifierItem>(SNI_PATH)
                                .await
                            {
                                let _ =
                                    StatusNotifierItem::new_tool_tip(iface.signal_emitter()).await;
                            }
                            push_volume_if_available(&conn_ev, &rt_ev);
                        }
                    }
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
    });

    // Watch `RunUserCommand` so `Action::Command` bindings run as the user, never root.
    tokio::spawn(async move {
        loop {
            if let Ok(conn_cmd) = connect_daemon_bus().await {
                if let Ok(proxy) = daemon_proxy(&conn_cmd).await {
                    if let Ok(mut stream) = proxy.receive_signal("RunUserCommand").await {
                        while let Some(msg) = crate::config::next_stream_item(&mut stream).await {
                            if let Ok(cmd) = msg.body().deserialize::<String>() {
                                let _ = Command::new("sh")
                                    .args(["-c", &cmd])
                                    .stdin(Stdio::null())
                                    .stdout(Stdio::null())
                                    .stderr(Stdio::null())
                                    .spawn();
                            }
                        }
                    }
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
    });

    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {},
        _ = sigterm.recv() => {},
        _ = shutdown.notified() => {},
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str) -> ProfileStore {
        let dir = std::env::temp_dir().join(format!(
            "ckb-tray-test-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        ProfileStore::new(dir.join("profiles.json"))
    }

    #[test]
    fn root_layout_contains_expected_items_and_profiles() {
        let store = temp_store("layout");
        store.upsert("Gaming", "static:#ff0000", 3).unwrap();
        store.upsert("Work", "rainbow", 2).unwrap();

        let state = TrayState::new(
            "K100 RGB".into(),
            None,
            store.clone(),
            Arc::new(Notify::new()),
        );
        let (id, _, children) = state.build_layout(MENU_ROOT);
        assert_eq!(id, MENU_ROOT);
        assert_eq!(children.len(), 7);

        let profiles = state.build_layout(MENU_PROFILES);
        assert_eq!(profiles.0, MENU_PROFILES);
        assert_eq!(profiles.2.len(), 2);
        assert_eq!(state.profile_name_at(MENU_PROFILE_BASE), Some("Gaming".into()));
        assert_eq!(
            state.profile_name_at(MENU_PROFILE_BASE + 1),
            Some("Work".into())
        );

        let _ = std::fs::remove_dir_all(store.path().parent().unwrap());
    }

    #[test]
    fn empty_profiles_shows_disabled_placeholder() {
        let store = temp_store("empty");
        let state = TrayState::new("K100 RGB".into(), None, store, Arc::new(Notify::new()));
        let (_, _, children) = state.build_layout(MENU_PROFILES);
        assert_eq!(children.len(), 1);
        let props = state.item_props(MENU_PROFILES_EMPTY);
        assert_eq!(
            props.get("enabled").and_then(|v| bool::try_from(v).ok()),
            Some(false)
        );
    }

    #[test]
    fn brightness_radio_state_matches_default() {
        let store = temp_store("bright");
        let state = TrayState::new("K100 RGB".into(), None, store, Arc::new(Notify::new()));
        let high = state.item_props(MENU_BRIGHTNESS_BASE + 3);
        let low = state.item_props(MENU_BRIGHTNESS_BASE + 1);
        assert_eq!(
            high.get("toggle-state").and_then(|v| i32::try_from(v).ok()),
            Some(1)
        );
        assert_eq!(
            low.get("toggle-state").and_then(|v| i32::try_from(v).ok()),
            Some(0)
        );
    }

    #[test]
    fn parse_systemd_env_filters_display_and_session_vars() {
        let raw = "\
HOME=/home/user
PATH=/usr/bin
WAYLAND_DISPLAY=wayland-0
DISPLAY=:0
XDG_CURRENT_DESKTOP=KDE
XDG_SESSION_TYPE=wayland
XDG_RUNTIME_DIR=/run/user/1000
XAUTHORITY=/run/user/1000/xauth
DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus
QT_QPA_PLATFORM=
UNRELATED=ignored=value
";
        let parsed = parse_systemd_env(raw);
        assert_eq!(
            parsed,
            vec![
                ("WAYLAND_DISPLAY".into(), "wayland-0".into()),
                ("DISPLAY".into(), ":0".into()),
                ("XDG_CURRENT_DESKTOP".into(), "KDE".into()),
                ("XDG_SESSION_TYPE".into(), "wayland".into()),
                ("XDG_RUNTIME_DIR".into(), "/run/user/1000".into()),
                ("XAUTHORITY".into(), "/run/user/1000/xauth".into()),
                (
                    "DBUS_SESSION_BUS_ADDRESS".into(),
                    "unix:path=/run/user/1000/bus".into()
                ),
            ]
        );
    }

    #[test]
    fn format_effect_label_summarizes_perkey_and_effects() {
        assert_eq!(format_effect_label("off"), "Hardware mode");
        assert_eq!(format_effect_label(""), "Hardware mode");
        assert_eq!(
            format_effect_label("perkey:0=#ffffff;1=#ff0000;w=#00ff00"),
            "Per-Key (3 keys)"
        );
        assert_eq!(
            format_effect_label("rainbow@100,static:#ff0000@100~add|@wasd"),
            "Composite (2 layers)"
        );
        assert_eq!(format_effect_label("rainbow:0.2"), "Rainbow");
        assert_eq!(format_effect_label("static:#ff0000"), "Solid");
        assert_eq!(format_effect_label("ripple:#000000-#ffffff:1.5"), "Ripple");
        assert_eq!(format_effect_label("load"), "CPU Load");
    }
}
