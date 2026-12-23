//! Effect runner: owns the device on a worker thread and renders effects.
//!
//! The D-Bus service holds an [`EngineHandle`] to steer it. The thread keeps
//! the lighting handle open in software mode and restores the previous mode
//! and brightness when it stops.

use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ckb_devices::protocol::bragi::{self, DeviceError};

use crate::device::{BragiDevice, Error};
use crate::effects::{Breathing, Effect, Gradient, LayerStack, Rainbow, Rgb, Static, Wave};
use crate::transport::Transport;
use crate::usb::UsbTransport;

/// LEDs on the K100.
pub const LEDS: usize = 193;
/// Frame interval (~30 fps).
pub const FRAME: Duration = Duration::from_millis(33);
/// Consecutive failed frame writes before the device is considered lost.
/// A healthy keyboard answers a frame in milliseconds, so a timeout means
/// its firmware has wedged; reset quickly instead of waiting long.
const LOST_AFTER: u32 = 2;
/// Initial delay before retrying a lost device while an effect is requested.
const RETRY_INTERVAL: Duration = Duration::from_secs(1);
/// Upper bound for the reconnect backoff.
const MAX_RETRY_INTERVAL: Duration = Duration::from_secs(8);

/// What the user asked for, as a serializable-ish spec.
#[derive(Debug, Clone, PartialEq)]
pub enum EffectSpec {
    Off,
    Static(Rgb),
    Rainbow,
    Breathing(Rgb),
    Wave(Rgb),
    Gradient(Rgb, Rgb),
    /// Several effects composited with per-layer opacity (0..=1).
    Composite(Vec<(EffectSpec, f32)>),
}

