//! Effect runner: owns the device on a worker thread and renders effects.
//!
//! The D-Bus service holds an [`EngineHandle`] to steer it. The thread keeps
//! the lighting handle open in software mode and restores the previous mode
//! and brightness when it stops.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ckb_devices::keymap::Keymap;
use ckb_devices::protocol::bragi::{self, DeviceError};
use serde::{Deserialize, Serialize};

use crate::audio::AudioSpectrum;
use crate::device::{BragiDevice, Error};
use crate::effects::{
    AudioVis, BlendMode, Breathing, Comet, Effect, Gradient, KeyReactive, Layer, LayerStack,
    Layout, Load, PerKey, Pulse, Rainbow, Raindrops, Rgb, Ripple, ScreenAmbilight, Static,
    Thermal, Visor, Wave,
};
use crate::reactive::ReactiveState;
use crate::screen::ScreenSampler;
use crate::transport::Transport;
use crate::usb::{InputCallback, UsbTransport};

/// LEDs on the K100.
pub const LEDS: usize = 193;
/// Frame interval (~30 fps).
pub const FRAME: Duration = Duration::from_millis(33);
/// Consecutive failed frame writes before the device is considered lost.
const LOST_AFTER: u32 = 2;
/// Initial delay before retrying a lost device while an effect is requested.
const RETRY_INTERVAL: Duration = Duration::from_secs(1);
/// Upper bound for the reconnect backoff.
const MAX_RETRY_INTERVAL: Duration = Duration::from_secs(8);

const SPEED_MIN: f32 = 0.05;
const SPEED_MAX: f32 = 5.0;

pub const DEFAULT_RAINBOW_SPEED: f32 = 0.2;
pub const DEFAULT_BREATHING_SPEED: f32 = 0.5;
pub const DEFAULT_WAVE_SPEED: f32 = 0.5;
pub const DEFAULT_PULSE_SPEED: f32 = 0.8;
pub const DEFAULT_COMET_SPEED: f32 = 0.5;
pub const DEFAULT_VISOR_SPEED: f32 = 0.4;
pub const DEFAULT_RAINDROPS_SPEED: f32 = 0.8;
pub const DEFAULT_REACTIVE_SPEED: f32 = 2.0;
pub const DEFAULT_RIPPLE_SPEED: f32 = 1.5;
pub const DEFAULT_AUDIO_LOW: Rgb = [0x00, 0xe5, 0xff];
pub const DEFAULT_AUDIO_HIGH: Rgb = [0xff, 0x4d, 0x8d];

/// One layer in a composite [`EffectSpec`].
#[derive(Debug, Clone, PartialEq)]
pub struct LayerSpec {
    pub effect: EffectSpec,
    pub opacity: f32,
    pub blend: BlendMode,
    /// Optional list of key IDs (`"w"`) or zone tokens (`"@wasd"`, `"@edge"`).
    pub mask: Option<Vec<String>>,
}

/// What the user asked for, as a serializable-ish spec.
#[derive(Debug, Clone, PartialEq)]
pub enum EffectSpec {
    Off,
    Static(Rgb),
    Rainbow(f32),
    Breathing(Rgb, f32),
    Wave(Rgb, f32),
    Gradient(Rgb, Rgb),
    Pulse(Rgb, f32),
    Comet(Rgb, f32),
    Visor(Rgb, Rgb, f32),
    Raindrops(Rgb, f32),
    /// Base color, flash color, flash decay speed (1/s).
    Reactive(Rgb, Rgb, f32),
    /// Base color, ripple color, expansion speed.
    Ripple(Rgb, Rgb, f32),
    /// Low/high gradient colors for the PipeWire audio spectrum visualizer.
    Audio(Rgb, Rgb),
    /// Static per-key colors mapped by canonical key ID.
    PerKey(BTreeMap<String, Rgb>),
    Screen,
    Thermal,
    Load,
    /// Several effects composited with per-layer opacity (0..=1), blend mode, and optional mask.
    Composite(Vec<LayerSpec>),
}

fn format_speed(v: f32) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() {
        "0".to_string()
    } else {
        s.to_string()
    }
}

fn speed_suffix(speed: f32, default: f32) -> String {
    if (speed - default).abs() < 0.005 {
        String::new()
    } else {
        format!(":{}", format_speed(speed))
    }
}

fn parse_speed(raw: &str) -> Option<f32> {
    let v = raw.trim().parse::<f32>().ok()?;
    if !v.is_finite() || !(SPEED_MIN..=SPEED_MAX).contains(&v) {
        return None;
    }
    Some((v * 100.0).round() / 100.0)
}

/// Parse `#colour` or `#colour:<speed>` with a default speed when omitted.
fn parse_color_speed(rest: &str, default: f32) -> Option<(Rgb, f32)> {
    match rest.split_once(':') {
        None => Some((parse_hex(rest)?, default)),
        Some((hex, speed)) => Some((parse_hex(hex)?, parse_speed(speed)?)),
    }
}

