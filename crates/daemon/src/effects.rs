//! Effect engine: effects render a color frame for N LEDs.
//!
//! Frames are later encoded with `ckb_devices::protocol::bragi::lighting_payload`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ckb_devices::keymap::Keymap;

use crate::audio::{AudioSpectrum, BANDS};
use crate::reactive::{cpu_temp_c, LoadSampler, ReactiveState};
use crate::screen::{sample_grid, ScreenSampler};

pub type Rgb = [u8; 3];

/// Normalized 2D LED positions (`0.0..=1.0`) derived from a device keymap.
///
/// Effects use [`Layout::x_of`] so waves, rainbows, gradients, comets and
/// visors sweep physically left-to-right rather than in HID index order.
#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub positions: Vec<Option<(f32, f32)>>,
}

impl Layout {
    pub fn from_keymap(km: &Keymap) -> Self {
        Self {
            positions: km.led_positions(),
        }
    }

    pub fn pos_of(&self, i: usize, leds: usize) -> (f32, f32) {
        self.positions
            .get(i)
            .copied()
            .flatten()
            .unwrap_or_else(|| (i as f32 / leds.max(1) as f32, 0.5))
    }

    pub fn x_of(&self, i: usize, leds: usize) -> f32 {
        self.pos_of(i, leds).0
    }
}

/// Something that can paint a frame at a point in time.
pub trait Effect: Send {
    /// Render colors into `out` at time `t` (seconds) using the device `layout`.
    fn render(&mut self, t: f32, layout: &Layout, out: &mut [Rgb]);
}

#[cfg(test)]
fn render_vec(effect: &mut dyn Effect, t: f32, leds: usize, layout: &Layout) -> Vec<Rgb> {
    let mut out = vec![[0u8; 3]; leds];
    effect.render(t, layout, &mut out);
    out
}

fn scale(c: Rgb, level: f32) -> Rgb {
    let level = level.clamp(0.0, 1.0);
    c.map(|v| (f32::from(v) * level) as u8)
}

fn mix(a: Rgb, b: Rgb, f: f32) -> Rgb {
    let f = f.clamp(0.0, 1.0);
    std::array::from_fn(|i| (f32::from(a[i]) * (1.0 - f) + f32::from(b[i]) * f).round() as u8)
}

/// A single constant color.
#[derive(Debug, Clone, Copy)]
pub struct Static(pub Rgb);

impl Effect for Static {
    fn render(&mut self, _t: f32, _layout: &Layout, out: &mut [Rgb]) {
        out.fill(self.0);
    }
}

/// Hue-rotating rainbow, `speed` revolutions per second.
#[derive(Debug, Clone, Copy)]
pub struct Rainbow {
    pub speed: f32,
}

impl Effect for Rainbow {
    fn render(&mut self, t: f32, layout: &Layout, out: &mut [Rgb]) {
        let leds = out.len();
        for (i, dst) in out.iter_mut().enumerate() {
            let hue = (layout.x_of(i, leds) + t * self.speed).fract();
            *dst = hsv_to_rgb(hue, 1.0, 1.0);
        }
    }
}

/// Fade a color in and out, `speed` cycles per second.
#[derive(Debug, Clone, Copy)]
pub struct Breathing {
    pub color: Rgb,
    pub speed: f32,
}

impl Effect for Breathing {
    fn render(&mut self, t: f32, _layout: &Layout, out: &mut [Rgb]) {
        let level = ((t * self.speed * std::f32::consts::TAU).sin() + 1.0) / 2.0;
        let c = scale(self.color, level.max(0.04));
        out.fill(c);
    }
}

/// A brightness wave moving along the LED strip.
#[derive(Debug, Clone, Copy)]
pub struct Wave {
    pub color: Rgb,
    /// Cycles per second.
    pub speed: f32,
    /// Number of wave crests across the strip.
    pub waves: f32,
}

impl Effect for Wave {
    fn render(&mut self, t: f32, layout: &Layout, out: &mut [Rgb]) {
        let leds = out.len();
        for (i, dst) in out.iter_mut().enumerate() {
            let phase = layout.x_of(i, leds) * self.waves - t * self.speed;
            let level = ((phase * std::f32::consts::TAU).sin() + 1.0) / 2.0;
            *dst = scale(self.color, level);
        }
    }
}

