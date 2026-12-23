//! Auxiliary Bragi input router, binding store, and `/dev/uinput` emitter.
//!
//! Decodes Corsair key-state bitfields (`G1-G6`, `profswitch`, `light`,
//! `lock`, `ctrlwheelb`, ...) and Control Wheel dial events forwarded from the
//! USB drainer thread (`EP 0x83`), then dispatches remapped keys, combos,
//! macros, profile switches, brightness steps, and wheel actions.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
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

use crate::engine::{EffectSpec, EngineHandle, Indicators};
use crate::profiles::ProfileStore;
use crate::reactive::find_keyboard_event;

const MAX_MACRO_STEPS: usize = 256;
const MAX_MACRO_DELAY_MS: u32 = 5_000;

/// What turning the K100 Control Wheel does.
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

    pub fn next(self) -> Self {
        match self {
            WheelMode::Volume => WheelMode::Brightness,
            WheelMode::Brightness => WheelMode::Scroll,
            WheelMode::Scroll => WheelMode::Track,
            WheelMode::Track => WheelMode::Zoom,
            WheelMode::Zoom => WheelMode::AppSwitch,
            WheelMode::AppSwitch => WheelMode::Volume,
        }
    }

    /// Distinct RGB color rendered on the K100's 8-LED Control Wheel ring.
    pub fn ring_color(self) -> [u8; 3] {
        match self {
            WheelMode::Volume => [0, 210, 255],
            WheelMode::Brightness => [255, 235, 180],
            WheelMode::Scroll => [50, 230, 130],
            WheelMode::Track => [170, 90, 255],
            WheelMode::Zoom => [255, 140, 40],
            WheelMode::AppSwitch => [255, 77, 141],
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

/// JSON-backed binding store at `$XDG_CONFIG_HOME/ckb-parity/bindings.json`.
#[derive(Debug, Clone)]
pub struct BindingStore {
    path: PathBuf,
}

impl BindingStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn user_default() -> Self {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from(".config"));
        Self::new(base.join("ckb-parity").join("bindings.json"))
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
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("cannot create config dir: {e}"))?;
        }
        let text = serde_json::to_string_pretty(cfg)
            .map_err(|e| format!("cannot encode bindings: {e}"))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, text).map_err(|e| format!("cannot write bindings: {e}"))?;
        fs::rename(&tmp, &self.path).map_err(|e| format!("cannot replace bindings: {e}"))?;
        Ok(())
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

// Linux uinput ioctl numbers (64-bit / standard asm/uinput.h).
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_SET_RELBIT: libc::c_ulong = 0x4004_5566;

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_REL: u16 = 0x02;
const SYN_REPORT: u16 = 0x00;
const REL_WHEEL: u16 = 0x08;
const BUS_USB: u16 = 0x03;

const KEY_TAB: u16 = 15;
const KEY_MINUS: u16 = 12;
const KEY_EQUAL: u16 = 13;
const KEY_LEFTCTRL: u16 = 29;
const KEY_LEFTSHIFT: u16 = 42;
const KEY_LEFTALT: u16 = 56;
const KEY_LEFTMETA: u16 = 125;
const KEY_RIGHTMETA: u16 = 126;
const KEY_MUTE: u16 = 113;
const KEY_VOLUMEDOWN: u16 = 114;
const KEY_VOLUMEUP: u16 = 115;
const KEY_SLEEP: u16 = 142;
const KEY_CALC: u16 = 140;
const KEY_FILE: u16 = 144;
const KEY_MAIL: u16 = 155;
const KEY_BACK: u16 = 158;
const KEY_FORWARD: u16 = 159;
const KEY_NEXTSONG: u16 = 163;
const KEY_PLAYPAUSE: u16 = 164;
const KEY_PREVIOUSSONG: u16 = 165;
const KEY_STOPCD: u16 = 166;
const KEY_HOMEPAGE: u16 = 172;
const KEY_REFRESH: u16 = 173;
const KEY_SEARCH: u16 = 217;
const KEY_BRIGHTNESSDOWN: u16 = 224;
const KEY_BRIGHTNESSUP: u16 = 225;
const KEY_MICMUTE: u16 = 248;
const KEY_SYSRQ: u16 = 99;
const EVIOCGRAB: libc::c_ulong = 0x4004_4590;

