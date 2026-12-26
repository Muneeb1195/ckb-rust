//! Auxiliary Bragi input router, binding store, and evdev grabber.
//!
//! Decodes Corsair key-state bitfields (`G1-G6`, `profswitch`, `light`,
//! `lock`, `ctrlwheelb`, ...) and Control Wheel dial events forwarded from the
//! USB drainer thread (`EP 0x83`), then dispatches remapped keys, combos,
//! macros, profile switches, brightness steps, and wheel actions.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use ckb_devices::keymap::Keymap;
use ckb_devices::protocol::bragi::{self, InputReport};
use serde::{Deserialize, Serialize};

use crate::config;
use crate::engine::{EffectSpec, EngineHandle, Indicators};
use crate::profiles::ProfileStore;
use crate::reactive::find_corsair_keyboard_event;
use crate::uinput::{
    system_action_key_code, UinputEmitter, EVIOCGRAB, EV_KEY, KEY_EQUAL, KEY_LEFTALT, KEY_LEFTCTRL,
    KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_MINUS, KEY_RIGHTMETA, KEY_TAB,
};

const MAX_MACRO_STEPS: usize = 256;
const MAX_MACRO_DELAY_MS: u32 = 5_000;

/// Legacy enum kept for backward-compatible deserialization of old `bindings.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WheelMode {
    #[default]
    Volume,
    Brightness,
    Scroll,
    Track,
    Zoom,
    AppSwitch,
}

impl WheelMode {
    pub fn as_str(self) -> &'static str {
        match self {
            WheelMode::Volume => "volume",
            WheelMode::Brightness => "brightness",
            WheelMode::Scroll => "scroll",
            WheelMode::Track => "track",
            WheelMode::Zoom => "zoom",
            WheelMode::AppSwitch => "app_switch",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "volume" | "vol" => Some(WheelMode::Volume),
            "brightness" | "bright" => Some(WheelMode::Brightness),
            "scroll" => Some(WheelMode::Scroll),
            "track" | "media" => Some(WheelMode::Track),
            "zoom" => Some(WheelMode::Zoom),
            "app_switch" | "apps" | "switcher" => Some(WheelMode::AppSwitch),
            _ => None,
        }
    }
}

/// One step in a macro sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MacroStep {
    KeyDown { code: u16 },
    KeyUp { code: u16 },
    Delay { ms: u32 },
}

/// System, media, power, desktop, and driver actions (ckb-next parity).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemAction {
    VolumeUp,
    VolumeDown,
    Mute,
    MicMute,
    PlayPause,
    Stop,
    NextTrack,
    PrevTrack,
    ScreenBrightnessUp,
    ScreenBrightnessDown,
    Sleep,
    LockScreen,
    Screenshot,
    Calculator,
    BrowserHome,
    BrowserBack,
    BrowserForward,
    BrowserRefresh,
    FileManager,
    Mail,
    Search,
    ToggleWinLock,
    CycleWheelMode,
    ToggleLighting,
}

/// Action bound to a key or Control Wheel direction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Default,
    Disabled,
    Key { code: u16 },
    Combo { codes: Vec<u16> },
    Macro { steps: Vec<MacroStep> },
    Text { text: String },
    Command { command: String },
    MouseButton { button: u16 },
    MouseScroll { delta: i32 },
    System { action: SystemAction },
    SwitchProfile { name: String },
    CycleProfile,
    BrightnessStep { delta: i8 },
}

/// A customizable Control Wheel profile (name, ring color, enabled, CW/CCW actions).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WheelProfile {
    pub id: String,
    pub name: String,
    pub color: [u8; 3],
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub cw: Action,
    pub ccw: Action,
}

fn default_true() -> bool {
    true
}

fn default_active_wheel() -> String {
    "volume".to_string()
}

pub fn default_wheel_profiles() -> Vec<WheelProfile> {
    vec![
        WheelProfile {
            id: "volume".into(),
            name: "Volume".into(),
            color: [0, 210, 255],
            enabled: true,
            cw: Action::System {
                action: SystemAction::VolumeUp,
            },
            ccw: Action::System {
                action: SystemAction::VolumeDown,
            },
        },
        WheelProfile {
            id: "brightness".into(),
            name: "Brightness".into(),
            color: [255, 235, 180],
            enabled: true,
            cw: Action::BrightnessStep { delta: 10 },
            ccw: Action::BrightnessStep { delta: -10 },
        },
        WheelProfile {
            id: "scroll".into(),
            name: "Scroll".into(),
            color: [50, 230, 130],
            enabled: true,
            cw: Action::MouseScroll { delta: 1 },
            ccw: Action::MouseScroll { delta: -1 },
        },
        WheelProfile {
            id: "track".into(),
            name: "Track".into(),
            color: [170, 90, 255],
            enabled: true,
            cw: Action::System {
                action: SystemAction::NextTrack,
            },
            ccw: Action::System {
                action: SystemAction::PrevTrack,
            },
        },
        WheelProfile {
            id: "zoom".into(),
            name: "Zoom".into(),
            color: [255, 140, 40],
            enabled: true,
            cw: Action::Combo {
                codes: vec![KEY_LEFTCTRL, KEY_EQUAL],
            },
            ccw: Action::Combo {
                codes: vec![KEY_LEFTCTRL, KEY_MINUS],
            },
        },
        WheelProfile {
            id: "app_switch".into(),
            name: "App Switch".into(),
            color: [255, 77, 141],
            enabled: true,
            cw: Action::Combo {
                codes: vec![KEY_LEFTALT, KEY_TAB],
            },
            ccw: Action::Combo {
                codes: vec![KEY_LEFTALT, KEY_LEFTSHIFT, KEY_TAB],
            },
        },
    ]
}