/// Linear two-color gradient across the LEDs.
#[derive(Debug, Clone, Copy)]
pub struct Gradient {
    pub from: Rgb,
    pub to: Rgb,
}

impl Effect for Gradient {
    fn render(&mut self, _t: f32, layout: &Layout, out: &mut [Rgb]) {
        let leds = out.len();
        for (i, dst) in out.iter_mut().enumerate() {
            let f = if leds <= 1 {
                0.0
            } else if layout.positions.get(i).and_then(|p| *p).is_some() {
                layout.x_of(i, leds)
            } else {
                i as f32 / (leds - 1) as f32
            };
            *dst = mix(self.from, self.to, f);
        }
    }
}

/// Sharp attack, smooth decay pulse.
#[derive(Debug, Clone, Copy)]
pub struct Pulse {
    pub color: Rgb,
    pub speed: f32,
}

impl Effect for Pulse {
    fn render(&mut self, t: f32, _layout: &Layout, out: &mut [Rgb]) {
        let phase = (t * self.speed).fract();
        let level = (1.0 - phase).powi(3);
        out.fill(scale(self.color, level));
    }
}

/// A bright comet with a fading tail sweeping along the keyboard.
#[derive(Debug, Clone, Copy)]
pub struct Comet {
    pub color: Rgb,
    pub speed: f32,
}

impl Effect for Comet {
    fn render(&mut self, t: f32, layout: &Layout, out: &mut [Rgb]) {
        let leds = out.len();
        if leds == 0 {
            return;
        }
        let head = (t * self.speed).fract();
        let tail = 0.28f32;
        for (i, dst) in out.iter_mut().enumerate() {
            let x = layout.x_of(i, leds);
            let d = (head - x).rem_euclid(1.0);
            let level = if d <= tail {
                (1.0 - d / tail).powi(2)
            } else {
                0.0
            };
            *dst = scale(self.color, level);
        }
    }
}

/// A two-color band sweeping across the keyboard like a visor.
#[derive(Debug, Clone, Copy)]
pub struct Visor {
    pub from: Rgb,
    pub to: Rgb,
    pub speed: f32,
}

impl Effect for Visor {
    fn render(&mut self, t: f32, layout: &Layout, out: &mut [Rgb]) {
        let leds = out.len();
        if leds == 0 {
            return;
        }
        let head = (t * self.speed).fract();
        let width = 0.22f32;
        for (i, dst) in out.iter_mut().enumerate() {
            let x = layout.x_of(i, leds);
            let raw = (head - x).abs();
            let d = raw.min(1.0 - raw);
            *dst = if d >= width {
                [0, 0, 0]
            } else {
                let f = d / width;
                let fade = ((1.0 - f) * 1.6).min(1.0);
                scale(mix(self.from, self.to, f), fade)
            };
        }
    }
}

/// Sparkling raindrops that fall on random LEDs and fade out.
pub struct Raindrops {
    pub color: Rgb,
    pub speed: f32,
    levels: Vec<f32>,
    rng: u32,
    last_tick: u64,
    initialized: bool,
}

impl Raindrops {
    pub fn new(color: Rgb, speed: f32) -> Self {
        Self {
            color,
            speed,
            levels: Vec::new(),
            rng: 0x9e37_79b9,
            last_tick: 0,
            initialized: false,
        }
    }

    fn next_u32(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }

    fn step(&mut self, leds: usize) {
        for level in &mut self.levels {
            *level *= 0.86;
        }
        if leds == 0 {
            return;
        }
        // Two to four new drops per tick.
        let drops = 2 + (self.next_u32() % 3) as usize;
        for _ in 0..drops {
            let idx = (self.next_u32() as usize) % leds;
            let brightness = 0.55 + (self.next_u32() % 1000) as f32 / 1000.0 * 0.45;
            self.levels[idx] = self.levels[idx].max(brightness);
        }
    }
}