impl EffectSpec {
    /// Parse `off`, `rainbow`, `static:#rrggbb`, `breathing:#rrggbb`,
    /// `wave:#rrggbb`, `gradient:#rrggbb-#rrggbb`, or a comma-separated
    /// composite with optional `@percent`, e.g. `rainbow@60,breathing:#ff0000@40`.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.contains(',') || s.contains('@') {
            let mut layers = Vec::new();
            for part in s.split(',') {
                let (spec, opacity) = match part.split_once('@') {
                    Some((spec, pct)) => (spec, pct.parse::<f32>().ok()? / 100.0),
                    None => (part, 1.0),
                };
                let parsed = Self::parse(spec)?;
                layers.push((parsed, opacity.clamp(0.0, 1.0)));
            }
            return Some(Self::Composite(layers));
        }
        match s {
            "off" => Some(Self::Off),
            "rainbow" => Some(Self::Rainbow),
            _ => {
                if let Some(hex) = s.strip_prefix("static:") {
                    Some(Self::Static(parse_hex(hex)?))
                } else if let Some(hex) = s.strip_prefix("breathing:") {
                    Some(Self::Breathing(parse_hex(hex)?))
                } else if let Some(hex) = s.strip_prefix("wave:") {
                    Some(Self::Wave(parse_hex(hex)?))
                } else if let Some(pair) = s.strip_prefix("gradient:") {
                    let (from, to) = pair.split_once('-')?;
                    Some(Self::Gradient(parse_hex(from)?, parse_hex(to)?))
                } else {
                    None
                }
            }
        }
    }

    pub fn name(&self) -> String {
        let hex = |c: &Rgb| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
        match self {
            Self::Off => "off".into(),
            Self::Static(c) => format!("static:{}", hex(c)),
            Self::Rainbow => "rainbow".into(),
            Self::Breathing(c) => format!("breathing:{}", hex(c)),
            Self::Wave(c) => format!("wave:{}", hex(c)),
            Self::Gradient(a, b) => format!("gradient:{}-{}", hex(a), hex(b)),
            Self::Composite(layers) => layers
                .iter()
                .map(|(spec, a)| format!("{}@{}", spec.name(), (a * 100.0).round() as u32))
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

fn make(spec: &EffectSpec) -> Option<Box<dyn Effect>> {
    match spec {
        EffectSpec::Off => None,
        EffectSpec::Static(c) => Some(Box::new(Static(*c))),
        EffectSpec::Rainbow => Some(Box::new(Rainbow { speed: 0.2 })),
        EffectSpec::Breathing(c) => Some(Box::new(Breathing {
            color: *c,
            speed: 0.5,
        })),
        EffectSpec::Wave(c) => Some(Box::new(Wave {
            color: *c,
            speed: 0.5,
            waves: 2.0,
        })),
        EffectSpec::Gradient(a, b) => Some(Box::new(Gradient { from: *a, to: *b })),
        EffectSpec::Composite(layers) => {
            let layers: Vec<_> = layers
                .iter()
                .filter_map(|(s, a)| make(s).map(|fx| (fx, *a)))
                .collect();
            if layers.is_empty() {
                None
            } else {
                Some(Box::new(LayerStack { layers }))
            }
        }
    }
}

/// Commands accepted by the worker thread.
pub enum Command {
    /// Apply an effect; the ack reports whether it took effect.
    Set(EffectSpec, Option<mpsc::Sender<Result<(), String>>>),
    Brightness(u8, Option<mpsc::Sender<Result<(), String>>>),
    Shutdown,
}

/// Control handle for a running engine.
#[derive(Clone)]
pub struct EngineHandle {
    tx: mpsc::Sender<Command>,
    current: Arc<Mutex<String>>,
    worker: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl EngineHandle {
    pub fn set(&self, spec: EffectSpec) -> Result<(), String> {
        self.request(|ack| Command::Set(spec, Some(ack)))
    }

    pub fn brightness(&self, level: u8) -> Result<(), String> {
        if level > 3 {
            return Err(format!("brightness {level} out of range (0-3)"));
        }
        self.request(|ack| Command::Brightness(level, Some(ack)))
    }

    /// Send a command and wait until the worker has applied it, so callers
    /// never observe a stale state.
    fn request(
        &self,
        make: impl FnOnce(mpsc::Sender<Result<(), String>>) -> Command,
    ) -> Result<(), String> {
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

/// Map a 0-3 UI level onto the device-native brightness value.
fn brightness_value(fine: bool, level: u8) -> u16 {
    if fine {
        match level {
            0 => 0,
            1 => 333,
            2 => 667,
            _ => 1000,
        }
    } else {
        u16::from(level.min(3))
    }
}

fn brightness_property(fine: bool) -> u8 {
    if fine {
        bragi::property::BRIGHTNESS
    } else {
        bragi::property::BRIGHTNESS_COARSE
    }
}

fn set_brightness<T: Transport>(
    dev: &mut BragiDevice<T>,
    fine: bool,
    level: u8,
) -> Result<(), Error> {
    dev.set(brightness_property(fine), brightness_value(fine, level))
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
        let _ = set_brightness(&mut dev, brightness_fine, 3);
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

/// Apply a requested effect. `off` detaches and returns lighting to hardware;
/// anything else opens the device and attaches lazily on first use.
fn apply_set<T: Transport, F>(
    open: &mut F,
    session: &mut Option<Session<T>>,
    restore_mode: &mut Option<u16>,
    current: &Arc<Mutex<String>>,
    spec: EffectSpec,
    effect: &mut Option<Box<dyn Effect>>,
    last_frame: &mut Option<Vec<u8>>,
) -> Result<(), String>
where
    F: FnMut() -> Result<BragiDevice<T>, Error>,
{
    if spec == EffectSpec::Off {
        if let Some(mut s) = session.take() {
            detach(&mut s);
        }
        *restore_mode = None;
        *effect = None;
    } else {
        if session.is_none() {
            let dev = open().map_err(|e| format!("open device: {e}"))?;
            match attach(dev, *restore_mode) {
                Ok(s) => {
                    restore_mode.get_or_insert(s.previous_mode);
                    *session = Some(s);
                }
                Err(e) => {
                    eprintln!("engine: cannot attach: {e:?}");
                    return Err(format!("{e}"));
                }
            }
        }
        *effect = make(&spec);
    }
    // Force the next render to be written to the device.
    *last_frame = None;
    if let Ok(mut c) = current.lock() {
        *c = spec.name();
    }
    Ok(())
}

/// Set brightness on the active session, or directly on the hardware when no
/// effect is running (without switching modes).
fn apply_brightness<T: Transport, F>(
    open: &mut F,
    session: &mut Option<Session<T>>,
    level: u8,
) -> Result<(), String>
where
    F: FnMut() -> Result<BragiDevice<T>, Error>,
{
    let result = if let Some(s) = session.as_mut() {
        set_brightness(&mut s.dev, s.brightness_fine, level)
    } else {
        match open() {
            Ok(mut dev) => match probe_brightness_mode(&mut dev) {
                Ok(fine) => set_brightness(&mut dev, fine, level),
                Err(e) => Err(e),
            },
            Err(e) => return Err(format!("open device: {e}")),
        }
    };
    result.map_err(|e| format!("{e}"))
}

/// Spawn the engine for a real USB Bragi device.
///
/// The device is opened only when an effect is applied and released when
/// lighting returns to hardware, so an idle daemon never holds the interface
/// and survives replugs/suspend.
pub fn spawn(vid: u16, pid: u16) -> EngineHandle {
    spawn_with(move || {
        let transport = UsbTransport::open(vid, pid).map_err(Error::Transport)?;
        Ok(BragiDevice::new(transport))
    })
}

fn spawn_with<T, F>(open: F) -> EngineHandle
where
    T: Transport + Send + 'static,
    F: FnMut() -> Result<BragiDevice<T>, Error> + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    let current = Arc::new(Mutex::new("off".to_string()));
    let shared = current.clone();
    let worker = std::thread::spawn(move || run(open, rx, shared));
    EngineHandle {
        tx,
        current,
        worker: Arc::new(Mutex::new(Some(worker))),
    }
}

/// Handle one command; returns false when the worker should stop.
fn handle_command<T, F>(
    cmd: Command,
    open: &mut F,
    session: &mut Option<Session<T>>,
    restore_mode: &mut Option<u16>,
    current: &Arc<Mutex<String>>,
    effect: &mut Option<Box<dyn Effect>>,
    last_frame: &mut Option<Vec<u8>>,
) -> bool
where
    T: Transport,
    F: FnMut() -> Result<BragiDevice<T>, Error>,
{
    match cmd {
        Command::Set(spec, ack) => {
            let result = apply_set(
                open,
                session,
                restore_mode,
                current,
                spec,
                effect,
                last_frame,
            );
            if let Some(ack) = ack {
                let _ = ack.send(result);
            }
            true
        }
        Command::Brightness(level, ack) => {
            let result = apply_brightness(open, session, level);
            if let Some(ack) = ack {
                let _ = ack.send(result);
            }
            true
        }
        Command::Shutdown => false,
    }
}

fn run<T, F>(mut open: F, rx: mpsc::Receiver<Command>, current: Arc<Mutex<String>>)
where
    T: Transport,
    F: FnMut() -> Result<BragiDevice<T>, Error>,
{
    let start = Instant::now();
    let mut session: Option<Session<T>> = None;
    let mut restore_mode: Option<u16> = None;
    let mut effect: Option<Box<dyn Effect>> = None;
    let mut errors: u32 = 0;
    let mut next_retry = Instant::now();
    let mut retry_delay = RETRY_INTERVAL;
    let mut retry_logs: u32 = 0;
    let mut last_frame: Option<Vec<u8>> = None;

    'outer: loop {
        // Drain pending commands.
        loop {
            match rx.try_recv() {
                Ok(cmd) => {
                    if !handle_command(
                        cmd,
                        &mut open,
                        &mut session,
                        &mut restore_mode,
                        &current,
                        &mut effect,
                        &mut last_frame,
                    ) {
                        break 'outer;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => break 'outer,
            }
        }

        // An effect is wanted but the device is detached (lost, reset, or
        // replugged): keep retrying until it answers again.
        if effect.is_some() && session.is_none() {
            if Instant::now() >= next_retry {
                match open().and_then(|dev| attach(dev, restore_mode)) {
                    Ok(s) => {
                        println!("engine: re-attached to device");
                        restore_mode.get_or_insert(s.previous_mode);
                        session = Some(s);
                        last_frame = None;
                        errors = 0;
                        retry_delay = RETRY_INTERVAL;
                        retry_logs = 0;
                    }
                    Err(e) => {
                        if retry_logs == 0 || retry_logs.is_multiple_of(10) {
                            eprintln!("engine: device unavailable, retrying: {e:?}");
                        }
                        retry_logs += 1;
                        // Back off so a frozen/unplugged keyboard is not
                        // hammered; keep retrying while an effect is wanted.
                        next_retry = Instant::now() + retry_delay;
                        retry_delay = (retry_delay * 2).min(MAX_RETRY_INTERVAL);
                    }
                }
            }
            if session.is_none() {
                let wait = next_retry.saturating_duration_since(Instant::now());
                match rx.recv_timeout(wait.min(Duration::from_millis(100))) {
                    Ok(cmd) => {
                        if !handle_command(
                            cmd,
                            &mut open,
                            &mut session,
                            &mut restore_mode,
                            &current,
                            &mut effect,
                            &mut last_frame,
                        ) {
                            break 'outer;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break 'outer,
                }
                continue;
            }
        }

        if session.is_some() && effect.is_some() {
            let payload = match (session.as_ref(), effect.as_mut()) {
                (Some(s), Some(fx)) => {
                    let colors = fx.render(start.elapsed().as_secs_f32(), LEDS);
                    Some(if s.alt {
                        bragi::lighting_payload_alt_headed(&colors)
                    } else {
                        bragi::lighting_payload(&colors)
                    })
                }
                _ => None,
            };

            if let (Some(payload), Some(s)) = (payload, session.as_mut()) {
                // Only send when the frame changed (upstream ckb-next does
                // the same); avoids needless USB traffic and power draw.
                if last_frame.as_deref() != Some(payload.as_slice()) {
                    match s.dev.write(bragi::handle::LIGHTING, &payload) {
                        Ok(()) => {
                            last_frame = Some(payload);
                            errors = 0;
                        }
                        Err(e) => {
                            errors += 1;
                            if errors == 1 || errors.is_multiple_of(30) {
                                eprintln!("engine: frame write failed ({errors}): {e:?}");
                            }
                            if errors >= LOST_AFTER {
                                eprintln!("engine: device lost; resetting USB and keeping effect");
                                match s.dev.transport_mut().reset() {
                                    Ok(()) => println!("engine: USB reset issued"),
                                    Err(re) => eprintln!("engine: USB reset failed: {re}"),
                                }
                                session = None;
                                last_frame = None;
                                errors = 0;
                                retry_delay = RETRY_INTERVAL;
                                // Give the kernel a moment to re-enumerate.
                                next_retry = Instant::now() + Duration::from_millis(500);
                            }
                        }
                    }
                }
            }
            std::thread::sleep(FRAME);
        } else {
            match rx.recv() {
                Ok(cmd) => {
                    if !handle_command(
                        cmd,
                        &mut open,
                        &mut session,
                        &mut restore_mode,
                        &current,
                        &mut effect,
                        &mut last_frame,
                    ) {
                        break 'outer;
                    }
                }
                Err(_) => break 'outer,
            }
        }
    }

    if let Some(mut s) = session.take() {
        detach(&mut s);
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
        let engine = spawn_with(move || {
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
        assert_eq!(EffectSpec::parse("rainbow"), Some(EffectSpec::Rainbow));
        assert_eq!(
            EffectSpec::parse("static:#ff0080"),
            Some(EffectSpec::Static([0xff, 0x00, 0x80]))
        );
        assert_eq!(
            EffectSpec::parse("breathing:102030"),
            Some(EffectSpec::Breathing([0x10, 0x20, 0x30]))
        );
        assert_eq!(EffectSpec::parse("nope"), None);
        assert_eq!(EffectSpec::parse("static:#zzzzzz"), None);
    }

    #[test]
    fn names_round_trip() {
        for s in [
            "off",
            "rainbow",
            "static:#010203",
            "breathing:#a0b0c0",
            "wave:#112233",
            "gradient:#000000-#ffffff",
        ] {
            assert_eq!(EffectSpec::parse(s).unwrap().name(), s);
        }
    }

    #[test]
    fn composite_parses_as_layers() {
        let spec = EffectSpec::parse("rainbow@60,static:#ff0000@40").unwrap();
        match &spec {
            EffectSpec::Composite(layers) => {
                assert_eq!(layers.len(), 2);
                assert_eq!(layers[0], (EffectSpec::Rainbow, 0.6));
                assert_eq!(layers[1], (EffectSpec::Static([0xff, 0x00, 0x00]), 0.4));
            }
            other => panic!("expected composite, got {other:?}"),
        }
        assert_eq!(spec.name(), "rainbow@60,static:#ff0000@40");
    }

    #[test]
    fn engine_renders_and_stops() {
        let (engine, shared, opens) = fake_engine();
        engine.set(EffectSpec::Rainbow).unwrap();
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
        engine.set(EffectSpec::Rainbow).unwrap();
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
        let sent = &shared.lock().unwrap().sent;
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        // The scripted device acknowledges fine brightness (0x02), so the
        // probe plus one SET should be all that is sent.
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[1][1], bragi::command::SET);
        assert_eq!(sent[1][2], bragi::property::BRIGHTNESS);
        assert_eq!(sent[1][3], 0);
        assert_eq!(u16::from_le_bytes([sent[1][4], sent[1][5]]), 667);
        assert_eq!(engine.current(), "off");
        assert!(engine.brightness(4).is_err());
        engine.shutdown();
    }

    #[test]
    fn recovers_when_device_stops_answering() {
        let shared = Arc::new(Mutex::new(FakeTransport::default()));
        let opens = Arc::new(AtomicUsize::new(0));
        let shared2 = shared.clone();
        let opens2 = opens.clone();
        let engine = spawn_with(move || {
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

        engine.set(EffectSpec::Rainbow).unwrap();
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
}