/// Persisted binding configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindingsConfig {
    #[serde(default)]
    pub bindings: BTreeMap<String, Action>,
    #[serde(default)]
    pub wheel_mode: WheelMode,
    #[serde(default = "default_wheel_profiles")]
    pub wheel_profiles: Vec<WheelProfile>,
    #[serde(default = "default_active_wheel")]
    pub active_wheel: String,
}

impl Default for BindingsConfig {
    fn default() -> Self {
        Self {
            bindings: BTreeMap::new(),
            wheel_mode: WheelMode::default(),
            wheel_profiles: default_wheel_profiles(),
            active_wheel: default_active_wheel(),
        }
    }
}

impl BindingsConfig {
    pub fn current_wheel_profile(&self) -> WheelProfile {
        if let Some(p) = self.wheel_profiles.iter().find(|p| p.id == self.active_wheel) {
            return p.clone();
        }
        if let Some(p) = self.wheel_profiles.iter().find(|p| p.enabled) {
            return p.clone();
        }
        self.wheel_profiles
            .first()
            .cloned()
            .unwrap_or_else(|| default_wheel_profiles().remove(0))
    }

    pub fn cycle_wheel(&mut self) -> WheelProfile {
        let enabled: Vec<usize> = self
            .wheel_profiles
            .iter()
            .enumerate()
            .filter(|(_, p)| p.enabled)
            .map(|(i, _)| i)
            .collect();
        if enabled.is_empty() {
            return self.current_wheel_profile();
        }
        let cur_pos = enabled
            .iter()
            .position(|&i| self.wheel_profiles[i].id == self.active_wheel);
        let next_pos = match cur_pos {
            Some(pos) => (pos + 1) % enabled.len(),
            None => 0,
        };
        let next = self.wheel_profiles[enabled[next_pos]].clone();
        self.active_wheel = next.id.clone();
        if let Some(wm) = WheelMode::parse(&next.id) {
            self.wheel_mode = wm;
        }
        next
    }
}

/// JSON-backed binding store at `$XDG_CONFIG_HOME/ckb-rust/bindings.json`.
#[derive(Debug, Clone)]
pub struct BindingStore {
    path: PathBuf,
}

impl BindingStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn user_default() -> Self {
        Self::new(config::config_dir().join("bindings.json"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Result<BindingsConfig, String> {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(BindingsConfig::default());
            }
            Err(e) => return Err(format!("cannot read bindings: {e}")),
        };
        serde_json::from_str(&text).map_err(|e| format!("invalid bindings file: {e}"))
    }

    pub fn save(&self, cfg: &BindingsConfig) -> Result<(), String> {
        config::write_json_atomic(&self.path, cfg)
    }

    pub fn set_binding(&self, key_id: &str, action: Action) -> Result<BindingsConfig, String> {
        let key_id = key_id.trim().to_ascii_lowercase();
        if key_id.is_empty() {
            return Err("key id cannot be empty".into());
        }
        let mut cfg = self.load()?;
        if action == Action::Default {
            cfg.bindings.remove(&key_id);
        } else {
            cfg.bindings.insert(key_id, action);
        }
        self.save(&cfg)?;
        Ok(cfg)
    }

    pub fn clear_binding(&self, key_id: &str) -> Result<BindingsConfig, String> {
        let key_id = key_id.trim().to_ascii_lowercase();
        let mut cfg = self.load()?;
        cfg.bindings.remove(&key_id);
        self.save(&cfg)?;
        Ok(cfg)
    }

    pub fn set_wheel_mode(&self, mode: WheelMode) -> Result<BindingsConfig, String> {
        let mut cfg = self.load()?;
        cfg.wheel_mode = mode;
        cfg.active_wheel = mode.as_str().to_string();
        self.save(&cfg)?;
        Ok(cfg)
    }

    pub fn set_active_wheel(&self, id: &str) -> Result<BindingsConfig, String> {
        let mut cfg = self.load()?;
        if !cfg.wheel_profiles.iter().any(|p| p.id == id) {
            return Err(format!("unknown wheel profile '{id}'"));
        }
        cfg.active_wheel = id.to_string();
        if let Some(wm) = WheelMode::parse(id) {
            cfg.wheel_mode = wm;
        }
        self.save(&cfg)?;
        Ok(cfg)
    }