#[repr(C)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [u8; 80],
    ff_effects_max: u32,
}

#[repr(C)]
struct InputEvent {
    tv_sec: libc::time_t,
    tv_usec: libc::suseconds_t,
    type_: u16,
    code: u16,
    value: i32,
}

/// Virtual keyboard/wheel emitter backed by `/dev/uinput`.
pub struct UinputEmitter {
    file: File,
}

impl UinputEmitter {
    pub fn open() -> Result<Self, String> {
        let file = OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open("/dev/uinput")
            .map_err(|e| format!("open /dev/uinput: {e}"))?;
        let fd = file.as_raw_fd();

        unsafe {
            if libc::ioctl(fd, UI_SET_EVBIT, libc::c_int::from(EV_SYN)) < 0
                || libc::ioctl(fd, UI_SET_EVBIT, libc::c_int::from(EV_KEY)) < 0
                || libc::ioctl(fd, UI_SET_EVBIT, libc::c_int::from(EV_REL)) < 0
                || libc::ioctl(fd, UI_SET_RELBIT, libc::c_int::from(REL_WHEEL)) < 0
            {
                return Err("uinput: failed to configure event bits".into());
            }
            for code in 1..=248 {
                if libc::ioctl(fd, UI_SET_KEYBIT, code) < 0 {
                    return Err(format!("uinput: failed to enable key {code}"));
                }
            }
            for btn in 272..=276 {
                let _ = libc::ioctl(fd, UI_SET_KEYBIT, btn);
            }
            let mut setup = UinputSetup {
                id: InputId {
                    bustype: BUS_USB,
                    vendor: 0x1b1c,
                    product: 0x0001,
                    version: 1,
                },
                name: [0u8; 80],
                ff_effects_max: 0,
            };
            let label = b"ckb-parity virtual input";
            setup.name[..label.len()].copy_from_slice(label);
            if libc::ioctl(fd, UI_DEV_SETUP, &setup) < 0 {
                return Err("uinput: UI_DEV_SETUP failed".into());
            }
            if libc::ioctl(fd, UI_DEV_CREATE) < 0 {
                return Err("uinput: UI_DEV_CREATE failed".into());
            }
        }
        Ok(Self { file })
    }

    fn emit_raw(&mut self, type_: u16, code: u16, value: i32) {
        let ev = InputEvent {
            tv_sec: 0,
            tv_usec: 0,
            type_,
            code,
            value,
        };
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&ev as *const InputEvent).cast::<u8>(),
                std::mem::size_of::<InputEvent>(),
            )
        };
        let _ = self.file.write_all(bytes);
    }

    fn syn(&mut self) {
        self.emit_raw(EV_SYN, SYN_REPORT, 0);
    }

    pub fn emit_key_raw(&mut self, code: u16, value: i32) {
        self.emit_raw(EV_KEY, code, value);
        self.syn();
    }

    pub fn send_key(&mut self, code: u16, down: bool) {
        self.emit_key_raw(code, if down { 1 } else { 0 });
    }

    pub fn tap_key(&mut self, code: u16) {
        self.send_key(code, true);
        self.send_key(code, false);
    }

    pub fn tap_mouse(&mut self, button: u16) {
        self.tap_key(button);
    }

    pub fn type_text(&mut self, text: &str) {
        for ch in text.chars().take(512) {
            if let Some((code, shift)) = ascii_to_evdev(ch) {
                if shift {
                    self.send_combo(&[KEY_LEFTSHIFT, code]);
                } else {
                    self.tap_key(code);
                }
            }
        }
    }

    pub fn send_combo(&mut self, codes: &[u16]) {
        for &c in codes {
            self.emit_raw(EV_KEY, c, 1);
        }
        self.syn();
        for &c in codes.iter().rev() {
            self.emit_raw(EV_KEY, c, 0);
        }
        self.syn();
    }

    pub fn scroll(&mut self, delta: i32) {
        self.emit_raw(EV_REL, REL_WHEEL, delta);
        self.syn();
    }
}