impl Effect for Raindrops {
    fn render(&mut self, t: f32, _layout: &Layout, out: &mut [Rgb]) {
        let leds = out.len();
        if self.levels.len() != leds {
            self.levels.resize(leds, 0.0);
            self.levels.fill(0.0);
            self.initialized = false;
        }
        let tick = (t.max(0.0) * self.speed * 12.0) as u64;
        if !self.initialized {
            self.initialized = true;
            self.last_tick = tick;
            for _ in 0..4 {
                self.step(leds);
            }
        } else {
            let steps = (tick.saturating_sub(self.last_tick)).min(4);
            for _ in 0..steps {
                self.step(leds);
            }
            self.last_tick = tick.max(self.last_tick);
        }
        for (dst, &level) in out.iter_mut().zip(self.levels.iter()) {
            *dst = scale(self.color, level);
        }
    }
}

/// Static per-key color map; `None` entries render black (or transparent
/// when composited as a masked layer).
#[derive(Debug, Clone)]
pub struct PerKey {
    pub colors: Vec<Option<Rgb>>,
}

impl Effect for PerKey {
    fn render(&mut self, _t: f32, _layout: &Layout, out: &mut [Rgb]) {
        for (i, dst) in out.iter_mut().enumerate() {
            *dst = self.colors.get(i).copied().flatten().unwrap_or([0, 0, 0]);
        }
    }
}

/// Base color that flashes per-key (when a keymap is available) or across the
/// whole board whenever a key is pressed.
pub struct KeyReactive {
    pub base: Rgb,
    pub flash: Rgb,
    /// Flash decay speed; the flash lasts `1 / speed` seconds.
    pub speed: f32,
    reactive: Arc<ReactiveState>,
    keymap: Option<&'static Keymap>,
    levels: Vec<f32>,
}

impl KeyReactive {
    pub fn new(
        base: Rgb,
        flash: Rgb,
        speed: f32,
        reactive: Arc<ReactiveState>,
        keymap: Option<&'static Keymap>,
    ) -> Self {
        Self {
            base,
            flash,
            speed,
            reactive,
            keymap,
            levels: Vec::new(),
        }
    }
}

impl Effect for KeyReactive {
    fn render(&mut self, _t: f32, layout: &Layout, out: &mut [Rgb]) {
        let leds = out.len();
        let fade_secs = (1.0 / self.speed.max(0.05)).min(5.0);
        let fade_dur = Duration::from_secs_f32(fade_secs);

        if let Some(km) = self.keymap {
            let active = self.reactive.active_keys(fade_dur);
            if !active.is_empty() {
                if self.levels.len() != leds {
                    self.levels.resize(leds, 0.0);
                }
                self.levels.fill(0.0);
                for (code, elapsed) in active {
                    let Some(target) = km.led_for_evdev(code) else {
                        continue;
                    };
                    let left = (1.0 - elapsed.as_secs_f32() / fade_secs).clamp(0.0, 1.0);
                    let intensity = left.powf(1.6);
                    if target < leds {
                        self.levels[target] = self.levels[target].max(intensity);
                    }
                    // Subtle halo on immediate physical neighbors.
                    if let Some((tx, ty)) = layout.positions.get(target).copied().flatten() {
                        for (i, pos) in layout.positions.iter().enumerate().take(leds) {
                            if i == target {
                                continue;
                            }
                            if let Some((px, py)) = pos {
                                let dx = px - tx;
                                let dy = (py - ty) * 0.45;
                                let dist = (dx * dx + dy * dy).sqrt();
                                if dist < 0.06 {
                                    let halo = intensity * (1.0 - dist / 0.06) * 0.4;
                                    self.levels[i] = self.levels[i].max(halo);
                                }
                            }
                        }
                    }
                }
                for (dst, &lvl) in out.iter_mut().zip(self.levels.iter()) {
                    *dst = mix(self.base, self.flash, lvl);
                }
                return;
            }
        }

        let level = match self.reactive.since_last_key() {
            Some(elapsed) if elapsed.as_secs_f32() < fade_secs => {
                let left = 1.0 - elapsed.as_secs_f32() / fade_secs;
                left.powf(1.6)
            }
            _ => 0.0,
        };
        out.fill(mix(self.base, self.flash, level));
    }
}