    pub fn save_wheel_profiles(
        &self,
        profiles: Vec<WheelProfile>,
        active_id: &str,
    ) -> Result<BindingsConfig, String> {
        if profiles.is_empty() {
            return Err("at least one wheel profile is required".into());
        }
        let mut cfg = self.load()?;
        let next_active = if profiles.iter().any(|p| p.id == active_id) {
            active_id.to_string()
        } else {
            profiles
                .iter()
                .find(|p| p.enabled)
                .unwrap_or(&profiles[0])
                .id
                .clone()
        };
        cfg.wheel_profiles = profiles;
        cfg.active_wheel = next_active.clone();
        if let Some(wm) = WheelMode::parse(&next_active) {
            cfg.wheel_mode = wm;
        }
        self.save(&cfg)?;
        Ok(cfg)
    }
}

/// Maps a Bragi key-bitfield index to a canonical key ID.
fn key_id_for_bit(bit: usize, keymap: Option<&Keymap>) -> Option<String> {
    if let Some(km) = keymap {
        if let Some(key) = km.keys.iter().find(|k| usize::from(k.led) == bit) {
            return Some(key.id.clone());
        }
    }
    match bit {
        102 => Some("mute".into()),
        103 => Some("volup".into()),
        104 => Some("voldn".into()),
        113 => Some("light".into()),
        114 => Some("lock".into()),
        123 => Some("stop".into()),
        124 => Some("play".into()),
        125 => Some("next".into()),
        126 => Some("prev".into()),
        128 => Some("profswitch".into()),
        131 => Some("g1".into()),
        132 => Some("g2".into()),
        133 => Some("g3".into()),
        134 => Some("g4".into()),
        135 => Some("g5".into()),
        136 => Some("g6".into()),
        137 => Some("ctrlwheelb".into()),
        _ => None,
    }
}

/// Guard holding an active `EVIOCGRAB` interceptor thread; always ungrabs on drop.
pub struct GrabGuard {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Drop for GrabGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Callback invoked whenever a hardware button changes daemon state.
pub type StateNotify = Arc<dyn Fn() + Send + Sync>;

/// What live hardware/OS level the active Control Wheel profile should display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WheelLevelSource {
    None,
    KeyboardBrightness,
    SystemVolume,
    ScreenBrightness,
}

fn action_level_source(action: &Action) -> WheelLevelSource {
    match action {
        Action::BrightnessStep { .. } => WheelLevelSource::KeyboardBrightness,
        Action::System {
            action: SystemAction::VolumeUp | SystemAction::VolumeDown,
        } => WheelLevelSource::SystemVolume,
        Action::System {
            action: SystemAction::ScreenBrightnessUp | SystemAction::ScreenBrightnessDown,
        } => WheelLevelSource::ScreenBrightness,
        _ => WheelLevelSource::None,
    }
}

fn wheel_level_source(profile: &WheelProfile) -> WheelLevelSource {
    let cw = action_level_source(&profile.cw);
    if cw != WheelLevelSource::None {
        cw
    } else {
        action_level_source(&profile.ccw)
    }
}

/// Parse `wpctl get-volume @DEFAULT_AUDIO_SINK@` output into `(percent, muted)`.
pub fn parse_wpctl_volume(output: &str) -> Option<(u8, bool)> {
    let muted = output.contains("[MUTED]");
    let num = output.split_whitespace().nth(1)?.parse::<f32>().ok()?;
    if !num.is_finite() {
        return None;
    }
    let pct = (num * 100.0).round().clamp(0.0, 100.0) as u8;
    Some((pct, muted))
}

fn read_system_volume() -> Option<(u8, bool)> {
    let mut cmd = Command::new("wpctl");
    cmd.args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    crate::audio::configure_user_audio_env(&mut cmd);
    let out = cmd.output().ok()?;
    if out.status.success() {
        let text = String::from_utf8_lossy(&out.stdout);
        if let Some(parsed) = parse_wpctl_volume(&text) {
            return Some(parsed);
        }
    }
    None
}

fn read_screen_brightness() -> Option<u8> {
    let entries = fs::read_dir("/sys/class/backlight").ok()?;
    for entry in entries.flatten() {
        let dir = entry.path();
        let cur: f32 = fs::read_to_string(dir.join("brightness"))
            .ok()?
            .trim()
            .parse()
            .ok()?;
        let max: f32 = fs::read_to_string(dir.join("max_brightness"))
            .ok()?
            .trim()
            .parse()
            .ok()?;
        if max > 0.0 {
            return Some(((cur / max) * 100.0).round().clamp(0.0, 100.0) as u8);
        }
    }
    None
}

/// Callback invoked to run user-bound `Action::Command` strings in the user session.
pub type CommandHandler = Arc<dyn Fn(&str) + Send + Sync>;

/// Routes auxiliary Bragi HID packets to configured actions or built-in
/// K100 defaults (`ctrlwheelb`, `profswitch`, `light`, `lock`, Control Wheel).
pub struct InputRouter {
    config: Arc<Mutex<BindingsConfig>>,
    store: BindingStore,
    keymap: Option<&'static Keymap>,
    prev_bits: Mutex<[u8; 24]>,
    emitter: Arc<Mutex<Option<UinputEmitter>>>,
    emitter_failed: AtomicBool,
    win_lock: Arc<AtomicBool>,
    wheel_level_cache: Arc<Mutex<(Option<u8>, bool)>>,
    volume_poll_pending: Arc<AtomicBool>,
    engine: EngineHandle,
    profiles: ProfileStore,
    profile_cursor: AtomicUsize,
    on_state_change: Mutex<Option<StateNotify>>,
    command_handler: Mutex<Option<CommandHandler>>,
}