impl Drop for UinputEmitter {
    fn drop(&mut self) {
        unsafe {
            let _ = libc::ioctl(self.file.as_raw_fd(), UI_DEV_DESTROY);
        }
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
        113 => Some("light".into()),
        114 => Some("lock".into()),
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

fn ascii_to_evdev(ch: char) -> Option<(u16, bool)> {
    let pair = match ch {
        'a' => (30, false), 'b' => (48, false), 'c' => (46, false), 'd' => (32, false),
        'e' => (18, false), 'f' => (33, false), 'g' => (34, false), 'h' => (35, false),
        'i' => (23, false), 'j' => (36, false), 'k' => (37, false), 'l' => (38, false),
        'm' => (50, false), 'n' => (49, false), 'o' => (24, false), 'p' => (25, false),
        'q' => (16, false), 'r' => (19, false), 's' => (31, false), 't' => (20, false),
        'u' => (22, false), 'v' => (47, false), 'w' => (17, false), 'x' => (45, false),
        'y' => (21, false), 'z' => (44, false),
        'A'..='Z' => {
            let (c, _) = ascii_to_evdev(ch.to_ascii_lowercase())?;
            (c, true)
        }
        '1' => (2, false), '2' => (3, false), '3' => (4, false), '4' => (5, false),
        '5' => (6, false), '6' => (7, false), '7' => (8, false), '8' => (9, false),
        '9' => (10, false), '0' => (11, false),
        '!' => (2, true), '@' => (3, true), '#' => (4, true), '$' => (5, true),
        '%' => (6, true), '^' => (7, true), '&' => (8, true), '*' => (9, true),
        '(' => (10, true), ')' => (11, true),
        ' ' => (57, false), '\n' => (28, false), '\t' => (15, false),
        '-' => (12, false), '_' => (12, true), '=' => (13, false), '+' => (13, true),
        '[' => (26, false), '{' => (26, true), ']' => (27, false), '}' => (27, true),
        '\\' => (43, false), '|' => (43, true), ';' => (39, false), ':' => (39, true),
        '\'' => (40, false), '"' => (40, true), '`' => (41, false), '~' => (41, true),
        ',' => (51, false), '<' => (51, true), '.' => (52, false), '>' => (52, true),
        '/' => (53, false), '?' => (53, true),
        _ => return None,
    };
    Some(pair)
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

/// Routes auxiliary Bragi HID packets to configured actions or built-in
/// K100 defaults (`ctrlwheelb`, `profswitch`, `light`, `lock`, Control Wheel).
pub struct InputRouter {
    config: Arc<Mutex<BindingsConfig>>,
    store: BindingStore,
    keymap: Option<&'static Keymap>,
    prev_bits: Mutex<[u8; 24]>,
    emitter: Arc<Mutex<Option<UinputEmitter>>>,
    emitter_failed: AtomicBool,
    win_lock: AtomicBool,
    engine: EngineHandle,
    profiles: ProfileStore,
    profile_cursor: AtomicUsize,
    on_state_change: Mutex<Option<StateNotify>>,
}

impl InputRouter {
    pub fn new(
        engine: EngineHandle,
        keymap: Option<&'static Keymap>,
        store: BindingStore,
        profiles: ProfileStore,
    ) -> Self {
        let initial = store.load().unwrap_or_default();
        engine.set_indicators(Indicators {
            win_lock: false,
            wheel_color: initial.current_wheel_profile().color,
            show_wheel: true,
        });
        Self {
            config: Arc::new(Mutex::new(initial)),
            store,
            keymap,
            prev_bits: Mutex::new([0u8; 24]),
            emitter: Arc::new(Mutex::new(None)),
            emitter_failed: AtomicBool::new(false),
            win_lock: AtomicBool::new(false),
            engine,
            profiles,
            profile_cursor: AtomicUsize::new(0),
            on_state_change: Mutex::new(None),
        }
    }

    pub fn set_state_notifier(&self, cb: StateNotify) {
        if let Ok(mut slot) = self.on_state_change.lock() {
            *slot = Some(cb);
        }
    }

    fn notify_state(&self) {
        let cb = self.on_state_change.lock().ok().and_then(|g| g.clone());
        if let Some(cb) = cb {
            cb();
        }
    }

    fn sync_indicators(&self) {
        let ind = Indicators {
            win_lock: self.win_lock.load(Ordering::Relaxed),
            wheel_color: self.config().current_wheel_profile().color,
            show_wheel: true,
        };
        self.engine.set_indicators(ind);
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
    /// Enables real Win-Lock suppression and zero-double-type remapping of any key.
    pub fn start_evdev_grab(self: &Arc<Self>) -> Option<GrabGuard> {
        let Some(path) = find_keyboard_event() else {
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
        println!("input: grabbed {} for Win-Lock & full remapping", path.display());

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
                    if let Some(new_path) = find_keyboard_event() {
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
        // Real Win-Lock: drop Super/Win keys before forwarding.
        if self.win_lock.load(Ordering::Relaxed) && (code == KEY_LEFTMETA || code == KEY_RIGHTMETA) {
            return;
        }
        // Check explicit remapping for this physical key.
        let key_id = self
            .keymap
            .and_then(|km| km.keys.iter().find(|k| k.evdev == Some(code)))
            .map(|k| k.id.clone());
        if let Some(id) = key_id {
            let explicit = self
                .config
                .lock()
                .ok()
                .and_then(|cfg| cfg.bindings.get(&id).cloned());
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
        }
        self.with_emitter(|em| em.emit_key_raw(code, value));
    }

    pub fn config(&self) -> BindingsConfig {
        self.config
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_binding(&self, key_id: &str, action: Action) -> Result<BindingsConfig, String> {
        let cfg = self.store.set_binding(key_id, action)?;
        if let Ok(mut g) = self.config.lock() {
            *g = cfg.clone();
        }
        Ok(cfg)
    }

    pub fn clear_binding(&self, key_id: &str) -> Result<BindingsConfig, String> {
        let cfg = self.store.clear_binding(key_id)?;
        if let Ok(mut g) = self.config.lock() {
            *g = cfg.clone();
        }
        Ok(cfg)
    }

    pub fn set_wheel_mode(&self, mode: WheelMode) -> Result<BindingsConfig, String> {
        let cfg = self.store.set_wheel_mode(mode)?;
        if let Ok(mut g) = self.config.lock() {
            *g = cfg.clone();
        }
        self.sync_indicators();
        self.notify_state();
        Ok(cfg)
    }

    pub fn set_active_wheel(&self, id: &str) -> Result<BindingsConfig, String> {
        let cfg = self.store.set_active_wheel(id)?;
        if let Ok(mut g) = self.config.lock() {
            *g = cfg.clone();
        }
        self.sync_indicators();
        self.notify_state();
        Ok(cfg)
    }

    pub fn save_wheel_profiles(
        &self,
        profiles: Vec<WheelProfile>,
        active_id: &str,
    ) -> Result<BindingsConfig, String> {
        let cfg = self.store.save_wheel_profiles(profiles, active_id)?;
        if let Ok(mut g) = self.config.lock() {
            *g = cfg.clone();
        }
        self.sync_indicators();
        self.notify_state();
        Ok(cfg)
    }

    /// Replace and persist the entire bindings + wheel-mode configuration.
    pub fn apply_config(&self, cfg: BindingsConfig) -> Result<(), String> {
        self.store.save(&cfg)?;
        if let Ok(mut g) = self.config.lock() {
            *g = cfg;
        }
        self.sync_indicators();
        self.notify_state();
        Ok(())
    }

    /// Detect rising edges between `prev_bits` and `bits` and return bit indices.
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
        let profile = self.config().current_wheel_profile();
        let action = if delta > 0 { profile.cw } else { profile.ccw };
        self.dispatch_action(action);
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
        let explicit = self
            .config
            .lock()
            .ok()
            .and_then(|cfg| cfg.bindings.get(key_id).cloned());

        if let Some(action) = explicit {
            self.dispatch_action(action);
            return;
        }

        // Sensible built-in defaults for Corsair-only keys when unbound.
        match key_id {
            "ctrlwheelb" => self.cycle_wheel_profile(),
            "profswitch" => self.cycle_profile(),
            "light" => {
                let cur = self.engine.current_brightness_percent();
                let next = match cur {
                    0 => 33,
                    1..=49 => 67,
                    50..=83 => 100,
                    _ => 0,
                };
                self.engine.set_brightness_percent_async(next);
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
                let _ = Command::new("sh")
                    .args(["-c", &command])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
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
        let code = match action {
            SystemAction::VolumeUp => Some(KEY_VOLUMEUP),
            SystemAction::VolumeDown => Some(KEY_VOLUMEDOWN),
            SystemAction::Mute => Some(KEY_MUTE),
            SystemAction::MicMute => Some(KEY_MICMUTE),
            SystemAction::PlayPause => Some(KEY_PLAYPAUSE),
            SystemAction::Stop => Some(KEY_STOPCD),
            SystemAction::NextTrack => Some(KEY_NEXTSONG),
            SystemAction::PrevTrack => Some(KEY_PREVIOUSSONG),
            SystemAction::ScreenBrightnessUp => Some(KEY_BRIGHTNESSUP),
            SystemAction::ScreenBrightnessDown => Some(KEY_BRIGHTNESSDOWN),
            SystemAction::Sleep => Some(KEY_SLEEP),
            SystemAction::Screenshot => Some(KEY_SYSRQ),
            SystemAction::Calculator => Some(KEY_CALC),
            SystemAction::BrowserHome => Some(KEY_HOMEPAGE),
            SystemAction::BrowserBack => Some(KEY_BACK),
            SystemAction::BrowserForward => Some(KEY_FORWARD),
            SystemAction::BrowserRefresh => Some(KEY_REFRESH),
            SystemAction::FileManager => Some(KEY_FILE),
            SystemAction::Mail => Some(KEY_MAIL),
            SystemAction::Search => Some(KEY_SEARCH),
            SystemAction::LockScreen => {
                let _ = Command::new("loginctl")
                    .arg("lock-session")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
                None
            }
            SystemAction::ToggleWinLock => {
                let prev = self.win_lock.load(Ordering::Relaxed);
                self.set_win_lock(!prev);
                None
            }
            SystemAction::CycleWheelMode => {
                self.cycle_wheel_profile();
                None
            }
            SystemAction::ToggleLighting => {
                if self.engine.current() != "off" {
                    let _ = self.engine.set(EffectSpec::Off);
                } else if let Some(saved) = crate::engine::load_last_state() {
                    if let Some(spec) = EffectSpec::parse(&saved.effect) {
                        let _ = self.engine.set(spec);
                    }
                }
                self.notify_state();
                None
            }
        };
        if let Some(code) = code {
            self.with_emitter(|em| em.tap_key(code));
        }
    }

    fn step_brightness(&self, delta: i32) {
        let cur = i32::from(self.engine.current_brightness_percent());
        let next = (cur + delta).clamp(0, 100) as u8;
        self.engine.set_brightness_percent_async(next);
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
        // Holding the key does not re-fire.
        assert!(router.detect_rising_edges(&bits).is_empty());
        // Releasing clears the bit.
        bits[16] = 0;
        assert!(router.detect_rising_edges(&bits).is_empty());
        // Pressing again fires once more.
        bits[16] = 0b0000_1000;
        assert_eq!(router.detect_rising_edges(&bits), vec![131]);
        engine.shutdown();
    }

    #[test]
    fn wheel_mode_cycles_and_parses() {
        assert_eq!(WheelMode::parse("volume"), Some(WheelMode::Volume));
        assert_eq!(WheelMode::parse("bright"), Some(WheelMode::Brightness));
        assert_eq!(WheelMode::parse("zoom"), Some(WheelMode::Zoom));
        assert_eq!(WheelMode::parse("bogus"), None);
        assert_eq!(WheelMode::Volume.next(), WheelMode::Brightness);
        assert_eq!(WheelMode::Zoom.next(), WheelMode::AppSwitch);
        assert_eq!(WheelMode::AppSwitch.next(), WheelMode::Volume);
        assert_eq!(WheelMode::AppSwitch.ring_color(), [255, 77, 141]);
        assert_eq!(ascii_to_evdev('A'), Some((30, true)));
        assert_eq!(ascii_to_evdev('a'), Some((30, false)));
    }

    #[test]
    fn wheel_profiles_cycle_skips_disabled_and_round_trips() {
        let mut cfg = BindingsConfig::default();
        assert_eq!(cfg.wheel_profiles.len(), 6);
        cfg.wheel_profiles[1].enabled = false; // skip brightness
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
}