/// Map a CPU temperature (Celsius) to a blue -> green -> red color.
pub fn temperature_color(c: f32) -> Rgb {
    let hue = if c <= 30.0 {
        0.62
    } else if c <= 60.0 {
        0.62 - (c - 30.0) / 30.0 * (0.62 - 0.33)
    } else {
        (0.33 - (c - 60.0) / 30.0 * 0.33).max(0.0)
    };
    hsv_to_rgb(hue, 0.92, 1.0)
}

/// CPU temperature effect: cool blue, warm green, hot red.
pub struct Thermal {
    last: Option<(Instant, f32)>,
}

impl Default for Thermal {
    fn default() -> Self {
        Self::new()
    }
}

impl Thermal {
    pub fn new() -> Self {
        Self { last: None }
    }
}

impl Effect for Thermal {
    fn render(&mut self, _t: f32, _layout: &Layout, out: &mut [Rgb]) {
        let now = Instant::now();
        let temp = match self.last {
            Some((at, temp)) if now.duration_since(at).as_millis() < 500 => temp,
            _ => {
                let temp = cpu_temp_c().unwrap_or(40.0);
                self.last = Some((now, temp));
                temp
            }
        };
        out.fill(temperature_color(temp));
    }
}

/// Map CPU load (0..=1) to a green -> yellow -> red color.
pub fn load_color(load: f32) -> Rgb {
    let load = load.clamp(0.0, 1.0);
    let hue = if load <= 0.5 {
        0.33 + load * 2.0 * (0.16 - 0.33)
    } else {
        0.16 - (load - 0.5) * 2.0 * 0.16
    };
    hsv_to_rgb(hue, 0.92, 1.0)
}

/// CPU load effect: green when idle, yellow at half load, red when busy.
pub struct Load {
    sampler: LoadSampler,
    last: Option<(Instant, f32)>,
}

impl Default for Load {
    fn default() -> Self {
        Self::new()
    }
}

impl Load {
    pub fn new() -> Self {
        Self {
            sampler: LoadSampler::new(),
            last: None,
        }
    }
}

impl Effect for Load {
    fn render(&mut self, _t: f32, _layout: &Layout, out: &mut [Rgb]) {
        let now = Instant::now();
        let load = match self.last {
            Some((at, load)) if now.duration_since(at).as_millis() < 300 => load,
            _ => {
                let load = self.sampler.sample();
                self.last = Some((now, load));
                load
            }
        };
        out.fill(load_color(load));
    }
}

/// Expanding circular ripple radiating outward from each pressed key.
pub struct Ripple {
    pub base: Rgb,
    pub flash: Rgb,
    pub speed: f32,
    reactive: Arc<ReactiveState>,
    keymap: Option<&'static Keymap>,
    levels: Vec<f32>,
}

impl Ripple {
    pub fn new(
        base: Rgb,
        flash: Rgb,
        speed: f32,
        reactive: Arc<ReactiveState>,
        keymap: Option<&'static Keymap>,
    ) -> Self {
        Self {
            base,
            flash,
            speed,
            reactive,
            keymap,
            levels: Vec::new(),
        }
    }
}

impl Effect for Ripple {
    fn render(&mut self, _t: f32, layout: &Layout, out: &mut [Rgb]) {
        let leds = out.len();
        let speed = self.speed.max(0.1);
        let max_age_secs = (1.6 / speed).min(4.0);
        let max_age = Duration::from_secs_f32(max_age_secs);
        let ring_half = 0.09f32;
        if self.levels.len() != leds {
            self.levels.resize(leds, 0.0);
        }
        self.levels.fill(0.0);

        if let Some(km) = self.keymap {
            let active = self.reactive.active_keys(max_age);
            for (code, elapsed) in active {
                let Some(origin) = km.led_for_evdev(code) else {
                    continue;
                };
                let (ox, oy) = layout.pos_of(origin, leds);
                let age = elapsed.as_secs_f32();
                let radius = age * speed * 0.65;
                let fade = (1.0 - age / max_age_secs).clamp(0.0, 1.0);
                for (i, lvl) in self.levels.iter_mut().enumerate() {
                    let (px, py) = layout.pos_of(i, leds);
                    let dx = px - ox;
                    let dy = (py - oy) * 0.45;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let delta = (dist - radius).abs();
                    if delta < ring_half {
                        let ring = 1.0 - delta / ring_half;
                        *lvl = lvl.max(ring * fade);
                    }
                }
            }
        } else if let Some(elapsed) = self.reactive.since_last_key() {
            let age = elapsed.as_secs_f32();
            if age < max_age_secs {
                let radius = age * speed * 0.65;
                let fade = (1.0 - age / max_age_secs).clamp(0.0, 1.0);
                for (i, lvl) in self.levels.iter_mut().enumerate() {
                    let (px, py) = layout.pos_of(i, leds);
                    let dist = ((px - 0.5).powi(2) + (py - 0.5).powi(2)).sqrt();
                    let delta = (dist - radius).abs();
                    if delta < ring_half {
                        *lvl = (1.0 - delta / ring_half) * fade;
                    }
                }
            }
        }

        for (dst, &lvl) in out.iter_mut().zip(self.levels.iter()) {
            *dst = mix(self.base, self.flash, lvl);
        }
    }
}