impl InputRouter {
    pub fn new(
        engine: EngineHandle,
        keymap: Option<&'static Keymap>,
        store: BindingStore,
        profiles: ProfileStore,
    ) -> Self {
        let initial = store.load().unwrap_or_default();
        let router = Self {
            config: Arc::new(Mutex::new(initial)),
            store,
            keymap,
            prev_bits: Mutex::new([0u8; 24]),
            emitter: Arc::new(Mutex::new(None)),
            emitter_failed: AtomicBool::new(false),
            win_lock: Arc::new(AtomicBool::new(false)),
            wheel_level_cache: Arc::new(Mutex::new((None, false))),
            volume_poll_pending: Arc::new(AtomicBool::new(false)),
            engine,
            profiles,
            profile_cursor: AtomicUsize::new(0),
            on_state_change: Mutex::new(None),
            command_handler: Mutex::new(None),
        };
        router.sync_indicators();
        router.schedule_volume_refresh(0);
        router
    }

    pub fn set_state_notifier(&self, cb: StateNotify) {
        if let Ok(mut slot) = self.on_state_change.lock() {
            *slot = Some(cb);
        }
    }

    /// Install a handler for `Action::Command` so the root system daemon can
    /// delegate shell commands to the logged-in user session instead of running
    /// them as `root`.
    pub fn set_command_handler(&self, cb: CommandHandler) {
        if let Ok(mut slot) = self.command_handler.lock() {
            *slot = Some(cb);
        }
    }

    /// Update the cached system volume/mute state reported by the user-session
    /// tray helper and immediately refresh the Control Wheel ring & Mute LED.
    pub fn set_external_volume(&self, pct: u8, muted: bool) {
        if let Ok(mut g) = self.wheel_level_cache.lock() {
            *g = (Some(pct.min(100)), muted);
        }
        let profile = self
            .config
            .lock()
            .map(|c| c.current_wheel_profile())
            .unwrap_or_else(|_| default_wheel_profiles().remove(0));
        let (wheel_level, wheel_muted) = match wheel_level_source(&profile) {
            WheelLevelSource::None => (None, false),
            WheelLevelSource::KeyboardBrightness => {
                (Some(self.engine.current_brightness_percent()), false)
            }
            WheelLevelSource::ScreenBrightness => (read_screen_brightness(), false),
            WheelLevelSource::SystemVolume => (Some(pct.min(100)), muted),
        };
        self.engine.set_indicators(Indicators {
            win_lock: self.win_lock.load(Ordering::Relaxed),
            audio_muted: muted,
            wheel_color: profile.color,
            show_wheel: true,
            wheel_level,
            wheel_muted,
        });
    }

    fn notify_state(&self) {
        let cb = self.on_state_change.lock().ok().and_then(|g| g.clone());
        if let Some(cb) = cb {
            cb();
        }
    }

    pub fn on_brightness_changed(&self) {
        self.sync_indicators();
    }

    fn schedule_volume_refresh(&self, delay_ms: u64) {
        if self.volume_poll_pending.swap(true, Ordering::AcqRel) {
            return;
        }
        let flag = self.volume_poll_pending.clone();
        let cache = self.wheel_level_cache.clone();
        let cfg = self.config.clone();
        let engine = self.engine.clone();
        let win_lock = self.win_lock.clone();
        thread::spawn(move || {
            if delay_ms > 0 {
                thread::sleep(Duration::from_millis(delay_ms));
            }
            let result = read_system_volume();
            flag.store(false, Ordering::Release);
            if let Some((pct, muted)) = result {
                if let Ok(mut g) = cache.lock() {
                    *g = (Some(pct), muted);
                }
                if let Ok(c) = cfg.lock() {
                    let profile = c.current_wheel_profile();
                    let is_vol = wheel_level_source(&profile) == WheelLevelSource::SystemVolume;
                    let (wheel_level, wheel_muted) = if is_vol {
                        (Some(pct), muted)
                    } else {
                        match wheel_level_source(&profile) {
                            WheelLevelSource::KeyboardBrightness => {
                                (Some(engine.current_brightness_percent()), false)
                            }
                            WheelLevelSource::ScreenBrightness => (read_screen_brightness(), false),
                            _ => (None, false),
                        }
                    };
                    engine.set_indicators(Indicators {
                        win_lock: win_lock.load(Ordering::Relaxed),
                        audio_muted: muted,
                        wheel_color: profile.color,
                        show_wheel: true,
                        wheel_level,
                        wheel_muted,
                    });
                }
            }
        });
    }