impl EffectSpec {
    /// Parse an effect spec. Supported forms:
    ///
    /// `off`, `rainbow[:speed]`, `static:#rrggbb` (alias `solid`),
    /// `breathing:#rrggbb[:speed]`, `wave:#rrggbb[:speed]`,
    /// `gradient:#a-#b`, `pulse:#rrggbb[:speed]`, `comet:#rrggbb[:speed]`,
    /// `visor:#a-#b[:speed]`, `raindrops:#rrggbb[:speed]`,
    /// `reactive:#base-#flash[:speed]`, `ripple:#base-#flash[:speed]`,
    /// `audio[:#low-#high]`, `perkey:w=#ff0000;a=#00ff00`, `thermal`, `load`,
    /// or a comma-separated composite with optional `@percent`, `~blend`, and
    /// `|tok+tok` mask, e.g. `rainbow@100,static:#ff0000@100~add|@wasd`.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.contains(',') || s.contains('@') || s.contains('|') || s.contains('~') {
            let mut layers = Vec::new();
            for part in s.split(',') {
                let (head_blend, mask) = match part.split_once('|') {
                    Some((head, mask_raw)) => {
                        let tokens: Vec<String> = mask_raw
                            .split('+')
                            .map(|t| t.trim().to_ascii_lowercase())
                            .filter(|t| !t.is_empty())
                            .collect();
                        if tokens.is_empty() {
                            return None;
                        }
                        (head, Some(tokens))
                    }
                    None => (part, None),
                };
                let (head, blend) = match head_blend.split_once('~') {
                    Some((h, b)) => (h, BlendMode::parse(b)?),
                    None => (head_blend, BlendMode::Normal),
                };
                let (spec, opacity) = match head.split_once('@') {
                    Some((spec, pct)) => (spec, pct.parse::<f32>().ok()? / 100.0),
                    None => (head, 1.0),
                };
                let parsed = Self::parse(spec)?;
                layers.push(LayerSpec {
                    effect: parsed,
                    opacity: opacity.clamp(0.0, 1.0),
                    blend,
                    mask,
                });
            }
            if layers.is_empty() {
                return None;
            }
            return Some(Self::Composite(layers));
        }
        if let Some(rest) = s.strip_prefix("perkey:") {
            let mut map = BTreeMap::new();
            let rest = rest.trim();
            if !rest.is_empty() {
                for pair in rest.split(';') {
                    let pair = pair.trim();
                    if pair.is_empty() {
                        continue;
                    }
                    let (key, hex) = pair.split_once('=')?;
                    let key = key.trim().to_ascii_lowercase();
                    if key.is_empty() {
                        return None;
                    }
                    map.insert(key, parse_hex(hex.trim())?);
                }
            }
            return Some(Self::PerKey(map));
        }
        if s == "off" {
            return Some(Self::Off);
        }
        if s == "rainbow" {
            return Some(Self::Rainbow(DEFAULT_RAINBOW_SPEED));
        }
        if let Some(rest) = s.strip_prefix("rainbow:") {
            return Some(Self::Rainbow(parse_speed(rest)?));
        }
        if s == "screen" {
            return Some(Self::Screen);
        }
        if s == "thermal" {
            return Some(Self::Thermal);
        }
        if s == "load" {
            return Some(Self::Load);
        }
        if let Some(hex) = s
            .strip_prefix("static:")
            .or_else(|| s.strip_prefix("solid:"))
        {
            return Some(Self::Static(parse_hex(hex)?));
        }
        if let Some(rest) = s.strip_prefix("breathing:") {
            let (c, speed) = parse_color_speed(rest, DEFAULT_BREATHING_SPEED)?;
            return Some(Self::Breathing(c, speed));
        }
        if let Some(rest) = s.strip_prefix("wave:") {
            let (c, speed) = parse_color_speed(rest, DEFAULT_WAVE_SPEED)?;
            return Some(Self::Wave(c, speed));
        }
        if let Some(rest) = s.strip_prefix("pulse:") {
            let (c, speed) = parse_color_speed(rest, DEFAULT_PULSE_SPEED)?;
            return Some(Self::Pulse(c, speed));
        }
        if let Some(rest) = s.strip_prefix("comet:") {
            let (c, speed) = parse_color_speed(rest, DEFAULT_COMET_SPEED)?;
            return Some(Self::Comet(c, speed));
        }
        if let Some(rest) = s.strip_prefix("raindrops:") {
            let (c, speed) = parse_color_speed(rest, DEFAULT_RAINDROPS_SPEED)?;
            return Some(Self::Raindrops(c, speed));
        }
        if let Some(rest) = s.strip_prefix("gradient:") {
            let (from, to) = rest.split_once('-')?;
            return Some(Self::Gradient(parse_hex(from)?, parse_hex(to)?));
        }
        if let Some(rest) = s.strip_prefix("visor:") {
            let (from, to_speed) = rest.split_once('-')?;
            let (to, speed) = parse_color_speed(to_speed, DEFAULT_VISOR_SPEED)?;
            return Some(Self::Visor(parse_hex(from)?, to, speed));
        }
        if let Some(rest) = s.strip_prefix("reactive:") {
            let (base, flash_speed) = rest.split_once('-')?;
            let (flash, speed) = parse_color_speed(flash_speed, DEFAULT_REACTIVE_SPEED)?;
            return Some(Self::Reactive(parse_hex(base)?, flash, speed));
        }
        if let Some(rest) = s.strip_prefix("ripple:") {
            let (base, flash_speed) = rest.split_once('-')?;
            let (flash, speed) = parse_color_speed(flash_speed, DEFAULT_RIPPLE_SPEED)?;
            return Some(Self::Ripple(parse_hex(base)?, flash, speed));
        }
        if s == "audio" {
            return Some(Self::Audio(DEFAULT_AUDIO_LOW, DEFAULT_AUDIO_HIGH));
        }
        if let Some(rest) = s.strip_prefix("audio:") {
            let (low, high) = rest.split_once('-')?;
            return Some(Self::Audio(parse_hex(low)?, parse_hex(high)?));
        }
        None
    }

    pub fn name(&self) -> String {
        let hex = |c: &Rgb| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
        match self {
            Self::Off => "off".into(),
            Self::Static(c) => format!("static:{}", hex(c)),
            Self::Rainbow(s) => format!("rainbow{}", speed_suffix(*s, DEFAULT_RAINBOW_SPEED)),
            Self::Breathing(c, s) => format!(
                "breathing:{}{}",
                hex(c),
                speed_suffix(*s, DEFAULT_BREATHING_SPEED)
            ),
            Self::Wave(c, s) => format!("wave:{}{}", hex(c), speed_suffix(*s, DEFAULT_WAVE_SPEED)),
            Self::Gradient(a, b) => format!("gradient:{}-{}", hex(a), hex(b)),
            Self::Pulse(c, s) => {
                format!("pulse:{}{}", hex(c), speed_suffix(*s, DEFAULT_PULSE_SPEED))
            }
            Self::Comet(c, s) => {
                format!("comet:{}{}", hex(c), speed_suffix(*s, DEFAULT_COMET_SPEED))
            }
            Self::Visor(a, b, s) => format!(
                "visor:{}-{}{}",
                hex(a),
                hex(b),
                speed_suffix(*s, DEFAULT_VISOR_SPEED)
            ),
            Self::Raindrops(c, s) => format!(
                "raindrops:{}{}",
                hex(c),
                speed_suffix(*s, DEFAULT_RAINDROPS_SPEED)
            ),
            Self::Reactive(base, flash, s) => format!(
                "reactive:{}-{}{}",
                hex(base),
                hex(flash),
                speed_suffix(*s, DEFAULT_REACTIVE_SPEED)
            ),
            Self::Ripple(base, flash, s) => format!(
                "ripple:{}-{}{}",
                hex(base),
                hex(flash),
                speed_suffix(*s, DEFAULT_RIPPLE_SPEED)
            ),
            Self::Audio(low, high) => {
                if *low == DEFAULT_AUDIO_LOW && *high == DEFAULT_AUDIO_HIGH {
                    "audio".into()
                } else {
                    format!("audio:{}-{}", hex(low), hex(high))
                }
            }
            Self::PerKey(map) => {
                let pairs = map
                    .iter()
                    .map(|(k, c)| format!("{k}={}", hex(c)))
                    .collect::<Vec<_>>()
                    .join(";");
                format!("perkey:{pairs}")
            }
            Self::Screen => "screen".into(),
            Self::Thermal => "thermal".into(),
            Self::Load => "load".into(),
            Self::Composite(layers) => layers
                .iter()
                .map(|layer| {
                    let mut base = format!(
                        "{}@{}",
                        layer.effect.name(),
                        (layer.opacity * 100.0).round() as u32
                    );
                    if layer.blend != BlendMode::Normal {
                        base.push('~');
                        base.push_str(layer.blend.as_str());
                    }
                    match &layer.mask {
                        Some(tokens) if !tokens.is_empty() => {
                            format!("{base}|{}", tokens.join("+"))
                        }
                        _ => base,
                    }
                })
                .collect::<Vec<_>>()
                .join(","),
        }
    }
}

fn parse_hex(s: &str) -> Option<Rgb> {
    let s = s.strip_prefix('#').unwrap_or(s);
    if s.len() != 6 {
        return None;
    }
    Some([
        u8::from_str_radix(&s[0..2], 16).ok()?,
        u8::from_str_radix(&s[2..4], 16).ok()?,
        u8::from_str_radix(&s[4..6], 16).ok()?,
    ])
}

fn resolve_bool_mask(tokens: &[String], keymap: Option<&Keymap>, leds: usize) -> Vec<bool> {
    let mut mask = vec![false; leds];
    if let Some(km) = keymap {
        for idx in km.resolve_mask(tokens) {
            if idx < leds {
                mask[idx] = true;
            }
        }
    }
    mask
}