/// PipeWire audio spectrum visualizer mapped across physical `(x, y)` coordinates.
pub struct AudioVis {
    pub low: Rgb,
    pub high: Rgb,
    spectrum: Arc<AudioSpectrum>,
}

impl AudioVis {
    pub fn new(low: Rgb, high: Rgb, spectrum: Arc<AudioSpectrum>) -> Self {
        Self {
            low,
            high,
            spectrum,
        }
    }
}

impl Effect for AudioVis {
    fn render(&mut self, _t: f32, layout: &Layout, out: &mut [Rgb]) {
        let leds = out.len();
        let bands = self.spectrum.snapshot();
        for (i, dst) in out.iter_mut().enumerate() {
            let (x, y) = layout.pos_of(i, leds);
            let band = ((x * BANDS as f32) as usize).min(BANDS - 1);
            let level = bands[band].clamp(0.0, 1.0);
            if level <= 0.01 {
                *dst = [0, 0, 0];
                continue;
            }
            let height = (1.0 - y).clamp(0.0, 1.0);
            *dst = if height <= level {
                mix(self.low, self.high, height)
            } else {
                let edge = (height - level) / 0.14;
                if edge < 1.0 {
                    scale(mix(self.low, self.high, height), 1.0 - edge)
                } else {
                    [0, 0, 0]
                }
            };
        }
    }
}

/// Screen ambilight effect sampling a downscaled desktop grid.
pub struct ScreenAmbilight {
    sampler: Arc<ScreenSampler>,
}

impl ScreenAmbilight {
    pub fn new(sampler: Arc<ScreenSampler>) -> Self {
        Self { sampler }
    }
}

impl Effect for ScreenAmbilight {
    fn render(&mut self, _t: f32, layout: &Layout, out: &mut [Rgb]) {
        let leds = out.len();
        let grid = self.sampler.snapshot();
        for (i, dst) in out.iter_mut().enumerate() {
            let (x, y) = layout.pos_of(i, leds);
            *dst = sample_grid(&grid, x, y);
        }
    }
}

/// Blend mode used when compositing a [`Layer`] onto the stack below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlendMode {
    #[default]
    Normal,
    Add,
    Multiply,
    Screen,
}

impl BlendMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "normal" => Some(Self::Normal),
            "add" | "plus" => Some(Self::Add),
            "multiply" | "mult" => Some(Self::Multiply),
            "screen" => Some(Self::Screen),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Add => "add",
            Self::Multiply => "multiply",
            Self::Screen => "screen",
        }
    }
}

fn blend_channel(dst: u8, src: u8, alpha: f32, mode: BlendMode) -> u8 {
    let d = f32::from(dst);
    let s = f32::from(src);
    let out = match mode {
        BlendMode::Normal => d * (1.0 - alpha) + s * alpha,
        BlendMode::Add => (d + s * alpha).min(255.0),
        BlendMode::Multiply => d * (1.0 - alpha) + (d * s / 255.0) * alpha,
        BlendMode::Screen => d * (1.0 - alpha) + (255.0 - (255.0 - d) * (255.0 - s) / 255.0) * alpha,
    };
    out.clamp(0.0, 255.0).round() as u8
}

