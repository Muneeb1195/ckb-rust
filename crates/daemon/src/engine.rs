//! Effect runner: owns the device on a worker thread and renders effects.
//!
//! The D-Bus service holds an [`EngineHandle`] to steer it. The thread keeps
//! the lighting handle open in software mode and restores the previous mode
//! and brightness when it stops.

use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ckb_devices::keymap::Keymap;
use ckb_devices::protocol::bragi::{self, DeviceError};
use serde::{Deserialize, Serialize};

use crate::config;
use crate::device::{BragiDevice, Error};
use crate::effects::{Effect, Layout, Rgb};
use crate::reactive::ReactiveState;
use crate::spec::make_effect;
use crate::transport::Transport;
use crate::usb::{InputCallback, UsbTransport};

pub use crate::spec::{
    EffectSpec, LayerSpec, DEFAULT_AUDIO_HIGH, DEFAULT_AUDIO_LOW, DEFAULT_BREATHING_SPEED,
    DEFAULT_COMET_SPEED, DEFAULT_PULSE_SPEED, DEFAULT_RAINBOW_SPEED, DEFAULT_RAINDROPS_SPEED,
    DEFAULT_REACTIVE_SPEED, DEFAULT_RIPPLE_SPEED, DEFAULT_VISOR_SPEED, DEFAULT_WAVE_SPEED,
};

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

/// Persisted startup state so the last look resumes automatically on boot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedState {
    pub effect: String,
    pub brightness_pct: u8,
}

fn state_path() -> std::path::PathBuf {
    config::config_dir().join("state.json")
}

pub fn load_last_state() -> Option<SavedState> {
    config::read_json(&state_path())
}

pub fn save_last_state(effect: &str, brightness_pct: u8) {
    let _ = config::write_json_atomic(
        &state_path(),
        &SavedState {
            effect: effect.to_string(),
            brightness_pct: brightness_pct.min(100),
        },
    );
}

/// K100 Control Wheel ring LEDs in clockwise order starting at 12 o'clock.
pub const WHEEL_RING_LEDS: [usize; 8] = [189, 182, 183, 184, 185, 186, 187, 188];

/// Hardware status indicator LEDs overlaid on top of any active software effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Indicators {
    pub win_lock: bool,
    pub audio_muted: bool,
    pub wheel_color: Rgb,
    pub show_wheel: bool,
    /// When `Some(0..=100)`, renders a clockwise gauge across the 8 ring LEDs.
    pub wheel_level: Option<u8>,
    /// When `true`, tints the Control Wheel ring dim red to indicate mute.
    pub wheel_muted: bool,
}

impl Default for Indicators {
    fn default() -> Self {
        Self {
            win_lock: false,
            audio_muted: false,
            wheel_color: [0, 210, 255],
            show_wheel: true,
            wheel_level: None,
            wheel_muted: false,
        }
    }
}

