//! Effect runner: owns the device on a worker thread and renders effects.
//!
//! The D-Bus service holds an [`EngineHandle`] to steer it. The thread keeps
//! the lighting handle open in software mode and restores the previous mode
//! and brightness when it stops.

use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use ckb_devices::protocol::bragi::{self, DeviceError};

use crate::device::{BragiDevice, Error};
use crate::effects::{Breathing, Effect, Rainbow, Rgb, Static};
use crate::transport::Transport;

/// LEDs on the K100.
pub const LEDS: usize = 193;
/// Frame interval (~30 fps).
pub const FRAME: Duration = Duration::from_millis(33);

/// What the user asked for, as a serializable-ish spec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectSpec {
    Off,
    Static(Rgb),
    Rainbow,
    Breathing(Rgb),
}

impl EffectSpec {
    /// Parse `off`, `rainbow`, `static:#rrggbb` or `breathing:#rrggbb`.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        match s {
            "off" => Some(Self::Off),
            "rainbow" => Some(Self::Rainbow),
            _ => {
                if let Some(hex) = s.strip_prefix("static:") {
                    Some(Self::Static(parse_hex(hex)?))
                } else if let Some(hex) = s.strip_prefix("breathing:") {
                    Some(Self::Breathing(parse_hex(hex)?))
                } else {
                    None
                }
            }
        }
    }

    pub fn name(&self) -> String {
        match self {
            Self::Off => "off".into(),
            Self::Static(c) => format!("static:#{:02x}{:02x}{:02x}", c[0], c[1], c[2]),
            Self::Rainbow => "rainbow".into(),
            Self::Breathing(c) => format!("breathing:#{:02x}{:02x}{:02x}", c[0], c[1], c[2]),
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
    }
}

/// Commands accepted by the worker thread.
pub enum Command {
    Set(EffectSpec),
    Brightness(u8),
    Shutdown,
}

/// Control handle for a running engine.
#[derive(Clone)]
pub struct EngineHandle {
    tx: mpsc::Sender<Command>,
    current: Arc<Mutex<String>>,
}

impl EngineHandle {
    pub fn set(&self, spec: EffectSpec) -> Result<(), String> {
        self.tx
            .send(Command::Set(spec))
            .map_err(|_| "engine stopped".to_string())
    }

    pub fn brightness(&self, level: u8) -> Result<(), String> {
        self.tx
            .send(Command::Brightness(level))
            .map_err(|_| "engine stopped".to_string())
    }

    pub fn current(&self) -> String {
        self.current.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(Command::Shutdown);
    }
}

/// Own the device on a worker thread and drive effects until shutdown.
pub fn spawn<T: Transport + Send + 'static>(dev: BragiDevice<T>) -> EngineHandle {
    let (tx, rx) = mpsc::channel();
    let current = Arc::new(Mutex::new("off".to_string()));
    let shared = current.clone();
    std::thread::spawn(move || run(dev, rx, shared));
    EngineHandle { tx, current }
}

fn run<T: Transport>(
    mut dev: BragiDevice<T>,
    rx: mpsc::Receiver<Command>,
    current: Arc<Mutex<String>>,
) {
    let previous_mode = dev.get(bragi::property::MODE).ok().map(|m| m as u16);
    if dev
        .set(bragi::property::MODE, bragi::mode::SOFTWARE)
        .is_err()
    {
        return;
    }
    println!("engine: mode {previous_mode:?} -> software");
    let previous_brightness = dev
        .get(bragi::property::BRIGHTNESS_COARSE)
        .ok()
        .map(|b| b as u16);
    let _ = dev.set(bragi::property::BRIGHTNESS_COARSE, 3);

    let mut alt = false;
    let opened = match dev.open_handle(bragi::handle::LIGHTING, bragi::resource::LIGHTING) {
        Ok(()) => true,
        Err(Error::Device(DeviceError(0x01))) | Err(Error::Device(DeviceError(0x06))) => {
            match dev.open_handle(bragi::handle::LIGHTING, bragi::resource::ALT_LIGHTING) {
                Ok(()) => {
                    alt = true;
                    let _ = dev.open_handle(
                        bragi::handle::SECOND_LIGHTING,
                        bragi::resource::LIGHTING_EXTRA,
                    );
                    true
                }
                Err(_) => false,
            }
        }
        Err(_) => false,
    };

    if opened {
        let start = Instant::now();
        let mut spec = EffectSpec::Off;
        let mut effect = make(&spec);

        'outer: loop {
            loop {
                match rx.try_recv() {
                    Ok(Command::Set(s)) => {
                        spec = s;
                        effect = make(&spec);
                        if let Ok(mut c) = current.lock() {
                            *c = spec.name();
                        }
                    }
                    Ok(Command::Brightness(b)) => {
                        let _ = dev.set(bragi::property::BRIGHTNESS_COARSE, u16::from(b));
                    }
                    Ok(Command::Shutdown) => break 'outer,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => break 'outer,
                }
            }

            match &mut effect {
                Some(fx) => {
                    let colors = fx.render(start.elapsed().as_secs_f32(), LEDS);
                    let payload = if alt {
                        bragi::lighting_payload_alt_headed(&colors)
                    } else {
                        bragi::lighting_payload(&colors)
                    };
                    if dev.write(bragi::handle::LIGHTING, &payload).is_err() {
                        break;
                    }
                    std::thread::sleep(FRAME);
                }
                None => match rx.recv() {
                    Ok(Command::Set(s)) => {
                        spec = s;
                        effect = make(&spec);
                        if let Ok(mut c) = current.lock() {
                            *c = spec.name();
                        }
                    }
                    Ok(Command::Brightness(b)) => {
                        let _ = dev.set(bragi::property::BRIGHTNESS_COARSE, u16::from(b));
                    }
                    Ok(Command::Shutdown) | Err(_) => break,
                },
            }
        }

        let _ = dev.close_handle(bragi::handle::SECOND_LIGHTING);
        let _ = dev.close_handle(bragi::handle::LIGHTING);
    }

    if let Some(b) = previous_brightness {
        let _ = dev.set(bragi::property::BRIGHTNESS_COARSE, b);
    }
    if let Some(m) = previous_mode {
        let restored = dev.set(bragi::property::MODE, m);
        println!("engine: mode restored to {m} ({restored:?})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::FakeTransport;
    use std::sync::mpsc;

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
        for s in ["off", "rainbow", "static:#010203", "breathing:#a0b0c0"] {
            assert_eq!(EffectSpec::parse(s).unwrap().name(), s);
        }
    }

    #[test]
    fn worker_renders_and_stops() {
        let (tx, rx) = mpsc::channel();
        let current = Arc::new(Mutex::new("off".to_string()));
        let fake = FakeTransport::default();
        let dev = BragiDevice::new(fake);
        let shared = current.clone();
        let worker = std::thread::spawn(move || run(dev, rx, shared));

        tx.send(Command::Set(EffectSpec::Rainbow)).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        tx.send(Command::Shutdown).unwrap();
        worker.join().unwrap();

        assert_eq!(*current.lock().unwrap(), "rainbow");
    }
}