/// One layer in a [`LayerStack`], with optional per-LED mask and blend mode.
pub struct Layer {
    pub effect: Box<dyn Effect>,
    pub opacity: f32,
    pub blend: BlendMode,
    /// When `Some`, only LEDs where `mask[i]` is `true` are blended.
    pub mask: Option<Vec<bool>>,
}

/// A stack of effects composited over each other with per-layer opacity,
/// blend mode, and optional per-LED masks.
pub struct LayerStack {
    pub layers: Vec<Layer>,
    scratch: Vec<Rgb>,
}

impl LayerStack {
    pub fn new(layers: Vec<Layer>) -> Self {
        Self {
            layers,
            scratch: Vec::new(),
        }
    }
}

impl Effect for LayerStack {
    fn render(&mut self, t: f32, layout: &Layout, out: &mut [Rgb]) {
        out.fill([0u8; 3]);
        if self.scratch.len() != out.len() {
            self.scratch.resize(out.len(), [0u8; 3]);
        }
        for layer in &mut self.layers {
            layer.effect.render(t, layout, &mut self.scratch);
            let a = layer.opacity.clamp(0.0, 1.0);
            for (i, (o, &c)) in out.iter_mut().zip(self.scratch.iter()).enumerate() {
                if let Some(mask) = &layer.mask {
                    if !mask.get(i).copied().unwrap_or(false) {
                        continue;
                    }
                }
                for ch in 0..3 {
                    o[ch] = blend_channel(o[ch], c[ch], a, layer.blend);
                }
            }
        }
    }
}