    fn sync_indicators(&self) {
        let profile = self
            .config
            .lock()
            .map(|c| c.current_wheel_profile())
            .unwrap_or_else(|_| default_wheel_profiles().remove(0));
        let (cached_vol, audio_muted) = self
            .wheel_level_cache
            .lock()
            .map(|g| *g)
            .unwrap_or((None, false));
        let (wheel_level, wheel_muted) = match wheel_level_source(&profile) {
            WheelLevelSource::None => (None, false),
            WheelLevelSource::KeyboardBrightness => {
                (Some(self.engine.current_brightness_percent()), false)
            }
            WheelLevelSource::ScreenBrightness => (read_screen_brightness(), false),
            WheelLevelSource::SystemVolume => {
                self.schedule_volume_refresh(0);
                (cached_vol, audio_muted)
            }
        };
        self.engine.set_indicators(Indicators {
            win_lock: self.win_lock.load(Ordering::Relaxed),
            audio_muted,
            wheel_color: profile.color,
            show_wheel: true,
            wheel_level,
            wheel_muted,
        });
    }

    pub fn win_lock(&self) -> bool {
        self.win_lock.load(Ordering::Relaxed)
    }

    pub fn set_win_lock(&self, locked: bool) {
        self.win_lock.store(locked, Ordering::Relaxed);
        self.sync_indicators();
        self.notify_state();
    }