/// Apply Win-Lock (`LED 114`), Mute (`LED 102`), and Control Wheel ring (`LEDs 182..=189`) overlays.
pub fn apply_indicators(colors: &mut [Rgb], ind: Indicators, has_k100_layout: bool) {
    if !has_k100_layout {
        return;
    }
    if colors.len() > 114 {
        colors[114] = if ind.win_lock { [255, 25, 25] } else { [0, 0, 0] };
    }
    if colors.len() > 102 {
        colors[102] = if ind.audio_muted {
            [255, 25, 25]
        } else {
            [0, 0, 0]
        };
    }
    if ind.show_wheel && colors.len() > 189 {
        if ind.wheel_muted {
            for &led_idx in &WHEEL_RING_LEDS {
                colors[led_idx] = [120, 15, 15];
            }
        } else if let Some(pct) = ind.wheel_level {
            let filled = f32::from(pct.min(100)) / 100.0 * 8.0;
            for (slot, &led_idx) in WHEEL_RING_LEDS.iter().enumerate() {
                let frac = (filled - slot as f32).clamp(0.0, 1.0);
                let scale = 0.10 + 0.90 * frac;
                colors[led_idx] = ind.wheel_color.map(|c| (f32::from(c) * scale).round() as u8);
            }
        } else {
            for &led_idx in &WHEEL_RING_LEDS {
                colors[led_idx] = ind.wheel_color;
            }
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
    /// Get (None) or set (Some index 1..=7) the Bragi polling-rate index.
    PollRate(Option<u8>, mpsc::Sender<Result<u8, String>>),
    /// Read `(app version, bootloader version, poll-rate index)`.
    Identity(mpsc::Sender<Result<(u32, u32, u8), String>>),
    /// Read `(battery_percent, battery_status)` for wireless devices.
    Battery(mpsc::Sender<Result<(u8, u8), String>>),
    /// Get (None) or set (Some bool) mouse angle snapping.
    AngleSnap(Option<bool>, mpsc::Sender<Result<bool, String>>),
    /// Get (None) or set `Some((stage 0..=4, x_dpi, y_dpi))` mouse DPI.
    Dpi(
        Option<(u8, u16, u16)>,
        mpsc::Sender<Result<(u8, u16, u16), String>>,
    ),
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
    reactive: Arc<ReactiveState>,
    worker: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl EngineHandle {
    pub fn set(&self, spec: EffectSpec) -> Result<(), String> {
        self.call(|ack| Command::Set(spec, Some(ack)))
    }

    /// Record a physical evdev key press for Reactive & Ripple effects.
    /// Used by `InputRouter` while `EVIOCGRAB` blocks secondary evdev readers.
    pub fn note_key_press(&self, code: u16) {
        self.reactive.note_key_code(code);
    }

    /// Record a generic key press (e.g. G-keys, media buttons) for Reactive effects.
    pub fn note_key(&self) {
        self.reactive.note_key();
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

    /// Read the device's polling-rate index (1 = 125 Hz ... 7 = 8000 Hz).
    pub fn poll_rate(&self) -> Result<u8, String> {
        self.call(|ack| Command::PollRate(None, ack))
    }

    /// Set the device's polling-rate index (1 = 125 Hz ... 7 = 8000 Hz).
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

    /// Get mouse angle snapping (`bragi::property::ANGLE_SNAP`).
    pub fn angle_snap(&self) -> Result<bool, String> {
        self.call(|ack| Command::AngleSnap(None, ack))
    }

    /// Set mouse angle snapping (`bragi::property::ANGLE_SNAP`).
    pub fn set_angle_snap(&self, enabled: bool) -> Result<bool, String> {
        self.call(|ack| Command::AngleSnap(Some(enabled), ack))
    }

    /// Read current `(stage 0..=4, x_dpi, y_dpi)` from a mouse.
    pub fn dpi(&self) -> Result<(u8, u16, u16), String> {
        self.call(|ack| Command::Dpi(None, ack))
    }

    /// Set mouse DPI stage (`0..=4`) and X/Y DPI (`100..=26000`).
    pub fn set_dpi(&self, stage: u8, x: u16, y: u16) -> Result<(u8, u16, u16), String> {
        if stage > 4 {
            return Err(format!("DPI stage {stage} out of range (0-4)"));
        }
        let x = x.clamp(100, 26_000);
        let y = y.clamp(100, 26_000);
        self.call(|ack| Command::Dpi(Some((stage, x, y)), ack))
    }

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
    brightness_fine: bool,
    previous_brightness: Option<u16>,
}

fn probe_brightness_mode<T: Transport>(dev: &mut BragiDevice<T>) -> Result<bool, Error> {
    match dev.get(bragi::property::BRIGHTNESS) {
        Ok(_) => Ok(true),
        Err(Error::Device(_)) => {
            dev.get(bragi::property::BRIGHTNESS_COARSE)?;
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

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

fn attach<T: Transport>(
    mut dev: BragiDevice<T>,
    restore_mode: Option<u16>,
) -> Result<Session<T>, Error> {
    let raw_mode = match restore_mode {
        Some(mode) => mode,
        None => dev.get(bragi::property::MODE)? as u16,
    };
    let previous_mode = if raw_mode == bragi::mode::SOFTWARE {
        bragi::mode::HARDWARE
    } else {
        raw_mode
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
    frame_buf: Vec<Rgb>,
    payload_buf: Vec<u8>,
    last_frame: Vec<u8>,
    last_frame_valid: bool,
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
    /// Run `f` against the active session device if open, or a temporary one.
    fn with_device<R>(
        &mut self,
        f: impl FnOnce(&mut BragiDevice<T>) -> Result<R, String>,
    ) -> Result<R, String> {
        if let Some(s) = self.session.as_mut() {
            f(&mut s.dev)
        } else {
            let mut dev = (self.open)().map_err(|e| format!("open device: {e}"))?;
            f(&mut dev)
        }
    }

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
            self.effect = make_effect(&spec, &self.reactive, self.keymap, self.leds);
        }
        self.last_frame_valid = false;
        if let Ok(mut c) = self.current.lock() {
            *c = spec.name();
        }
        Ok(())
    }

    fn apply_brightness_pct(&mut self, pct: u8) -> Result<(), String> {
        let pct = pct.min(100);
        let fine_override = self.session.as_ref().map(|s| s.brightness_fine);
        self.with_device(|dev| {
            let fine = match fine_override {
                Some(f) => f,
                None => probe_brightness_mode(dev).map_err(|e| format!("{e}"))?,
            };
            set_brightness_pct(dev, fine, pct).map_err(|e| format!("{e}"))
        })?;
        if let Ok(mut b) = self.brightness_pct.lock() {
            *b = pct;
        }
        Ok(())
    }

    fn apply_poll_rate(&mut self, index: Option<u8>) -> Result<u8, String> {
        if let Some(i) = index {
            if !(1..=7).contains(&i) {
                return Err(format!("poll rate index {i} out of range (1-7)"));
            }
        }
        self.with_device(|dev| match index {
            Some(i) => {
                dev.set(bragi::property::POLLRATE, u16::from(i))
                    .map_err(|e| format!("{e}"))?;
                Ok(i)
            }
            None => dev
                .get(bragi::property::POLLRATE)
                .map(|v| v as u8)
                .map_err(|e| format!("{e}")),
        })
    }

    fn apply_identity(&mut self) -> Result<(u32, u32, u8), String> {
        self.with_device(|dev| {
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
        })
    }

    fn apply_battery(&mut self) -> Result<(u8, u8), String> {
        self.with_device(|dev| {
            let level = dev
                .get(bragi::property::BATTERY_LEVEL)
                .map(|v| (v / 10).min(100) as u8)
                .unwrap_or(0);
            let status = dev
                .get(bragi::property::BATTERY_STATUS)
                .map(|v| v as u8)
                .unwrap_or(0);
            Ok((level, status))
        })
    }

    fn apply_angle_snap(&mut self, value: Option<bool>) -> Result<bool, String> {
        self.with_device(|dev| match value {
            Some(on) => {
                dev.set(bragi::property::ANGLE_SNAP, u16::from(on))
                    .map_err(|e| format!("{e}"))?;
                Ok(on)
            }
            None => dev
                .get(bragi::property::ANGLE_SNAP)
                .map(|v| v != 0)
                .map_err(|e| format!("{e}")),
        })
    }

    fn apply_dpi(&mut self, value: Option<(u8, u16, u16)>) -> Result<(u8, u16, u16), String> {
        self.with_device(|dev| match value {
            Some((stage, x, y)) => {
                dev.set(bragi::property::DPI_INDEX, u16::from(stage))
                    .map_err(|e| format!("{e}"))?;
                dev.set(bragi::property::DPI_X, x)
                    .map_err(|e| format!("{e}"))?;
                dev.set(bragi::property::DPI_Y, y)
                    .map_err(|e| format!("{e}"))?;
                if let Some((px, py)) = bragi::dpi_stage_props(stage) {
                    let _ = dev.set(px, x);
                    let _ = dev.set(py, y);
                }
                Ok((stage, x, y))
            }
            None => {
                let stage = dev
                    .get(bragi::property::DPI_INDEX)
                    .map(|v| (v as u8).min(4))
                    .unwrap_or(0);
                let x = dev
                    .get(bragi::property::DPI_X)
                    .map(|v| v as u16)
                    .unwrap_or(800);
                let y = dev
                    .get(bragi::property::DPI_Y)
                    .map(|v| v as u16)
                    .unwrap_or(x);
                Ok((stage, x, y))
            }
        })
    }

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
                self.last_frame_valid = false;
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
            Command::Dpi(value, ack) => {
                let _ = ack.send(self.apply_dpi(value));
                true
            }
            Command::Shutdown => false,
        }
    }

    fn run(mut self, rx: mpsc::Receiver<Command>) {
        'outer: loop {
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

            if self.effect.is_some() && self.session.is_none() {
                if Instant::now() >= self.next_retry {
                    match (self.open)().and_then(|dev| attach(dev, self.restore_mode)) {
                        Ok(s) => {
                            println!("engine: re-attached to device");
                            self.restore_mode.get_or_insert(s.previous_mode);
                            self.session = Some(s);
                            self.last_frame_valid = false;
                            self.errors = 0;
                            self.retry_delay = RETRY_INTERVAL;
                            self.retry_logs = 0;
                        }
                        Err(e) => {
                            if self.retry_logs == 0 || self.retry_logs.is_multiple_of(10) {
                                eprintln!("engine: device unavailable, retrying: {e:?}");
                            }
                            self.retry_logs += 1;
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
                let ind = self.indicators.lock().map(|g| *g).unwrap_or_default();
                let has_k100 = self.keymap.is_some();

                if let (Some(s), Some(fx)) = (self.session.as_mut(), self.effect.as_mut()) {
                    fx.render(t, &self.layout, &mut self.frame_buf);
                    apply_indicators(&mut self.frame_buf, ind, has_k100);
                    if s.alt {
                        self.payload_buf.clear();
                        self.payload_buf.extend_from_slice(&[0x12, 0x00]);
                        for c in &self.frame_buf {
                            self.payload_buf.extend_from_slice(c);
                        }
                    } else {
                        bragi::lighting_payload_into(&self.frame_buf, &mut self.payload_buf);
                    }

                    if !self.last_frame_valid || self.last_frame != self.payload_buf {
                        match s.dev.write(bragi::handle::LIGHTING, &self.payload_buf) {
                            Ok(()) => {
                                self.last_frame.clear();
                                self.last_frame.extend_from_slice(&self.payload_buf);
                                self.last_frame_valid = true;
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
                                    self.last_frame_valid = false;
                                    self.errors = 0;
                                    self.retry_delay = RETRY_INTERVAL;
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

pub fn spawn_for_entry(
    entry: &ckb_devices::DeviceEntry,
    on_input: Option<InputCallback>,
) -> EngineHandle {
    match entry.protocol {
        ckb_devices::Protocol::Bragi => spawn_with_input(entry.vid, entry.pid, on_input),
        ckb_devices::Protocol::Nxp => {
            spawn_nxp(entry.vid, entry.pid, (entry.leds as usize).max(1))
        }
        ckb_devices::Protocol::Legacy => spawn_legacy(entry.vid, entry.pid),
    }
}

pub fn spawn_nxp(vid: u16, pid: u16, leds: usize) -> EngineHandle {
    let keymap = ckb_devices::keymap_for(vid, pid);
    spawn_nxp_with(keymap, leds, move || {
        let transport = UsbTransport::open(vid, pid)?;
        Ok(crate::backend::NxpDevice::new(transport))
    })
}

fn spawn_nxp_with<T, F>(keymap: Option<&'static Keymap>, leds: usize, mut open: F) -> EngineHandle
where
    T: Transport + Send + 'static,
    F: FnMut() -> Result<crate::backend::NxpDevice<T>, crate::transport::TransportError>
        + Send
        + 'static,
{
    let leds = leds.max(1);
    let (tx, rx) = mpsc::channel();
    let current = Arc::new(Mutex::new("off".to_string()));
    let brightness_pct = Arc::new(Mutex::new(100u8));
    let indicators = Arc::new(Mutex::new(Indicators::default()));
    let reactive = Arc::new(ReactiveState::new());
    let layout = keymap.map(Layout::from_keymap).unwrap_or_default();

    let current_bg = current.clone();
    let bright_bg = brightness_pct.clone();
    let reactive_bg = reactive.clone();
    let handle = std::thread::spawn(move || {
        let mut dev: Option<crate::backend::NxpDevice<T>> = None;
        let mut effect: Option<Box<dyn Effect>> = None;
        let mut frame_buf = vec![[0u8; 3]; leds];
        let mut scaled_buf = vec![[0u8; 3]; leds];
        let mut last_frame: Vec<Rgb> = Vec::new();
        let mut last_valid = false;
        let start = Instant::now();

        'outer: loop {
            let cmd = if dev.is_some() && effect.is_some() {
                rx.try_recv().ok()
            } else {
                match rx.recv() {
                    Ok(c) => Some(c),
                    Err(_) => break 'outer,
                }
            };

            if let Some(cmd) = cmd {
                match cmd {
                    Command::Set(spec, ack) => {
                        let res = if spec == EffectSpec::Off {
                            if let Some(mut d) = dev.take() {
                                let _ = d.set_lighting_mode(false);
                            }
                            effect = None;
                            last_valid = false;
                            Ok(())
                        } else {
                            let open_res = if dev.is_none() {
                                open()
                                    .and_then(|mut d| {
                                        d.set_lighting_mode(true)?;
                                        Ok(d)
                                    })
                                    .map(|d| dev = Some(d))
                                    .map_err(|e| format!("open nxp device: {e}"))
                            } else {
                                Ok(())
                            };
                            if open_res.is_ok() {
                                effect = make_effect(&spec, &reactive_bg, keymap, leds);
                                last_valid = false;
                            }
                            open_res
                        };
                        if res.is_ok() {
                            if let Ok(mut c) = current_bg.lock() {
                                *c = spec.name();
                            }
                        }
                        if let Some(ack) = ack {
                            let _ = ack.send(res);
                        }
                    }
                    Command::BrightnessPercent(pct, ack) => {
                        let pct = pct.min(100);
                        if let Ok(mut b) = bright_bg.lock() {
                            *b = pct;
                        }
                        last_valid = false;
                        if let Some(ack) = ack {
                            let _ = ack.send(Ok(()));
                        }
                    }
                    Command::Invalidate => {
                        last_valid = false;
                    }
                    Command::PollRate(Some(idx), ack) => {
                        let res = if let Some(d) = dev.as_mut() {
                            d.set_poll_rate(idx).map(|_| idx).map_err(|e| e.to_string())
                        } else {
                            open()
                                .and_then(|mut d| {
                                    d.set_poll_rate(idx)?;
                                    Ok(idx)
                                })
                                .map_err(|e| e.to_string())
                        };
                        let _ = ack.send(res);
                    }
                    Command::PollRate(None, ack) => {
                        let _ = ack.send(Ok(0));
                    }
                    Command::Identity(ack) => {
                        let res = if let Some(d) = dev.as_mut() {
                            d.read_identity().map_err(|e| e.to_string())
                        } else {
                            open()
                                .and_then(|mut d| d.read_identity())
                                .map_err(|e| e.to_string())
                        };
                        let _ = ack.send(res);
                    }
                    Command::Battery(ack) => {
                        let _ = ack.send(Ok((0, 0)));
                    }
                    Command::AngleSnap(_, ack) => {
                        let _ = ack.send(Ok(false));
                    }
                    Command::Dpi(_, ack) => {
                        let _ = ack.send(Err("DPI control not yet implemented for NXP".into()));
                    }
                    Command::Shutdown => break 'outer,
                }
            }

            if let (Some(d), Some(fx)) = (dev.as_mut(), effect.as_mut()) {
                let t = start.elapsed().as_secs_f32();
                fx.render(t, &layout, &mut frame_buf);
                let pct = bright_bg.lock().map(|b| *b).unwrap_or(100);
                let scale = f32::from(pct) / 100.0;
                for (dst, src) in scaled_buf.iter_mut().zip(frame_buf.iter()) {
                    *dst = src.map(|v| (f32::from(v) * scale).round() as u8);
                }
                if !last_valid || last_frame != scaled_buf {
                    if d.write_rgb(&scaled_buf).is_ok() {
                        last_frame.clone_from(&scaled_buf);
                        last_valid = true;
                    } else {
                        dev = None;
                        last_valid = false;
                    }
                }
                std::thread::sleep(FRAME);
            }
        }

        if let Some(mut d) = dev.take() {
            let _ = d.set_lighting_mode(false);
        }
    });

    EngineHandle {
        tx,
        current,
        brightness_pct,
        indicators,
        reactive,
        worker: Arc::new(Mutex::new(Some(handle))),
    }
}

pub fn spawn_legacy(vid: u16, pid: u16) -> EngineHandle {
    let (tx, rx) = mpsc::channel();
    let current = Arc::new(Mutex::new("off".to_string()));
    let brightness_pct = Arc::new(Mutex::new(100u8));
    let indicators = Arc::new(Mutex::new(Indicators::default()));
    let reactive = Arc::new(ReactiveState::new());

    let current_bg = current.clone();
    let bright_bg = brightness_pct.clone();
    let handle = std::thread::spawn(move || {
        let mut active = false;
        while let Ok(cmd) = rx.recv() {
            match cmd {
                Command::Set(spec, ack) => {
                    let enable_hw = spec == EffectSpec::Off;
                    let xfer = crate::backend::legacy_hardware_mode_transfer(enable_hw);
                    let res = crate::usb::send_control_transfer(vid, pid, xfer)
                        .map_err(|e| e.to_string());
                    if res.is_ok() {
                        active = !enable_hw;
                        if let Ok(mut c) = current_bg.lock() {
                            *c = spec.name();
                        }
                    }
                    if let Some(ack) = ack {
                        let _ = ack.send(res);
                    }
                }
                Command::BrightnessPercent(pct, ack) => {
                    let pct = pct.min(100);
                    let xfer = crate::backend::legacy_brightness_transfer(percent_to_level(pct));
                    let res = crate::usb::send_control_transfer(vid, pid, xfer)
                        .map_err(|e| e.to_string());
                    if res.is_ok() {
                        if let Ok(mut b) = bright_bg.lock() {
                            *b = pct;
                        }
                    }
                    if let Some(ack) = ack {
                        let _ = ack.send(res);
                    }
                }
                Command::Invalidate => {}
                Command::PollRate(_, ack) => {
                    let _ = ack.send(Err("polling rate not supported on legacy devices".into()));
                }
                Command::Identity(ack) => {
                    let _ = ack.send(Ok((0, 0, 0)));
                }
                Command::Battery(ack) => {
                    let _ = ack.send(Ok((0, 0)));
                }
                Command::AngleSnap(_, ack) => {
                    let _ = ack.send(Ok(false));
                }
                Command::Dpi(_, ack) => {
                    let _ = ack.send(Err("DPI not supported on legacy devices".into()));
                }
                Command::Shutdown => break,
            }
        }
        if active {
            let xfer = crate::backend::legacy_hardware_mode_transfer(true);
            let _ = crate::usb::send_control_transfer(vid, pid, xfer);
        }
    });

    EngineHandle {
        tx,
        current,
        brightness_pct,
        indicators,
        reactive,
        worker: Arc::new(Mutex::new(Some(handle))),
    }
}

pub fn spawn(vid: u16, pid: u16) -> EngineHandle {
    spawn_with_input(vid, pid, None)
}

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
    let leds = leds.max(1);
    let (tx, rx) = mpsc::channel();
    let current = Arc::new(Mutex::new("off".to_string()));
    let brightness_pct = Arc::new(Mutex::new(100u8));
    let indicators = Arc::new(Mutex::new(Indicators::default()));
    let layout = keymap.map(Layout::from_keymap).unwrap_or_default();
    let reactive = Arc::new(ReactiveState::new());
    let worker = Worker {
        open,
        session: None,
        restore_mode: None,
        effect: None,
        frame_buf: vec![[0u8; 3]; leds],
        payload_buf: Vec::with_capacity(leds * 3 + 2),
        last_frame: Vec::with_capacity(leds * 3 + 2),
        last_frame_valid: false,
        current: current.clone(),
        brightness_pct: brightness_pct.clone(),
        pending_brightness: None,
        last_brightness_write: Instant::now() - Duration::from_secs(1),
        indicators: indicators.clone(),
        reactive: reactive.clone(),
        keymap,
        layout,
        leds,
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
        reactive,
        worker: Arc::new(Mutex::new(Some(handle))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::{FakeTransport, TransportError};
    use std::sync::atomic::{AtomicUsize, Ordering};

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
    fn detach_restores_hardware_when_device_was_in_software_mode() {
        let mut get_mode_resp = vec![0u8; bragi::JUMBO_PACKET_SIZE];
        get_mode_resp[1] = bragi::command::GET;
        get_mode_resp[3..7].copy_from_slice(&u32::from(bragi::mode::SOFTWARE).to_le_bytes());

        let shared = Arc::new(Mutex::new(FakeTransport::new(vec![get_mode_resp])));
        let shared2 = shared.clone();
        let engine = spawn_with(None, LEDS, move || {
            Ok(BragiDevice::new(ScriptTransport {
                shared: shared2.clone(),
                send_budget: None,
            }))
        });

        engine.set(EffectSpec::Static([1, 2, 3])).unwrap();
        engine.set(EffectSpec::Off).unwrap();
        engine.shutdown();

        let sent = &shared.lock().unwrap().sent;
        let last = sent.last().expect("packets were sent");
        assert_eq!(last[1], bragi::command::SET);
        assert_eq!(last[2], bragi::property::MODE);
        assert_eq!(
            u16::from_le_bytes([last[4], last[5]]),
            bragi::mode::HARDWARE,
            "detach must never restore software mode"
        );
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
    fn note_key_press_drives_reactive_and_ripple_frames() {
        let shared = Arc::new(Mutex::new(FakeTransport::default()));
        let shared2 = shared.clone();
        let km = Keymap::by_name("k100").expect("k100 keymap exists");
        let engine = spawn_with(Some(km), LEDS, move || {
            Ok(BragiDevice::new(ScriptTransport {
                shared: shared2.clone(),
                send_budget: None,
            }))
        });

        for spec in ["reactive:#000000-#ffffff", "ripple:#000000-#ffffff"] {
            shared.lock().unwrap().sent.clear();
            engine.set(EffectSpec::parse(spec).unwrap()).unwrap();
            engine.note_key_press(17); // KEY_W
            std::thread::sleep(Duration::from_millis(120));
            let has_lit_write = shared.lock().unwrap().sent.iter().any(|p| {
                p.len() > 10
                    && p[1] == bragi::command::WRITE_DATA
                    && p[7..].iter().any(|&b| b > 0)
            });
            assert!(has_lit_write, "expected lit frame for {spec} after KEY_W press");
        }
        engine.shutdown();
    }

    #[test]
    fn indicators_overlay_win_lock_and_wheel_ring() {
        let mut frame = vec![[10u8, 10, 10]; LEDS];
        let ind = Indicators {
            win_lock: true,
            audio_muted: true,
            wheel_color: [0, 210, 255],
            show_wheel: true,
            wheel_level: None,
            wheel_muted: false,
        };
        apply_indicators(&mut frame, ind, true);
        assert_eq!(frame[114], [255, 25, 25]);
        assert_eq!(frame[102], [255, 25, 25]);
        assert_eq!(frame[182], [0, 210, 255]);
        assert_eq!(frame[189], [0, 210, 255]);
        assert_eq!(frame[4], [10, 10, 10]);

        // Off states turn Win-Lock (114) and Mute (102) completely off.
        let mut off_ind = vec![[200u8, 200, 200]; LEDS];
        apply_indicators(&mut off_ind, Indicators::default(), true);
        assert_eq!(off_ind[114], [0, 0, 0]);
        assert_eq!(off_ind[102], [0, 0, 0]);
        assert_eq!(off_ind[4], [200, 200, 200]);

        // 50% gauge lights the first 4 clockwise LEDs fully and dims the rest to 10%.
        let mut half = vec![[0u8, 0, 0]; LEDS];
        apply_indicators(
            &mut half,
            Indicators {
                win_lock: false,
                audio_muted: false,
                wheel_color: [0, 200, 100],
                show_wheel: true,
                wheel_level: Some(50),
                wheel_muted: false,
            },
            true,
        );
        for &led in &WHEEL_RING_LEDS[..4] {
            assert_eq!(half[led], [0, 200, 100]);
        }
        for &led in &WHEEL_RING_LEDS[4..] {
            assert_eq!(half[led], [0, 20, 10]);
        }

        // 0% dims all 8 LEDs; muted tints all 8 dim red.
        let mut zero = vec![[0u8, 0, 0]; LEDS];
        apply_indicators(
            &mut zero,
            Indicators {
                win_lock: false,
                audio_muted: false,
                wheel_color: [100, 200, 250],
                show_wheel: true,
                wheel_level: Some(0),
                wheel_muted: false,
            },
            true,
        );
        for &led in &WHEEL_RING_LEDS {
            assert_eq!(zero[led], [10, 20, 25]);
        }

        let mut muted = vec![[0u8, 0, 0]; LEDS];
        apply_indicators(
            &mut muted,
            Indicators {
                win_lock: false,
                audio_muted: true,
                wheel_color: [0, 200, 255],
                show_wheel: true,
                wheel_level: Some(80),
                wheel_muted: true,
            },
            true,
        );
        for &led in &WHEEL_RING_LEDS {
            assert_eq!(muted[led], [120, 15, 15]);
        }
        assert_eq!(muted[102], [255, 25, 25]);
    }

    #[test]
    fn nxp_engine_streams_rgb_and_restores_hardware_mode() {
        let shared = Arc::new(Mutex::new(FakeTransport::default()));
        let shared2 = shared.clone();
        let engine = spawn_nxp_with(None, 60, move || {
            Ok(crate::backend::NxpDevice::new(ScriptTransport {
                shared: shared2.clone(),
                send_budget: None,
            }))
        });

        engine.set(EffectSpec::Static([10, 20, 30])).unwrap();
        std::thread::sleep(Duration::from_millis(80));
        engine.shutdown();

        let sent = &shared.lock().unwrap().sent;
        assert!(
            sent.iter()
                .any(|p| p[0] == ckb_devices::protocol::nxp::command::WRITE_BULK),
            "expected NXP bulk RGB write"
        );
        let last = sent.last().expect("mode restore packet");
        assert_eq!(last[0], ckb_devices::protocol::nxp::command::SET);
        assert_eq!(last[1], ckb_devices::protocol::nxp::field::LIGHTING);
        assert_eq!(last[2], 0x01, "must restore hardware lighting mode");
    }
}
