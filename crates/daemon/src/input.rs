//! Auxiliary Bragi input router, binding store, and `/dev/uinput` emitter.
//!
//! Decodes Corsair key-state bitfields (`G1-G6`, `profswitch`, `light`,
//! `lock`, `ctrlwheelb`, ...) and Control Wheel dial events forwarded from the
//! USB drainer thread (`EP 0x83`), then dispatches remapped keys, combos,
//! macros, profile switches, brightness steps, and wheel actions.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use ckb_devices::keymap::Keymap;
use ckb_devices::protocol::bragi::{self, InputReport};
use serde::{Deserialize, Serialize};

use crate::engine::{EffectSpec, EngineHandle};
use crate::profiles::ProfileStore;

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
}

impl WheelMode {
    pub fn as_str(self) -> &'static str {
        match self {
            WheelMode::Volume => "volume",
            WheelMode::Brightness => "brightness",
            WheelMode::Scroll => "scroll",
            WheelMode::Track => "track",
            WheelMode::Zoom => "zoom",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "volume" | "vol" => Some(WheelMode::Volume),
            "brightness" | "bright" => Some(WheelMode::Brightness),
            "scroll" => Some(WheelMode::Scroll),
            "track" | "media" => Some(WheelMode::Track),
            "zoom" => Some(WheelMode::Zoom),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            WheelMode::Volume => WheelMode::Brightness,
            WheelMode::Brightness => WheelMode::Scroll,
            WheelMode::Scroll => WheelMode::Track,
            WheelMode::Track => WheelMode::Zoom,
            WheelMode::Zoom => WheelMode::Volume,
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

/// Action bound to a key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Default,
    Disabled,
    Key { code: u16 },
    Combo { codes: Vec<u16> },
    Macro { steps: Vec<MacroStep> },
    SwitchProfile { name: String },
    CycleProfile,
    BrightnessStep { delta: i8 },
}

/// Persisted binding configuration.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BindingsConfig {
    #[serde(default)]
    pub bindings: BTreeMap<String, Action>,
    #[serde(default)]
    pub wheel_mode: WheelMode,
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

const KEY_MINUS: u16 = 12;
const KEY_EQUAL: u16 = 13;
const KEY_LEFTCTRL: u16 = 29;
const KEY_VOLUMEDOWN: u16 = 114;
const KEY_VOLUMEUP: u16 = 115;
const KEY_NEXTSONG: u16 = 163;
const KEY_PREVIOUSSONG: u16 = 165;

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

    pub fn send_key(&mut self, code: u16, down: bool) {
        self.emit_raw(EV_KEY, code, if down { 1 } else { 0 });
        self.syn();
    }

    pub fn tap_key(&mut self, code: u16) {
        self.send_key(code, true);
        self.send_key(code, false);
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

/// Routes auxiliary Bragi HID packets to configured actions or built-in
/// K100 defaults (`ctrlwheelb`, `profswitch`, `light`, Control Wheel).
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
}

impl InputRouter {
    pub fn new(
        engine: EngineHandle,
        keymap: Option<&'static Keymap>,
        store: BindingStore,
        profiles: ProfileStore,
    ) -> Self {
        let initial = store.load().unwrap_or_default();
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
        }
    }

    pub fn win_lock(&self) -> bool {
        self.win_lock.load(Ordering::Relaxed)
    }

    pub fn set_win_lock(&self, locked: bool) {
        self.win_lock.store(locked, Ordering::Relaxed);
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
        Ok(cfg)
    }

    /// Replace and persist the entire bindings + wheel-mode configuration.
    pub fn apply_config(&self, cfg: BindingsConfig) -> Result<(), String> {
        self.store.save(&cfg)?;
        if let Ok(mut g) = self.config.lock() {
            *g = cfg;
        }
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
        let sign = if delta > 0 { 1 } else { -1 };
        let mode = self.config().wheel_mode;
        match mode {
            WheelMode::Volume => {
                let code = if sign > 0 {
                    KEY_VOLUMEUP
                } else {
                    KEY_VOLUMEDOWN
                };
                self.with_emitter(|em| em.tap_key(code));
            }
            WheelMode::Brightness => {
                self.step_brightness(sign * 10);
            }
            WheelMode::Scroll => {
                self.with_emitter(|em| em.scroll(sign));
            }
            WheelMode::Track => {
                let code = if sign > 0 {
                    KEY_NEXTSONG
                } else {
                    KEY_PREVIOUSSONG
                };
                self.with_emitter(|em| em.tap_key(code));
            }
            WheelMode::Zoom => {
                let key = if sign > 0 { KEY_EQUAL } else { KEY_MINUS };
                self.with_emitter(|em| em.send_combo(&[KEY_LEFTCTRL, key]));
            }
        }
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
            "ctrlwheelb" => {
                let next = self.config().wheel_mode.next();
                if let Err(e) = self.set_wheel_mode(next) {
                    eprintln!("input: wheel mode save failed: {e}");
                }
            }
            "profswitch" => self.cycle_profile(),
            "light" => {
                let cur = self.engine.current_brightness_percent();
                let next = match cur {
                    0 => 33,
                    1..=49 => 67,
                    50..=83 => 100,
                    _ => 0,
                };
                let _ = self.engine.brightness_percent(next);
            }
            "lock" => {
                let prev = self.win_lock.load(Ordering::Relaxed);
                self.win_lock.store(!prev, Ordering::Relaxed);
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
            Action::SwitchProfile { name } => self.apply_profile(&name),
            Action::CycleProfile => self.cycle_profile(),
            Action::BrightnessStep { delta } => self.step_brightness(i32::from(delta)),
        }
    }

    fn step_brightness(&self, delta: i32) {
        let cur = i32::from(self.engine.current_brightness_percent());
        let next = (cur + delta).clamp(0, 100) as u8;
        let _ = self.engine.brightness_percent(next);
    }

    fn apply_profile(&self, name: &str) {
        if let Ok(profile) = self.profiles.get(name) {
            if let Some(spec) = EffectSpec::parse(&profile.effect) {
                let _ = self.engine.brightness(profile.brightness);
                let _ = self.engine.set(spec);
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
        assert_eq!(WheelMode::Zoom.next(), WheelMode::Volume);
    }
}