    /// Safely grab the keyboard's evdev node ONLY after opening `/dev/uinput`.
    pub fn start_evdev_grab(self: &Arc<Self>) -> Option<GrabGuard> {
        let Some(path) = find_corsair_keyboard_event() else {
            eprintln!("input: no keyboard evdev node found for grab");
            return None;
        };
        {
            let Ok(mut slot) = self.emitter.lock() else {
                return None;
            };
            if slot.is_none() {
                match UinputEmitter::open() {
                    Ok(em) => *slot = Some(em),
                    Err(e) => {
                        eprintln!("input: {e} (skipping evdev grab)");
                        return None;
                    }
                }
            }
        }
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&path)
        else {
            eprintln!("input: cannot open {} for grab", path.display());
            return None;
        };
        let fd = file.as_raw_fd();
        if unsafe { libc::ioctl(fd, EVIOCGRAB, 1) } < 0 {
            eprintln!("input: EVIOCGRAB failed on {}", path.display());
            return None;
        }
        println!(
            "input: grabbed {} for Win-Lock & full remapping",
            path.display()
        );

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let router = self.clone();
        let handle = thread::spawn(move || {
            let mut buf = [0u8; 24];
            let mut current = Some(file);
            while !stop_bg.load(Ordering::Relaxed) {
                let Some(ref mut f) = current else {
                    thread::sleep(Duration::from_secs(1));
                    if stop_bg.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Some(new_path) = find_corsair_keyboard_event() {
                        if let Ok(nf) = OpenOptions::new()
                            .read(true)
                            .custom_flags(libc::O_NONBLOCK)
                            .open(&new_path)
                        {
                            if unsafe { libc::ioctl(nf.as_raw_fd(), EVIOCGRAB, 1) } >= 0 {
                                println!("input: re-grabbed {}", new_path.display());
                                current = Some(nf);
                            }
                        }
                    }
                    continue;
                };
                match f.read(&mut buf) {
                    Ok(n) if n >= 24 => {
                        let type_ = u16::from_ne_bytes([buf[16], buf[17]]);
                        let code = u16::from_ne_bytes([buf[18], buf[19]]);
                        let value = i32::from_ne_bytes([buf[20], buf[21], buf[22], buf[23]]);
                        if type_ == EV_KEY {
                            router.handle_evdev_key(code, value);
                        }
                    }
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => {
                        unsafe {
                            let _ = libc::ioctl(f.as_raw_fd(), EVIOCGRAB, 0);
                        }
                        current = None;
                    }
                }
            }
            if let Some(f) = current {
                unsafe {
                    let _ = libc::ioctl(f.as_raw_fd(), EVIOCGRAB, 0);
                }
            }
        });
        Some(GrabGuard {
            stop,
            handle: Some(handle),
        })
    }

    fn handle_evdev_key(&self, code: u16, value: i32) {
        if value == 1 {
            self.engine.note_key_press(code);
        }
        if self.win_lock.load(Ordering::Relaxed) && (code == KEY_LEFTMETA || code == KEY_RIGHTMETA)
        {
            return;
        }
        // Look up the explicit binding in-place without cloning BindingsConfig.
        let explicit = self.keymap.and_then(|km| {
            let key = km.keys.iter().find(|k| k.evdev == Some(code))?;
            self.config
                .lock()
                .ok()
                .and_then(|cfg| cfg.bindings.get(&key.id).cloned())
        });
        if let Some(action) = explicit {
            match action {
                Action::Disabled => return,
                Action::Default => {}
                Action::Key { code: target } => {
                    self.with_emitter(|em| em.emit_key_raw(target, value));
                    return;
                }
                other => {
                    if value == 1 {
                        self.dispatch_action(other);
                    }
                    return;
                }
            }
        }
        self.with_emitter(|em| em.emit_key_raw(code, value));
        if value == 1 && matches!(code, 113..=115) {
            self.schedule_volume_refresh(50);
        }
    }

    pub fn config(&self) -> BindingsConfig {
        self.config
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    fn replace_config(&self, cfg: BindingsConfig, notify: bool) -> BindingsConfig {
        if let Ok(mut g) = self.config.lock() {
            *g = cfg.clone();
        }
        if notify {
            self.sync_indicators();
            self.notify_state();
        }
        cfg
    }

    pub fn set_binding(&self, key_id: &str, action: Action) -> Result<BindingsConfig, String> {
        Ok(self.replace_config(self.store.set_binding(key_id, action)?, false))
    }

    pub fn clear_binding(&self, key_id: &str) -> Result<BindingsConfig, String> {
        Ok(self.replace_config(self.store.clear_binding(key_id)?, false))
    }

    pub fn set_wheel_mode(&self, mode: WheelMode) -> Result<BindingsConfig, String> {
        Ok(self.replace_config(self.store.set_wheel_mode(mode)?, true))
    }

    pub fn set_active_wheel(&self, id: &str) -> Result<BindingsConfig, String> {
        Ok(self.replace_config(self.store.set_active_wheel(id)?, true))
    }

    pub fn save_wheel_profiles(
        &self,
        profiles: Vec<WheelProfile>,
        active_id: &str,
    ) -> Result<BindingsConfig, String> {
        Ok(self.replace_config(self.store.save_wheel_profiles(profiles, active_id)?, true))
    }

    pub fn apply_config(&self, cfg: BindingsConfig) -> Result<(), String> {
        self.store.save(&cfg)?;
        self.replace_config(cfg, true);
        Ok(())
    }

    pub fn detect_rising_edges(&self, bits: &[u8]) -> Vec<usize> {
        let Ok(mut prev) = self.prev_bits.lock() else {
            return Vec::new();
        };
        let len = bits.len().min(prev.len());
        let mut edges = Vec::new();
        for (byte_idx, &cur) in bits.iter().enumerate().take(len) {
            let rising = cur & !prev[byte_idx];
            if rising != 0 {
                for bit in 0..8 {
                    if rising & (1 << bit) != 0 {
                        edges.push(byte_idx * 8 + bit);
                    }
                }
            }
            prev[byte_idx] = cur;
        }
        edges
    }

    pub fn handle_raw_packet(&self, buf: &[u8]) {
        let Some(report) = bragi::parse_input_report(buf) else {
            return;
        };
        match report {
            InputReport::Dial(delta) => self.handle_dial(delta),
            InputReport::KeyBits(bits) => {
                for bit_idx in self.detect_rising_edges(&bits) {
                    if let Some(key_id) = key_id_for_bit(bit_idx, self.keymap) {
                        self.handle_key_press(&key_id);
                    }
                }
            }
        }
    }

    fn with_emitter(&self, f: impl FnOnce(&mut UinputEmitter)) {
        if self.emitter_failed.load(Ordering::Relaxed) {
            return;
        }
        let Ok(mut slot) = self.emitter.lock() else {
            return;
        };
        if slot.is_none() {
            match UinputEmitter::open() {
                Ok(em) => *slot = Some(em),
                Err(e) => {
                    self.emitter_failed.store(true, Ordering::Relaxed);
                    eprintln!("input: {e}");
                    return;
                }
            }
        }
        if let Some(em) = slot.as_mut() {
            f(em);
        }
    }

    fn handle_dial(&self, delta: i32) {
        let (action, source) = self
            .config
            .lock()
            .ok()
            .map(|c| {
                let p = c.current_wheel_profile();
                let src = wheel_level_source(&p);
                let act = if delta > 0 { p.cw } else { p.ccw };
                (act, src)
            })
            .unzip();
        if let Some(action) = action {
            self.dispatch_action(action);
        }
        match source.unwrap_or(WheelLevelSource::None) {
            WheelLevelSource::SystemVolume => self.schedule_volume_refresh(50),
            WheelLevelSource::ScreenBrightness => self.sync_indicators(),
            _ => {}
        }
    }

    fn cycle_wheel_profile(&self) {
        let cfg_opt = if let Ok(mut g) = self.config.lock() {
            g.cycle_wheel();
            Some(g.clone())
        } else {
            None
        };
        if let Some(cfg) = cfg_opt {
            let _ = self.store.save(&cfg);
        }
        self.sync_indicators();
        self.notify_state();
    }

    fn handle_key_press(&self, key_id: &str) {
        self.engine.note_key();
        let explicit = self
            .config
            .lock()
            .ok()
            .and_then(|cfg| cfg.bindings.get(key_id).cloned());

        if let Some(action) = explicit {
            self.dispatch_action(action);
            return;
        }

        match key_id {
            "ctrlwheelb" => self.cycle_wheel_profile(),
            "profswitch" => self.cycle_profile(),
            "mute" => self.dispatch_system(SystemAction::Mute),
            "volup" => self.dispatch_system(SystemAction::VolumeUp),
            "voldn" => self.dispatch_system(SystemAction::VolumeDown),
            "stop" => self.dispatch_system(SystemAction::Stop),
            "prev" => self.dispatch_system(SystemAction::PrevTrack),
            "play" => self.dispatch_system(SystemAction::PlayPause),
            "next" => self.dispatch_system(SystemAction::NextTrack),
            "light" => {
                let cur = self.engine.current_brightness_percent();
                let next = match cur {
                    0 => 33,
                    1..=49 => 67,
                    50..=83 => 100,
                    _ => 0,
                };
                self.engine.set_brightness_percent_async(next);
                self.sync_indicators();
                self.notify_state();
            }
            "lock" => {
                let prev = self.win_lock.load(Ordering::Relaxed);
                self.win_lock.store(!prev, Ordering::Relaxed);
                self.sync_indicators();
                self.notify_state();
            }
            _ => {}
        }
    }

    fn dispatch_action(&self, action: Action) {
        match action {
            Action::Default | Action::Disabled => {}
            Action::Key { code } => self.with_emitter(|em| em.tap_key(code)),
            Action::Combo { codes } => {
                if !codes.is_empty() {
                    self.with_emitter(|em| em.send_combo(&codes));
                }
            }
            Action::Macro { steps } => {
                let emitter = self.emitter.clone();
                if self.emitter_failed.load(Ordering::Relaxed) {
                    return;
                }
                thread::spawn(move || {
                    for step in steps.into_iter().take(MAX_MACRO_STEPS) {
                        match step {
                            MacroStep::Delay { ms } => {
                                thread::sleep(Duration::from_millis(u64::from(
                                    ms.min(MAX_MACRO_DELAY_MS),
                                )));
                            }
                            MacroStep::KeyDown { code } => {
                                if let Ok(mut slot) = emitter.lock() {
                                    if slot.is_none() {
                                        *slot = UinputEmitter::open().ok();
                                    }
                                    if let Some(em) = slot.as_mut() {
                                        em.send_key(code, true);
                                    }
                                }
                            }
                            MacroStep::KeyUp { code } => {
                                if let Ok(mut slot) = emitter.lock() {
                                    if let Some(em) = slot.as_mut() {
                                        em.send_key(code, false);
                                    }
                                }
                            }
                        }
                    }
                });
            }
            Action::Text { text } => self.with_emitter(|em| em.type_text(&text)),
            Action::Command { command } => {
                let handler = self.command_handler.lock().ok().and_then(|g| g.clone());
                if let Some(cb) = handler {
                    cb(&command);
                } else {
                    let _ = Command::new("sh")
                        .args(["-c", &command])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn();
                }
            }
            Action::MouseButton { button } => self.with_emitter(|em| em.tap_mouse(button)),
            Action::MouseScroll { delta } => self.with_emitter(|em| em.scroll(delta)),
            Action::System { action } => self.dispatch_system(action),
            Action::SwitchProfile { name } => self.apply_profile(&name),
            Action::CycleProfile => self.cycle_profile(),
            Action::BrightnessStep { delta } => self.step_brightness(i32::from(delta)),
        }
    }

    fn dispatch_system(&self, action: SystemAction) {
        if let Some(code) = system_action_key_code(action) {
            self.with_emitter(|em| em.tap_key(code));
            if matches!(
                action,
                SystemAction::Mute | SystemAction::VolumeUp | SystemAction::VolumeDown
            ) {
                self.schedule_volume_refresh(50);
            }
            return;
        }
        match action {
            SystemAction::LockScreen => {
                let _ = Command::new("loginctl")
                    .arg("lock-sessions")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
            }
            SystemAction::ToggleWinLock => {
                let prev = self.win_lock.load(Ordering::Relaxed);
                self.set_win_lock(!prev);
            }
            SystemAction::CycleWheelMode => self.cycle_wheel_profile(),
            SystemAction::ToggleLighting => {
                if self.engine.current() != "off" {
                    let _ = self.engine.set(EffectSpec::Off);
                } else if let Some(saved) = crate::engine::load_last_state() {
                    if let Some(spec) = EffectSpec::parse(&saved.effect) {
                        let _ = self.engine.set(spec);
                    }
                }
                self.notify_state();
            }
            _ => {}
        }
    }

    fn step_brightness(&self, delta: i32) {
        let cur = i32::from(self.engine.current_brightness_percent());
        let next = (cur + delta).clamp(0, 100) as u8;
        self.engine.set_brightness_percent_async(next);
        self.sync_indicators();
        self.notify_state();
    }

    fn apply_profile(&self, name: &str) {
        if let Ok(profile) = self.profiles.get(name) {
            if let Some(spec) = EffectSpec::parse(&profile.effect) {
                let _ = self.engine.brightness(profile.brightness);
                let _ = self.engine.set(spec);
                if let Some(cfg) = profile.bindings {
                    let _ = self.apply_config(cfg);
                    return;
                }
                self.notify_state();
            }
        }
    }

    fn cycle_profile(&self) {
        let Ok(list) = self.profiles.load() else {
            return;
        };
        if list.is_empty() {
            return;
        }
        let idx = self.profile_cursor.fetch_add(1, Ordering::Relaxed) % list.len();
        self.apply_profile(&list[idx].name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str) -> BindingStore {
        let dir = std::env::temp_dir().join(format!(
            "ckb-bindings-test-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        BindingStore::new(dir.join("bindings.json"))
    }

    #[test]
    fn binding_store_round_trip() {
        let store = temp_store("roundtrip");
        assert_eq!(store.load().unwrap(), BindingsConfig::default());

        let action = Action::Macro {
            steps: vec![
                MacroStep::KeyDown { code: 30 },
                MacroStep::Delay { ms: 20 },
                MacroStep::KeyUp { code: 30 },
            ],
        };
        store.set_binding("G1", action.clone()).unwrap();
        store.set_wheel_mode(WheelMode::Brightness).unwrap();

        let loaded = store.load().unwrap();
        assert_eq!(loaded.wheel_mode, WheelMode::Brightness);
        assert_eq!(loaded.bindings.get("g1"), Some(&action));

        store.clear_binding("g1").unwrap();
        assert!(store.load().unwrap().bindings.is_empty());
        let _ = fs::remove_dir_all(store.path().parent().unwrap());
    }

    #[test]
    fn rising_edge_detection_fires_once_per_press() {
        let store = temp_store("edges");
        let profiles = ProfileStore::new(store.path().with_file_name("profiles.json"));
        let engine = crate::engine::spawn(0x1b1c, 0x1bc5);
        let router = InputRouter::new(engine.clone(), None, store, profiles);

        let mut bits = [0u8; 24];
        bits[16] = 0b0000_1000; // bit 131 (g1)
        assert_eq!(router.detect_rising_edges(&bits), vec![131]);
        assert!(router.detect_rising_edges(&bits).is_empty());
        bits[16] = 0;
        assert!(router.detect_rising_edges(&bits).is_empty());
        bits[16] = 0b0000_1000;
        assert_eq!(router.detect_rising_edges(&bits), vec![131]);
        engine.shutdown();
    }

    #[test]
    fn wheel_mode_parses_legacy_names() {
        assert_eq!(WheelMode::parse("volume"), Some(WheelMode::Volume));
        assert_eq!(WheelMode::parse("bright"), Some(WheelMode::Brightness));
        assert_eq!(WheelMode::parse("zoom"), Some(WheelMode::Zoom));
        assert_eq!(WheelMode::parse("bogus"), None);
    }

    #[test]
    fn wheel_profiles_cycle_skips_disabled_and_round_trips() {
        let mut cfg = BindingsConfig::default();
        assert_eq!(cfg.wheel_profiles.len(), 6);
        cfg.wheel_profiles[1].enabled = false;
        let next = cfg.cycle_wheel();
        assert_eq!(next.id, "scroll");
        assert_eq!(cfg.active_wheel, "scroll");

        let json = serde_json::to_string(&Action::System {
            action: SystemAction::MicMute,
        })
        .unwrap();
        let parsed: Action = serde_json::from_str(&json).unwrap();
        assert_eq!(
            parsed,
            Action::System {
                action: SystemAction::MicMute
            }
        );
    }

    #[test]
    fn parse_wpctl_volume_and_detect_level_sources() {
        assert_eq!(parse_wpctl_volume("Volume: 0.40\n"), Some((40, false)));
        assert_eq!(
            parse_wpctl_volume("Volume: 0.65 [MUTED]\n"),
            Some((65, true))
        );
        assert_eq!(parse_wpctl_volume("Volume: 1.25"), Some((100, false)));
        assert_eq!(parse_wpctl_volume("garbage"), None);

        let profiles = default_wheel_profiles();
        assert_eq!(wheel_level_source(&profiles[0]), WheelLevelSource::SystemVolume);
        assert_eq!(
            wheel_level_source(&profiles[1]),
            WheelLevelSource::KeyboardBrightness
        );
        assert_eq!(wheel_level_source(&profiles[2]), WheelLevelSource::None);
    }

    #[test]
    fn media_and_volume_roller_bits_map_correctly() {
        let km = Keymap::by_name("k100").unwrap();
        assert_eq!(key_id_for_bit(102, Some(km)).as_deref(), Some("mute"));
        assert_eq!(key_id_for_bit(103, Some(km)).as_deref(), Some("volup"));
        assert_eq!(key_id_for_bit(104, Some(km)).as_deref(), Some("voldn"));
        assert_eq!(key_id_for_bit(123, Some(km)).as_deref(), Some("stop"));
        assert_eq!(key_id_for_bit(124, Some(km)).as_deref(), Some("play"));
        assert_eq!(key_id_for_bit(125, Some(km)).as_deref(), Some("next"));
        assert_eq!(key_id_for_bit(126, Some(km)).as_deref(), Some("prev"));
    }

    #[test]
    fn command_handler_delegates_and_external_volume_updates_cache() {
        let engine = crate::engine::spawn(0x1b1c, 0x1bc5);
        let store = temp_store("delegation");
        let profiles = ProfileStore::new(store.path().with_file_name("profiles.json"));
        let router = InputRouter::new(engine.clone(), None, store.clone(), profiles);

        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_cb = seen.clone();
        router.set_command_handler(Arc::new(move |cmd| {
            seen_cb.lock().unwrap().push(cmd.to_string());
        }));
        router.dispatch_action(Action::Command {
            command: "echo should_not_exec".into(),
        });
        assert_eq!(*seen.lock().unwrap(), vec!["echo should_not_exec".to_string()]);

        router.set_external_volume(73, true);
        assert_eq!(*router.wheel_level_cache.lock().unwrap(), (Some(73), true));

        engine.shutdown();
        let _ = fs::remove_dir_all(store.path().parent().unwrap());
    }
}