fn build_per_key(
    map: &BTreeMap<String, Rgb>,
    keymap: Option<&Keymap>,
    leds: usize,
) -> (Vec<Option<Rgb>>, Vec<bool>) {
    let mut colors = vec![None; leds];
    let mut mask = vec![false; leds];
    if let Some(km) = keymap {
        for (key, &rgb) in map {
            if let Some(idx) = km.led_for_key(key) {
                if idx < leds {
                    colors[idx] = Some(rgb);
                    mask[idx] = true;
                }
            }
        }
    }
    (colors, mask)
}

fn make(
    spec: &EffectSpec,
    reactive: &Arc<ReactiveState>,
    keymap: Option<&'static Keymap>,
    leds: usize,
) -> Option<Box<dyn Effect>> {
    match spec {
        EffectSpec::Off => None,
        EffectSpec::Static(c) => Some(Box::new(Static(*c))),
        EffectSpec::Rainbow(speed) => Some(Box::new(Rainbow { speed: *speed })),
        EffectSpec::Breathing(c, speed) => Some(Box::new(Breathing {
            color: *c,
            speed: *speed,
        })),
        EffectSpec::Wave(c, speed) => Some(Box::new(Wave {
            color: *c,
            speed: *speed,
            waves: 2.0,
        })),
        EffectSpec::Gradient(a, b) => Some(Box::new(Gradient { from: *a, to: *b })),
        EffectSpec::Pulse(c, speed) => Some(Box::new(Pulse {
            color: *c,
            speed: *speed,
        })),
        EffectSpec::Comet(c, speed) => Some(Box::new(Comet {
            color: *c,
            speed: *speed,
        })),
        EffectSpec::Visor(a, b, speed) => Some(Box::new(Visor {
            from: *a,
            to: *b,
            speed: *speed,
        })),
        EffectSpec::Raindrops(c, speed) => Some(Box::new(Raindrops::new(*c, *speed))),
        EffectSpec::Reactive(base, flash, speed) => {
            reactive.ensure_key_watcher();
            Some(Box::new(KeyReactive::new(
                *base,
                *flash,
                *speed,
                reactive.clone(),
                keymap,
            )))
        }
        EffectSpec::Ripple(base, flash, speed) => {
            reactive.ensure_key_watcher();
            Some(Box::new(Ripple::new(
                *base,
                *flash,
                *speed,
                reactive.clone(),
                keymap,
            )))
        }
        EffectSpec::Audio(low, high) => Some(Box::new(AudioVis::new(
            *low,
            *high,
            Arc::new(AudioSpectrum::start()),
        ))),
        EffectSpec::PerKey(map) => {
            let (colors, _) = build_per_key(map, keymap, leds);
            Some(Box::new(PerKey { colors }))
        }
        EffectSpec::Screen => Some(Box::new(ScreenAmbilight::new(Arc::new(
            ScreenSampler::start(),
        )))),
        EffectSpec::Thermal => Some(Box::new(Thermal::new())),
        EffectSpec::Load => Some(Box::new(Load::new())),
        EffectSpec::Composite(layers) => {
            let layers: Vec<Layer> = layers
                .iter()
                .filter_map(|layer| {
                    let effect = make(&layer.effect, reactive, keymap, leds)?;
                    let mask = match (&layer.mask, &layer.effect) {
                        (Some(tokens), _) => Some(resolve_bool_mask(tokens, keymap, leds)),
                        (None, EffectSpec::PerKey(map)) => {
                            let (_, m) = build_per_key(map, keymap, leds);
                            Some(m)
                        }
                        (None, _) => None,
                    };
                    Some(Layer {
                        effect,
                        opacity: layer.opacity,
                        blend: layer.blend,
                        mask,
                    })
                })
                .collect();
            if layers.is_empty() {
                None
            } else {
                Some(Box::new(LayerStack { layers }))
            }
        }
    }
}

/// Persisted startup state so the last look resumes automatically on boot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedState {
    pub effect: String,
    pub brightness_pct: u8,
}

fn state_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from(".config"));
    base.join("ckb-parity").join("state.json")
}