/// Convert hue (0..1), saturation and value to RGB.
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> Rgb {
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    let (r, g, b) = match (i as i32).rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_fills_frame() {
        let layout = Layout::default();
        let mut e = Static([10, 20, 30]);
        assert_eq!(render_vec(&mut e, 0.0, 3, &layout), vec![[10, 20, 30]; 3]);
    }

    #[test]
    fn rainbow_varies_across_leds_and_time() {
        let layout = Layout::default();
        let mut e = Rainbow { speed: 0.5 };
        let frame = render_vec(&mut e, 0.0, 8, &layout);
        assert_eq!(frame.len(), 8);
        assert_ne!(frame[0], frame[4]);
        let later = render_vec(&mut e, 1.0, 8, &layout);
        assert_ne!(frame[0], later[0]);
    }

    #[test]
    fn primaries() {
        assert_eq!(hsv_to_rgb(0.0, 1.0, 1.0), [255, 0, 0]);
        assert_eq!(hsv_to_rgb(1.0 / 3.0, 1.0, 1.0), [0, 255, 0]);
        assert_eq!(hsv_to_rgb(2.0 / 3.0, 1.0, 1.0), [0, 0, 255]);
        assert_eq!(hsv_to_rgb(0.0, 0.0, 1.0), [255, 255, 255]);
    }

    #[test]
    fn breathing_oscillates() {
        let layout = Layout::default();
        let mut e = Breathing {
            color: [200, 100, 50],
            speed: 1.0,
        };
        let frames: Vec<_> = (0..4)
            .map(|i| render_vec(&mut e, i as f32 * 0.25, 2, &layout))
            .collect();
        assert!(frames.iter().all(|f| f.len() == 2 && f[0] == f[1]));
        assert!(frames[0] != frames[1]);
        assert!(frames
            .iter()
            .flatten()
            .all(|c| c[0] <= 200 && c[1] <= 100 && c[2] <= 50));
    }

    #[test]
    fn gradient_endpoints() {
        let layout = Layout::default();
        let mut e = Gradient {
            from: [0, 0, 0],
            to: [255, 128, 64],
        };
        let f = render_vec(&mut e, 0.0, 3, &layout);
        assert_eq!(f[0], [0, 0, 0]);
        assert_eq!(f[2], [255, 128, 64]);
    }

    #[test]
    fn spatial_gradient_uses_layout_x() {
        let layout = Layout {
            positions: vec![Some((1.0, 0.5)), Some((0.0, 0.5))],
        };
        let mut e = Gradient {
            from: [0, 0, 0],
            to: [255, 0, 0],
        };
        let f = render_vec(&mut e, 0.0, 2, &layout);
        assert_eq!(f[0], [255, 0, 0]);
        assert_eq!(f[1], [0, 0, 0]);
    }

    #[test]
    fn wave_varies_across_strip() {
        let layout = Layout::default();
        let mut e = Wave {
            color: [255, 255, 255],
            speed: 1.0,
            waves: 1.0,
        };
        let f = render_vec(&mut e, 0.0, 16, &layout);
        assert!(f.iter().any(|c| *c != f[0]));
    }

    #[test]
    fn pulse_decays() {
        let layout = Layout::default();
        let mut e = Pulse {
            color: [255, 255, 255],
            speed: 1.0,
        };
        let start = render_vec(&mut e, 0.0, 2, &layout)[0];
        let later = render_vec(&mut e, 0.4, 2, &layout)[0];
        assert!(start[0] > later[0]);
        assert_eq!(start, [255, 255, 255]);
    }

    #[test]
    fn comet_has_moving_head_and_dark_tail() {
        let layout = Layout::default();
        let mut e = Comet {
            color: [255, 255, 255],
            speed: 1.0,
        };
        let f = render_vec(&mut e, 0.0, 20, &layout);
        assert_eq!(f[0][0], 255);
        assert!(f[10][0] < 20);
        let later = render_vec(&mut e, 0.1, 20, &layout);
        assert_ne!(f, later);
    }

    #[test]
    fn visor_band_moves() {
        let layout = Layout::default();
        let mut e = Visor {
            from: [255, 0, 0],
            to: [0, 0, 255],
            speed: 1.0,
        };
        let f = render_vec(&mut e, 0.0, 24, &layout);
        assert!(f.iter().any(|c| c[0] > 100));
        assert!(f.iter().any(|c| c[2] > 10));
        assert!(f.contains(&[0, 0, 0]));
        assert_ne!(f, render_vec(&mut e, 0.2, 24, &layout));
    }

    #[test]
    fn raindrops_are_bounded_and_animate() {
        let layout = Layout::default();
        let mut e = Raindrops::new([0, 180, 240], 1.0);
        let f0 = render_vec(&mut e, 0.0, 40, &layout);
        assert!(f0.iter().any(|c| c[2] > 0));
        let f1 = render_vec(&mut e, 0.6, 40, &layout);
        assert_ne!(f0, f1);
        assert!(f1.iter().all(|c| c[2] <= 240));
    }

    #[test]
    fn reactive_flashes_after_key() {
        let layout = Layout::default();
        let state = Arc::new(ReactiveState::new());
        let mut e = KeyReactive::new([10, 10, 10], [200, 200, 200], 2.0, state.clone(), None);
        assert_eq!(render_vec(&mut e, 0.0, 2, &layout)[0], [10, 10, 10]);
        state.note_key();
        let lit = render_vec(&mut e, 0.0, 2, &layout)[0];
        assert!(lit[0] > 150, "flash should be bright right after a key");
    }

    #[test]
    fn per_key_reactive_lights_pressed_key() {
        let km = Keymap::by_name("k100").unwrap();
        let layout = Layout::from_keymap(km);
        let state = Arc::new(ReactiveState::new());
        state.note_key_code(17); // KEY_W -> LED 26
        let mut e = KeyReactive::new([0, 0, 0], [255, 0, 0], 2.0, state, Some(km));
        let frame = render_vec(&mut e, 0.0, km.leds, &layout);
        assert!(frame[26][0] > 180, "W LED should flash brightly");
        assert_eq!(frame[88], [0, 0, 0], "distant numpad enter stays dark");
    }

    #[test]
    fn thermal_and_load_colors_span_cool_to_hot() {
        assert!(temperature_color(20.0)[2] > temperature_color(85.0)[2]);
        assert!(temperature_color(85.0)[0] > temperature_color(20.0)[0]);
        assert!(load_color(0.0)[1] > load_color(1.0)[1]);
        assert!(load_color(1.0)[0] > load_color(0.0)[0]);
    }

    #[test]
    fn layer_stack_composites_and_masks() {
        let layout = Layout::default();
        let mut full = LayerStack::new(vec![
            Layer {
                effect: Box::new(Static([255, 0, 0])),
                opacity: 1.0,
                blend: BlendMode::Normal,
                mask: None,
            },
            Layer {
                effect: Box::new(Static([0, 0, 255])),
                opacity: 1.0,
                blend: BlendMode::Normal,
                mask: None,
            },
        ]);
        assert_eq!(render_vec(&mut full, 0.0, 1, &layout), vec![[0, 0, 255]]);

        let mut transparent = LayerStack::new(vec![
            Layer {
                effect: Box::new(Static([255, 0, 0])),
                opacity: 1.0,
                blend: BlendMode::Normal,
                mask: None,
            },
            Layer {
                effect: Box::new(Static([0, 0, 255])),
                opacity: 0.0,
                blend: BlendMode::Normal,
                mask: None,
            },
        ]);
        assert_eq!(
            render_vec(&mut transparent, 0.0, 1, &layout),
            vec![[255, 0, 0]]
        );

        let mut half = LayerStack::new(vec![
            Layer {
                effect: Box::new(Static([0, 0, 0])),
                opacity: 1.0,
                blend: BlendMode::Normal,
                mask: None,
            },
            Layer {
                effect: Box::new(Static([100, 100, 100])),
                opacity: 0.5,
                blend: BlendMode::Normal,
                mask: None,
            },
        ]);
        assert_eq!(render_vec(&mut half, 0.0, 1, &layout), vec![[50, 50, 50]]);

        let mut masked = LayerStack::new(vec![
            Layer {
                effect: Box::new(Static([255, 0, 0])),
                opacity: 1.0,
                blend: BlendMode::Normal,
                mask: None,
            },
            Layer {
                effect: Box::new(Static([0, 255, 0])),
                opacity: 1.0,
                blend: BlendMode::Normal,
                mask: Some(vec![false, true, false]),
            },
        ]);
        assert_eq!(
            render_vec(&mut masked, 0.0, 3, &layout),
            vec![[255, 0, 0], [0, 255, 0], [255, 0, 0]]
        );
    }

    #[test]
    fn blend_modes_work_as_expected() {
        assert_eq!(blend_channel(100, 200, 1.0, BlendMode::Add), 255);
        assert_eq!(blend_channel(100, 100, 0.5, BlendMode::Add), 150);
        assert_eq!(blend_channel(255, 128, 1.0, BlendMode::Multiply), 128);
        assert_eq!(blend_channel(128, 128, 1.0, BlendMode::Screen), 192);
    }

    #[test]
    fn ripple_radiates_from_pressed_key() {
        let km = Keymap::by_name("k100").unwrap();
        let layout = Layout::from_keymap(km);
        let state = Arc::new(ReactiveState::new());
        state.note_key_code(17); // KEY_W
        let mut fx = Ripple::new([0, 0, 0], [255, 255, 255], 1.5, state, Some(km));
        let frame = render_vec(&mut fx, 0.0, km.leds, &layout);
        assert!(frame[26][0] > 100, "origin key should light immediately");
        assert_eq!(frame[88], [0, 0, 0], "distant numenter stays dark initially");
    }

    #[test]
    fn audio_visualizer_lights_active_bands() {
        let layout = Layout {
            positions: vec![Some((0.02, 0.9)), Some((0.95, 0.9))],
        };
        let mut bands = [0.0f32; BANDS];
        bands[0] = 0.9;
        let mut fx = AudioVis::new([0, 255, 0], [255, 0, 0], Arc::new(AudioSpectrum::fixed(bands)));
        let frame = render_vec(&mut fx, 0.0, 2, &layout);
        assert!(frame[0][1] > 180, "low band LED should be lit");
        assert_eq!(frame[1], [0, 0, 0], "quiet high band stays dark");
    }

    #[test]
    fn screen_ambilight_maps_grid_positions() {
        let layout = Layout {
            positions: vec![Some((0.0, 0.0)), Some((1.0, 1.0))],
        };
        let mut grid = vec![[0u8; 3]; crate::screen::GRID_W * crate::screen::GRID_H];
        grid[0] = [255, 0, 0];
        let last = grid.len() - 1;
        grid[last] = [0, 0, 255];
        let mut fx = ScreenAmbilight::new(Arc::new(ScreenSampler::fixed(grid)));
        assert_eq!(
            render_vec(&mut fx, 0.0, 2, &layout),
            vec![[255, 0, 0], [0, 0, 255]]
        );
    }
}