pub fn load_last_state() -> Option<SavedState> {
    let text = std::fs::read_to_string(state_path()).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn save_last_state(effect: &str, brightness_pct: u8) {
    let path = state_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(&SavedState {
        effect: effect.to_string(),
        brightness_pct: brightness_pct.min(100),
    }) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// Hardware status indicator LEDs overlaid on top of any active software effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Indicators {
    pub win_lock: bool,
    pub wheel_color: Rgb,
    pub show_wheel: bool,
}

impl Default for Indicators {
    fn default() -> Self {
        Self {
            win_lock: false,
            wheel_color: [0, 210, 255],
            show_wheel: true,
        }
    }
}

/// Apply Win-Lock (`LED 114`) and Control Wheel ring (`LEDs 182..=189`) overlays.
pub fn apply_indicators(colors: &mut [Rgb], ind: Indicators, has_k100_layout: bool) {
    if !has_k100_layout {
        return;
    }
    if ind.win_lock && colors.len() > 114 {
        colors[114] = [255, 25, 25];
    }
    if ind.show_wheel && colors.len() > 189 {
        for led in &mut colors[182..=189] {
            *led = ind.wheel_color;
        }
    }
}

/// Commands accepted by the worker thread.
pub enum Command {
    /// Apply an effect; the ack reports whether it took effect.
    Set(EffectSpec, Option<mpsc::Sender<Result<(), String>>>),
    /// Set brightness percentage (`0..=100`).
    BrightnessPercent(u8, Option<mpsc::Sender<Result<(), String>>>),
    /// Force the next render frame to be pushed (e.g. after indicator change).
    Invalidate,
    /// Get (None) or set (Some index 1..=4) the Bragi polling-rate index.
    PollRate(Option<u8>, mpsc::Sender<Result<u8, String>>),
    /// Read `(app version, bootloader version, poll-rate index)`.
    Identity(mpsc::Sender<Result<(u32, u32, u8), String>>),
    /// Read `(battery_percent, battery_status)` for wireless devices.
    Battery(mpsc::Sender<Result<(u8, u8), String>>),
    /// Get (None) or set (Some bool) mouse angle snapping.
    AngleSnap(Option<bool>, mpsc::Sender<Result<bool, String>>),
    Shutdown,
}

/// Map a legacy 0-3 brightness level to a percentage.
pub fn level_to_percent(level: u8) -> u8 {
    match level {
        0 => 0,
        1 => 33,
        2 => 67,
        _ => 100,
    }
}

/// Map a brightness percentage (`0..=100`) to a legacy 0-3 level.
pub fn percent_to_level(pct: u8) -> u8 {
    match pct {
        0 => 0,
        1..=49 => 1,
        50..=83 => 2,
        _ => 3,
    }
}

/// Control handle for a running engine.
#[derive(Clone)]
pub struct EngineHandle {
    tx: mpsc::Sender<Command>,
    current: Arc<Mutex<String>>,
    brightness_pct: Arc<Mutex<u8>>,
    indicators: Arc<Mutex<Indicators>>,
    worker: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl EngineHandle {
    pub fn set(&self, spec: EffectSpec) -> Result<(), String> {
        self.call(|ack| Command::Set(spec, Some(ack)))
    }

    pub fn set_indicators(&self, ind: Indicators) {
        if let Ok(mut guard) = self.indicators.lock() {
            if *guard == ind {
                return;
            }
            *guard = ind;
        }
        let _ = self.tx.send(Command::Invalidate);
    }

    pub fn brightness(&self, level: u8) -> Result<(), String> {
        if level > 3 {
            return Err(format!("brightness {level} out of range (0-3)"));
        }
        self.brightness_percent(level_to_percent(level))
    }

    pub fn brightness_percent(&self, pct: u8) -> Result<(), String> {
        if pct > 100 {
            return Err(format!("brightness {pct}% out of range (0-100)"));
        }
        self.call(|ack| Command::BrightnessPercent(pct, Some(ack)))
    }

    /// Queue a non-blocking, coalesced brightness update (used by the Control
    /// Wheel and hardware buttons so rapid ticks never stall USB or `EP 0x83`).
    pub fn set_brightness_percent_async(&self, pct: u8) {
        let pct = pct.min(100);
        if let Ok(mut b) = self.brightness_pct.lock() {
            *b = pct;
        }
        let _ = self.tx.send(Command::BrightnessPercent(pct, None));
    }

    pub fn current_brightness(&self) -> u8 {
        percent_to_level(self.current_brightness_percent())
    }

    pub fn current_brightness_percent(&self) -> u8 {
        self.brightness_pct.lock().map(|b| *b).unwrap_or(100)
    }

    /// Read the device's polling-rate index (1 = 125 Hz ... 4 = 1000 Hz).
    pub fn poll_rate(&self) -> Result<u8, String> {
        self.call(|ack| Command::PollRate(None, ack))
    }

    /// Set the device's polling-rate index (1 = 125 Hz ... 4 = 1000 Hz, 5 = 2000 Hz, 6 = 4000 Hz, 7 = 8000 Hz).
    pub fn set_poll_rate(&self, index: u8) -> Result<u8, String> {
        if !(1..=7).contains(&index) {
            return Err(format!("poll rate index {index} out of range (1-7)"));
        }
        self.call(|ack| Command::PollRate(Some(index), ack))
    }

    /// Read `(app version, bootloader version, poll-rate index)`.
    pub fn identity(&self) -> Result<(u32, u32, u8), String> {
        self.call(Command::Identity)
    }

    /// Read `(battery_percent, battery_status)`. Returns `(0, 0)` on wired devices.
    pub fn battery(&self) -> Result<(u8, u8), String> {
        self.call(Command::Battery)
    }

    /// Set mouse angle snapping (`bragi::property::ANGLE_SNAP`).
    pub fn set_angle_snap(&self, enabled: bool) -> Result<bool, String> {
        self.call(|ack| Command::AngleSnap(Some(enabled), ack))
    }

    /// Send a command and wait until the worker has applied it, so callers
    /// never observe a stale state.
    fn call<R: Send + 'static>(
        &self,
        make: impl FnOnce(mpsc::Sender<Result<R, String>>) -> Command,
    ) -> Result<R, String> {
        let (ack_tx, ack_rx) = mpsc::channel();
        self.tx
            .send(make(ack_tx))
            .map_err(|_| "engine stopped".to_string())?;
        match ack_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(result) => result,
            Err(_) => Err("engine did not respond in time".to_string()),
        }
    }

    pub fn current(&self) -> String {
        self.current.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Ask the worker to restore hardware mode and wait until it has.
    pub fn shutdown(&self) {
        let _ = self.tx.send(Command::Shutdown);
        let worker = self.worker.lock().ok().and_then(|mut w| w.take());
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    }
}

/// An open device plus the state needed to hand it back untouched.
struct Session<T: Transport> {
    dev: BragiDevice<T>,
    alt: bool,
    previous_mode: u16,
    /// Fine-grained brightness (0-1000) if the device supports it, otherwise
    /// coarse (0-3). Matches ckb-next's probing order.
    brightness_fine: bool,
    previous_brightness: Option<u16>,
}

/// Detect which brightness property the device supports.
fn probe_brightness_mode<T: Transport>(dev: &mut BragiDevice<T>) -> Result<bool, Error> {
    match dev.get(bragi::property::BRIGHTNESS) {
        Ok(_) => Ok(true),
        Err(Error::Device(_)) => {
            // Coarse devices report the fine property as unsupported.
            dev.get(bragi::property::BRIGHTNESS_COARSE)?;
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// Map a `0..=100` percentage onto the device-native brightness value.
fn brightness_value_pct(fine: bool, pct: u8) -> u16 {
    if fine {
        u16::from(pct.min(100)) * 10
    } else {
        u16::from(percent_to_level(pct))
    }
}

fn brightness_property(fine: bool) -> u8 {
    if fine {
        bragi::property::BRIGHTNESS
    } else {
        bragi::property::BRIGHTNESS_COARSE
    }
}

fn set_brightness_pct<T: Transport>(
    dev: &mut BragiDevice<T>,
    fine: bool,
    pct: u8,
) -> Result<(), Error> {
    dev.set(brightness_property(fine), brightness_value_pct(fine, pct))
}

/// Switch the device to software lighting and open the lighting handle.
///
/// `restore_mode` overrides the mode read from the device: when re-attaching
/// after a reset the device is already in software mode, so we must still
/// remember the mode it had before we ever touched it.
fn attach<T: Transport>(
    mut dev: BragiDevice<T>,
    restore_mode: Option<u16>,
) -> Result<Session<T>, Error> {
    let previous_mode = match restore_mode {
        Some(mode) => mode,
        None => dev.get(bragi::property::MODE)? as u16,
    };
    dev.set(bragi::property::MODE, bragi::mode::SOFTWARE)?;

    let brightness_fine = match probe_brightness_mode(&mut dev) {
        Ok(fine) => fine,
        Err(e) => {
            let _ = dev.set(bragi::property::MODE, previous_mode);
            return Err(e);
        }
    };
    let previous_brightness = dev
        .get(brightness_property(brightness_fine))
        .ok()
        .map(|b| b as u16);
    // Keep the user's brightness; only turn the lights on if they were off.
    if previous_brightness == Some(0) {
        let _ = set_brightness_pct(&mut dev, brightness_fine, 100);
    }

    let alt = match dev.open_handle(bragi::handle::LIGHTING, bragi::resource::LIGHTING) {
        Ok(()) => false,
        Err(Error::Device(DeviceError(0x01))) | Err(Error::Device(DeviceError(0x06))) => {
            if let Err(e) = dev.open_handle(bragi::handle::LIGHTING, bragi::resource::ALT_LIGHTING)
            {
                let _ = dev.set(bragi::property::MODE, previous_mode);
                return Err(e);
            }
            let _ = dev.open_handle(
                bragi::handle::SECOND_LIGHTING,
                bragi::resource::LIGHTING_EXTRA,
            );
            true
        }
        Err(e) => {
            let _ = dev.set(bragi::property::MODE, previous_mode);
            return Err(e);
        }
    };
    println!(
        "engine: attached (mode {previous_mode} -> software, alt: {alt}, brightness: {})",
        if brightness_fine { "fine" } else { "coarse" }
    );
    Ok(Session {
        dev,
        alt,
        previous_mode,
        brightness_fine,
        previous_brightness,
    })
}

/// Hand the device back: close handles, restore brightness and mode.
fn detach<T: Transport>(session: &mut Session<T>) {
    let _ = session.dev.close_handle(bragi::handle::SECOND_LIGHTING);
    let _ = session.dev.close_handle(bragi::handle::LIGHTING);
    if let Some(b) = session.previous_brightness {
        let _ = session
            .dev
            .set(brightness_property(session.brightness_fine), b);
    }
    let restored = session
        .dev
        .set(bragi::property::MODE, session.previous_mode);
    println!(
        "engine: detached, mode restored to {} ({restored:?})",
        session.previous_mode
    );
}

struct Worker<T: Transport, F: FnMut() -> Result<BragiDevice<T>, Error>> {
    open: F,
    session: Option<Session<T>>,
    restore_mode: Option<u16>,
    effect: Option<Box<dyn Effect>>,
    last_frame: Option<Vec<u8>>,
    current: Arc<Mutex<String>>,
    brightness_pct: Arc<Mutex<u8>>,
    pending_brightness: Option<u8>,
    last_brightness_write: Instant,
    indicators: Arc<Mutex<Indicators>>,
    reactive: Arc<ReactiveState>,
    keymap: Option<&'static Keymap>,
    layout: Layout,
    leds: usize,
    start: Instant,
    errors: u32,
    next_retry: Instant,
    retry_delay: Duration,
    retry_logs: u32,
}

impl<T: Transport, F: FnMut() -> Result<BragiDevice<T>, Error>> Worker<T, F> {
    /// Apply a requested effect. `off` detaches and returns lighting to
    /// hardware; anything else opens the device and attaches lazily.
    fn apply_set(&mut self, spec: EffectSpec) -> Result<(), String> {
        if spec == EffectSpec::Off {
            if let Some(mut s) = self.session.take() {
                detach(&mut s);
            }
            self.restore_mode = None;
            self.effect = None;
        } else {
            if self.session.is_none() {
                let dev = (self.open)().map_err(|e| format!("open device: {e}"))?;
                match attach(dev, self.restore_mode) {
                    Ok(s) => {
                        if let Some(hw_b) = s.previous_brightness {
                            let pct = if s.brightness_fine {
                                (hw_b / 10).min(100) as u8
                            } else {
                                level_to_percent(hw_b as u8)
                            };
                            if let Ok(mut b) = self.brightness_pct.lock() {
                                *b = pct;
                            }
                        }
                        self.restore_mode.get_or_insert(s.previous_mode);
                        self.session = Some(s);
                    }
                    Err(e) => {
                        eprintln!("engine: cannot attach: {e:?}");
                        return Err(format!("{e}"));
                    }
                }
            }
            self.effect = make(&spec, &self.reactive, self.keymap, self.leds);
        }
        // Force the next render to be written to the device.
        self.last_frame = None;
        if let Ok(mut c) = self.current.lock() {
            *c = spec.name();
        }
        Ok(())
    }

    /// Set brightness percentage (`0..=100`) on the active session, or
    /// directly on the hardware when no effect is running (without switching modes).
    fn apply_brightness_pct(&mut self, pct: u8) -> Result<(), String> {
        let pct = pct.min(100);
        let result = if let Some(s) = self.session.as_mut() {
            set_brightness_pct(&mut s.dev, s.brightness_fine, pct)
        } else {
            match (self.open)() {
                Ok(mut dev) => match probe_brightness_mode(&mut dev) {
                    Ok(fine) => set_brightness_pct(&mut dev, fine, pct),
                    Err(e) => Err(e),
                },
                Err(e) => return Err(format!("open device: {e}")),
            }
        };
        result.map_err(|e| format!("{e}"))?;
        if let Ok(mut b) = self.brightness_pct.lock() {
            *b = pct;
        }
        Ok(())
    }

    /// Read (None) or set (Some index) the polling-rate index.
    fn apply_poll_rate(&mut self, index: Option<u8>) -> Result<u8, String> {
        if let Some(i) = index {
            if !(1..=7).contains(&i) {
                return Err(format!("poll rate index {i} out of range (1-7)"));
            }
        }
        if let Some(s) = self.session.as_mut() {
            match index {
                Some(i) => s
                    .dev
                    .set(bragi::property::POLLRATE, u16::from(i))
                    .map_err(|e| format!("{e}"))?,
                None => {
                    return s
                        .dev
                        .get(bragi::property::POLLRATE)
                        .map(|v| v as u8)
                        .map_err(|e| format!("{e}"));
                }
            }
            return Ok(index.unwrap_or_default());
        }
        let mut dev = (self.open)().map_err(|e| format!("open device: {e}"))?;
        match index {
            Some(i) => {
                dev.set(bragi::property::POLLRATE, u16::from(i))
                    .map_err(|e| format!("{e}"))?;
                Ok(i)
            }
            None => dev
                .get(bragi::property::POLLRATE)
                .map(|v| v as u8)
                .map_err(|e| format!("{e}")),
        }
    }

    /// Read `(app version, bootloader version, poll-rate index)`.
    fn apply_identity(&mut self) -> Result<(u32, u32, u8), String> {
        if let Some(s) = self.session.as_mut() {
            let app = s
                .dev
                .get(bragi::property::APP_VER)
                .map_err(|e| format!("{e}"))?;
            let bld = s
                .dev
                .get(bragi::property::BLD_VER)
                .map_err(|e| format!("{e}"))?;
            let rate = s
                .dev
                .get(bragi::property::POLLRATE)
                .map_err(|e| format!("{e}"))? as u8;
            return Ok((app, bld, rate));
        }
        let mut dev = (self.open)().map_err(|e| format!("open device: {e}"))?;
        let app = dev
            .get(bragi::property::APP_VER)
            .map_err(|e| format!("{e}"))?;
        let bld = dev
            .get(bragi::property::BLD_VER)
            .map_err(|e| format!("{e}"))?;
        let rate = dev
            .get(bragi::property::POLLRATE)
            .map_err(|e| format!("{e}"))? as u8;
        Ok((app, bld, rate))
    }

    fn apply_battery(&mut self) -> Result<(u8, u8), String> {
        let read = |dev: &mut BragiDevice<T>| -> Result<(u8, u8), String> {
            let level = dev
                .get(bragi::property::BATTERY_LEVEL)
                .map(|v| (v / 10).min(100) as u8)
                .unwrap_or(0);
            let status = dev
                .get(bragi::property::BATTERY_STATUS)
                .map(|v| v as u8)
                .unwrap_or(0);
            Ok((level, status))
        };
        if let Some(s) = self.session.as_mut() {
            read(&mut s.dev)
        } else {
            let mut dev = (self.open)().map_err(|e| format!("open device: {e}"))?;
            read(&mut dev)
        }
    }

    fn apply_angle_snap(&mut self, value: Option<bool>) -> Result<bool, String> {
        let run = |dev: &mut BragiDevice<T>| -> Result<bool, String> {
            match value {
                Some(on) => {
                    dev.set(bragi::property::ANGLE_SNAP, u16::from(on))
                        .map_err(|e| format!("{e}"))?;
                    Ok(on)
                }
                None => dev
                    .get(bragi::property::ANGLE_SNAP)
                    .map(|v| v != 0)
                    .map_err(|e| format!("{e}")),
            }
        };
        if let Some(s) = self.session.as_mut() {
            run(&mut s.dev)
        } else {
            let mut dev = (self.open)().map_err(|e| format!("open device: {e}"))?;
            run(&mut dev)
        }
    }

    /// Handle one command; returns false when the worker should stop.
    fn handle_command(&mut self, cmd: Command) -> bool {
        match cmd {
            Command::Set(spec, ack) => {
                let result = self.apply_set(spec);
                if let Some(ack) = ack {
                    let _ = ack.send(result);
                }
                true
            }
            Command::BrightnessPercent(pct, ack) => {
                if let Some(ack) = ack {
                    self.pending_brightness = None;
                    let result = self.apply_brightness_pct(pct);
                    self.last_brightness_write = Instant::now();
                    let _ = ack.send(result);
                } else {
                    self.pending_brightness = Some(pct.min(100));
                }
                true
            }
            Command::Invalidate => {
                self.last_frame = None;
                true
            }
            Command::PollRate(index, ack) => {
                let _ = ack.send(self.apply_poll_rate(index));
                true
            }
            Command::Identity(ack) => {
                let _ = ack.send(self.apply_identity());
                true
            }
            Command::Battery(ack) => {
                let _ = ack.send(self.apply_battery());
                true
            }
            Command::AngleSnap(value, ack) => {
                let _ = ack.send(self.apply_angle_snap(value));
                true
            }
            Command::Shutdown => false,
        }
    }

    fn run(mut self, rx: mpsc::Receiver<Command>) {
        'outer: loop {
            // Drain pending commands.
            loop {
                match rx.try_recv() {
                    Ok(cmd) => {
                        if !self.handle_command(cmd) {
                            break 'outer;
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => break 'outer,
                }
            }

            // An effect is wanted but the device is detached (lost, reset, or
            // replugged): keep retrying until it answers again.
            if self.effect.is_some() && self.session.is_none() {
                if Instant::now() >= self.next_retry {
                    match (self.open)().and_then(|dev| attach(dev, self.restore_mode)) {
                        Ok(s) => {
                            println!("engine: re-attached to device");
                            self.restore_mode.get_or_insert(s.previous_mode);
                            self.session = Some(s);
                            self.last_frame = None;
                            self.errors = 0;
                            self.retry_delay = RETRY_INTERVAL;
                            self.retry_logs = 0;
                        }
                        Err(e) => {
                            if self.retry_logs == 0 || self.retry_logs.is_multiple_of(10) {
                                eprintln!("engine: device unavailable, retrying: {e:?}");
                            }
                            self.retry_logs += 1;
                            // Back off so a frozen/unplugged keyboard is not
                            // hammered; keep retrying while an effect is wanted.
                            self.next_retry = Instant::now() + self.retry_delay;
                            self.retry_delay = (self.retry_delay * 2).min(MAX_RETRY_INTERVAL);
                        }
                    }
                }
                if self.session.is_none() {
                    let wait = self.next_retry.saturating_duration_since(Instant::now());
                    match rx.recv_timeout(wait.min(Duration::from_millis(100))) {
                        Ok(cmd) => {
                            if !self.handle_command(cmd) {
                                break 'outer;
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break 'outer,
                    }
                    continue;
                }
            }

            if let Some(pct) = self.pending_brightness {
                if self.last_brightness_write.elapsed() >= Duration::from_millis(60) {
                    self.pending_brightness = None;
                    let _ = self.apply_brightness_pct(pct);
                    self.last_brightness_write = Instant::now();
                }
            }

            if self.session.is_some() && self.effect.is_some() {
                let t = self.start.elapsed().as_secs_f32();
                let payload = match (self.session.as_ref(), self.effect.as_mut()) {
                    (Some(s), Some(fx)) => {
                        let mut colors = fx.render(t, self.leds, &self.layout);
                        let ind = self.indicators.lock().map(|g| *g).unwrap_or_default();
                        apply_indicators(&mut colors, ind, self.keymap.is_some());
                        Some(if s.alt {
                            bragi::lighting_payload_alt_headed(&colors)
                        } else {
                            bragi::lighting_payload(&colors)
                        })
                    }
                    _ => None,
                };

                if let (Some(payload), Some(s)) = (payload, self.session.as_mut()) {
                    // Only send when the frame changed (upstream ckb-next does
                    // the same); avoids needless USB traffic and power draw.
                    if self.last_frame.as_deref() != Some(payload.as_slice()) {
                        match s.dev.write(bragi::handle::LIGHTING, &payload) {
                            Ok(()) => {
                                self.last_frame = Some(payload);
                                self.errors = 0;
                            }
                            Err(e) => {
                                self.errors += 1;
                                if self.errors == 1 || self.errors.is_multiple_of(30) {
                                    eprintln!(
                                        "engine: frame write failed ({}): {e:?}",
                                        self.errors
                                    );
                                }
                                if self.errors >= LOST_AFTER {
                                    eprintln!(
                                        "engine: device lost; resetting USB and keeping effect"
                                    );
                                    match s.dev.transport_mut().reset() {
                                        Ok(()) => println!("engine: USB reset issued"),
                                        Err(re) => eprintln!("engine: USB reset failed: {re}"),
                                    }
                                    self.session = None;
                                    self.last_frame = None;
                                    self.errors = 0;
                                    self.retry_delay = RETRY_INTERVAL;
                                    // Give the kernel a moment to re-enumerate.
                                    self.next_retry = Instant::now() + Duration::from_millis(500);
                                }
                            }
                        }
                    }
                }
                std::thread::sleep(FRAME);
            } else {
                match rx.recv() {
                    Ok(cmd) => {
                        if !self.handle_command(cmd) {
                            break 'outer;
                        }
                    }
                    Err(_) => break 'outer,
                }
            }
        }

        if let Some(mut s) = self.session.take() {
            detach(&mut s);
        }
    }
}

/// Spawn the engine for a real USB Bragi device.
///
/// The device is opened only when an effect is applied and released when
/// lighting returns to hardware, so an idle daemon never holds the interface
/// and survives replugs/suspend.
pub fn spawn(vid: u16, pid: u16) -> EngineHandle {
    spawn_with_input(vid, pid, None)
}

/// Spawn the engine with an optional callback receiving raw auxiliary HID
/// packets (key bitfields & dial rotation) whenever software mode is active.
pub fn spawn_with_input(
    vid: u16,
    pid: u16,
    on_input: Option<InputCallback>,
) -> EngineHandle {
    let leds = ckb_devices::find(vid, pid)
        .map(|e| e.leds as usize)
        .filter(|&n| n > 0)
        .unwrap_or(LEDS);
    spawn_device(vid, pid, leds, on_input)
}

pub fn spawn_device(
    vid: u16,
    pid: u16,
    leds: usize,
    on_input: Option<InputCallback>,
) -> EngineHandle {
    let keymap = ckb_devices::keymap_for(vid, pid);
    spawn_with(keymap, leds, move || {
        let transport =
            UsbTransport::open_with_input(vid, pid, on_input.clone()).map_err(Error::Transport)?;
        Ok(BragiDevice::new(transport))
    })
}

fn spawn_with<T, F>(keymap: Option<&'static Keymap>, leds: usize, open: F) -> EngineHandle
where
    T: Transport + Send + 'static,
    F: FnMut() -> Result<BragiDevice<T>, Error> + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    let current = Arc::new(Mutex::new("off".to_string()));
    let brightness_pct = Arc::new(Mutex::new(100u8));
    let indicators = Arc::new(Mutex::new(Indicators::default()));
    let layout = keymap.map(Layout::from_keymap).unwrap_or_default();
    let worker = Worker {
        open,
        session: None,
        restore_mode: None,
        effect: None,
        last_frame: None,
        current: current.clone(),
        brightness_pct: brightness_pct.clone(),
        pending_brightness: None,
        last_brightness_write: Instant::now() - Duration::from_secs(1),
        indicators: indicators.clone(),
        reactive: Arc::new(ReactiveState::new()),
        keymap,
        layout,
        leds: leds.max(1),
        start: Instant::now(),
        errors: 0,
        next_retry: Instant::now(),
        retry_delay: RETRY_INTERVAL,
        retry_logs: 0,
    };
    let handle = std::thread::spawn(move || worker.run(rx));
    EngineHandle {
        tx,
        current,
        brightness_pct,
        indicators,
        worker: Arc::new(Mutex::new(Some(handle))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::{FakeTransport, TransportError};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Transport handle sharing one scripted backend so tests can inspect
    /// what was sent and count how often the device was opened. An optional
    /// send budget simulates a device that stops answering.
    struct ScriptTransport {
        shared: Arc<Mutex<FakeTransport>>,
        send_budget: Option<Arc<AtomicUsize>>,
    }

    impl Transport for ScriptTransport {
        fn send(&mut self, packet: &[u8]) -> Result<(), TransportError> {
            if let Some(budget) = &self.send_budget {
                let left = budget.load(Ordering::SeqCst);
                if left == 0 {
                    return Err(TransportError("device gone".into()));
                }
                budget.fetch_sub(1, Ordering::SeqCst);
            }
            self.shared.lock().unwrap().send(packet)
        }

        fn recv(&mut self, len: usize) -> Result<Vec<u8>, TransportError> {
            self.shared.lock().unwrap().recv(len)
        }
    }

    fn fake_engine() -> (EngineHandle, Arc<Mutex<FakeTransport>>, Arc<AtomicUsize>) {
        let shared = Arc::new(Mutex::new(FakeTransport::default()));
        let opens = Arc::new(AtomicUsize::new(0));
        let shared2 = shared.clone();
        let opens2 = opens.clone();
        let engine = spawn_with(None, LEDS, move || {
            opens2.fetch_add(1, Ordering::SeqCst);
            Ok(BragiDevice::new(ScriptTransport {
                shared: shared2.clone(),
                send_budget: None,
            }))
        });
        (engine, shared, opens)
    }

    #[test]
    fn parse_effects() {
        assert_eq!(EffectSpec::parse("off"), Some(EffectSpec::Off));
        assert_eq!(
            EffectSpec::parse("rainbow"),
            Some(EffectSpec::Rainbow(DEFAULT_RAINBOW_SPEED))
        );
        assert_eq!(
            EffectSpec::parse("rainbow:0.35"),
            Some(EffectSpec::Rainbow(0.35))
        );
        assert_eq!(
            EffectSpec::parse("static:#ff0080"),
            Some(EffectSpec::Static([0xff, 0x00, 0x80]))
        );
        assert_eq!(
            EffectSpec::parse("solid:ff0080"),
            Some(EffectSpec::Static([0xff, 0x00, 0x80]))
        );
        assert_eq!(
            EffectSpec::parse("breathing:102030"),
            Some(EffectSpec::Breathing([0x10, 0x20, 0x30], 0.5))
        );
        assert_eq!(
            EffectSpec::parse("wave:#00ff88:1.2"),
            Some(EffectSpec::Wave([0x00, 0xff, 0x88], 1.2))
        );
        assert_eq!(
            EffectSpec::parse("pulse:#ffffff:2"),
            Some(EffectSpec::Pulse([0xff, 0xff, 0xff], 2.0))
        );
        assert_eq!(
            EffectSpec::parse("comet:#ff8800"),
            Some(EffectSpec::Comet([0xff, 0x88, 0x00], 0.5))
        );
        assert_eq!(
            EffectSpec::parse("visor:#ff0000-#0000ff"),
            Some(EffectSpec::Visor([0xff, 0, 0], [0, 0, 0xff], 0.4))
        );
        assert_eq!(
            EffectSpec::parse("raindrops:#22ccff:1.5"),
            Some(EffectSpec::Raindrops([0x22, 0xcc, 0xff], 1.5))
        );
        assert_eq!(
            EffectSpec::parse("reactive:#111111-#4f8cff"),
            Some(EffectSpec::Reactive([0x11; 3], [0x4f, 0x8c, 0xff], 2.0))
        );
        assert_eq!(EffectSpec::parse("thermal"), Some(EffectSpec::Thermal));
        assert_eq!(EffectSpec::parse("load"), Some(EffectSpec::Load));
        assert_eq!(EffectSpec::parse("nope"), None);
        assert_eq!(EffectSpec::parse("static:#zzzzzz"), None);
        assert_eq!(EffectSpec::parse("rainbow:0"), None);
        assert_eq!(EffectSpec::parse("rainbow:99"), None);
    }

    #[test]
    fn names_round_trip() {
        for s in [
            "off",
            "rainbow",
            "rainbow:0.35",
            "static:#010203",
            "breathing:#a0b0c0",
            "breathing:#a0b0c0:1.25",
            "wave:#112233",
            "wave:#112233:0.75",
            "gradient:#000000-#ffffff",
            "pulse:#ff8800",
            "comet:#00ffaa:0.9",
            "visor:#ff0000-#0000ff",
            "visor:#ff0000-#0000ff:1.5",
            "raindrops:#22ccff",
            "reactive:#101010-#ff0055",
            "reactive:#101010-#ff0055:3",
            "thermal",
            "load",
            "rainbow@60,breathing:#ff0000@40",
        ] {
            let parsed = EffectSpec::parse(s).unwrap_or_else(|| panic!("parse {s}"));
            assert_eq!(parsed.name(), s, "round trip {s}");
        }
    }

    #[test]
    fn composite_parses_as_layers() {
        let spec = EffectSpec::parse("rainbow@60,static:#ff0000@40").unwrap();
        match &spec {
            EffectSpec::Composite(layers) => {
                assert_eq!(layers.len(), 2);
                assert_eq!(layers[0].effect, EffectSpec::Rainbow(DEFAULT_RAINBOW_SPEED));
                assert_eq!(layers[0].opacity, 0.6);
                assert_eq!(layers[0].mask, None);
                assert_eq!(layers[1].effect, EffectSpec::Static([0xff, 0x00, 0x00]));
                assert_eq!(layers[1].opacity, 0.4);
                assert_eq!(layers[1].mask, None);
            }
            other => panic!("expected composite, got {other:?}"),
        }
        assert_eq!(spec.name(), "rainbow@60,static:#ff0000@40");
    }

    #[test]
    fn perkey_and_masked_layers_round_trip_and_render() {
        let pk = EffectSpec::parse("perkey:w=#ff0000;a=#00ff00").unwrap();
        assert_eq!(pk.name(), "perkey:a=#00ff00;w=#ff0000");
        assert_eq!(EffectSpec::parse("perkey:").unwrap().name(), "perkey:");

        let km = Keymap::by_name("k100").unwrap();
        let layout = Layout::from_keymap(km);
        let reactive = Arc::new(ReactiveState::new());
        let mut fx = make(&pk, &reactive, Some(km), LEDS).unwrap();
        let frame = fx.render(0.0, LEDS, &layout);
        assert_eq!(frame[26], [0xff, 0x00, 0x00]); // W
        assert_eq!(frame[4], [0x00, 0xff, 0x00]); // A
        assert_eq!(frame[88], [0, 0, 0]); // numenter

        let masked = EffectSpec::parse("static:#0000ff@100,static:#ff0000@100~add|@wasd").unwrap();
        assert_eq!(
            masked.name(),
            "static:#0000ff@100,static:#ff0000@100~add|@wasd"
        );
        let mut mfx = make(&masked, &reactive, Some(km), LEDS).unwrap();
        let mframe = mfx.render(0.0, LEDS, &layout);
        assert_eq!(mframe[26], [0xff, 0x00, 0xff]); // W adds red to blue
        assert_eq!(mframe[88], [0x00, 0x00, 0xff]); // numenter keeps base layer

        assert_eq!(
            EffectSpec::parse("ripple:#101010-#ffffff").unwrap().name(),
            "ripple:#101010-#ffffff"
        );
        assert_eq!(EffectSpec::parse("audio").unwrap().name(), "audio");
        assert_eq!(
            EffectSpec::parse("audio:#112233-#445566").unwrap().name(),
            "audio:#112233-#445566"
        );
    }

    #[test]
    fn engine_renders_and_stops() {
        let (engine, shared, opens) = fake_engine();
        engine
            .set(EffectSpec::Rainbow(DEFAULT_RAINBOW_SPEED))
            .unwrap();
        std::thread::sleep(Duration::from_millis(100));
        engine.shutdown();

        assert_eq!(engine.current(), "rainbow");
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        assert!(!shared.lock().unwrap().sent.is_empty());
    }

    #[test]
    fn engine_is_lazy_until_first_effect() {
        let (engine, shared, opens) = fake_engine();
        engine.shutdown();
        assert_eq!(opens.load(Ordering::SeqCst), 0);
        assert!(
            shared.lock().unwrap().sent.is_empty(),
            "no device may be opened or written before an effect is requested"
        );
    }

    #[test]
    fn off_detaches_and_restores_mode() {
        let (engine, shared, _) = fake_engine();
        engine.set(EffectSpec::Static([1, 2, 3])).unwrap();
        engine.set(EffectSpec::Off).unwrap();
        engine.shutdown();

        let sent = &shared.lock().unwrap().sent;
        let last = sent.last().expect("packets were sent");
        assert_eq!(last[1], bragi::command::SET);
        assert_eq!(last[2], bragi::property::MODE);
    }

    #[test]
    fn reattaches_after_off() {
        let (engine, _shared, opens) = fake_engine();
        engine
            .set(EffectSpec::Rainbow(DEFAULT_RAINBOW_SPEED))
            .unwrap();
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        engine.set(EffectSpec::Off).unwrap();
        engine.set(EffectSpec::Static([1, 2, 3])).unwrap();
        assert_eq!(opens.load(Ordering::SeqCst), 2);
        engine.shutdown();
    }

    #[test]
    fn brightness_without_effect_does_not_switch_mode() {
        let (engine, shared, opens) = fake_engine();
        engine.brightness(2).unwrap();
        {
            let sent = &shared.lock().unwrap().sent;
            assert_eq!(opens.load(Ordering::SeqCst), 1);
            // The scripted device acknowledges fine brightness (0x02), so the
            // probe plus one SET should be all that is sent.
            assert_eq!(sent.len(), 2);
            assert_eq!(sent[1][1], bragi::command::SET);
            assert_eq!(sent[1][2], bragi::property::BRIGHTNESS);
            assert_eq!(sent[1][3], 0);
            assert_eq!(u16::from_le_bytes([sent[1][4], sent[1][5]]), 670);
        }
        assert_eq!(engine.current(), "off");
        assert_eq!(engine.current_brightness(), 2);
        assert_eq!(engine.current_brightness_percent(), 67);
        assert!(engine.brightness(4).is_err());
        engine.brightness_percent(50).unwrap();
        {
            let sent = &shared.lock().unwrap().sent;
            let last = sent.last().unwrap();
            assert_eq!(u16::from_le_bytes([last[4], last[5]]), 500);
        }
        assert_eq!(engine.current_brightness_percent(), 50);
        assert!(engine.brightness_percent(101).is_err());
        engine.shutdown();
    }

    #[test]
    fn recovers_when_device_stops_answering() {
        let shared = Arc::new(Mutex::new(FakeTransport::default()));
        let opens = Arc::new(AtomicUsize::new(0));
        let shared2 = shared.clone();
        let opens2 = opens.clone();
        let engine = spawn_with(None, LEDS, move || {
            let n = opens2.fetch_add(1, Ordering::SeqCst);
            let send_budget = if n == 0 {
                // Enough packets for attach plus a few frames, then silence.
                Some(Arc::new(AtomicUsize::new(10)))
            } else {
                None
            };
            Ok(BragiDevice::new(ScriptTransport {
                shared: shared2.clone(),
                send_budget,
            }))
        });

        engine
            .set(EffectSpec::Rainbow(DEFAULT_RAINBOW_SPEED))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(4);
        while opens.load(Ordering::SeqCst) < 2 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            opens.load(Ordering::SeqCst) >= 2,
            "engine should reopen the device after it stops answering"
        );
        std::thread::sleep(Duration::from_millis(120));
        assert_eq!(engine.current(), "rainbow");
        engine.shutdown();
    }

    #[test]
    fn static_effect_sends_its_frame_only_once() {
        let (engine, shared, _) = fake_engine();
        engine.set(EffectSpec::Static([10, 20, 30])).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        engine.shutdown();

        let writes = shared
            .lock()
            .unwrap()
            .sent
            .iter()
            .filter(|p| p[1] == bragi::command::WRITE_DATA)
            .count();
        assert_eq!(writes, 1, "unchanged frames must not be resent");
    }

    #[test]
    fn poll_rate_get_and_set_without_effect() {
        let (engine, shared, _) = fake_engine();
        // FakeTransport echoes GET POLLRATE with value 0 by default; just
        // check both calls succeed and SET carries the requested index.
        assert_eq!(engine.poll_rate().unwrap(), 0);
        assert_eq!(engine.set_poll_rate(3).unwrap(), 3);
        assert_eq!(engine.set_poll_rate(7).unwrap(), 7);
        assert!(engine.set_poll_rate(8).is_err());
        let sent = &shared.lock().unwrap().sent;
        let set = sent
            .iter()
            .find(|p| p[1] == bragi::command::SET && p[2] == bragi::property::POLLRATE)
            .expect("poll rate SET sent");
        assert_eq!(u16::from_le_bytes([set[4], set[5]]), 3);
        engine.shutdown();
    }

    #[test]
    fn reactive_effect_runs_without_a_device_watcher() {
        let (engine, _, _) = fake_engine();
        engine
            .set(EffectSpec::parse("reactive:#101010-#ffffff").unwrap())
            .unwrap();
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(engine.current(), "reactive:#101010-#ffffff");
        engine.shutdown();
    }

    #[test]
    fn indicators_overlay_win_lock_and_wheel_ring() {
        let mut frame = vec![[10u8, 10, 10]; LEDS];
        let ind = Indicators {
            win_lock: true,
            wheel_color: [0, 210, 255],
            show_wheel: true,
        };
        apply_indicators(&mut frame, ind, true);
        assert_eq!(frame[114], [255, 25, 25]);
        assert_eq!(frame[182], [0, 210, 255]);
        assert_eq!(frame[189], [0, 210, 255]);
        assert_eq!(frame[4], [10, 10, 10]); // unrelated key untouched
    }
}
