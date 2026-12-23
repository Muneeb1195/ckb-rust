//! Effect engine: effects render a color frame for N LEDs.
//!
//! Frames are later encoded with `ckb_devices::protocol::bragi::lighting_payload`.

pub type Rgb = [u8; 3];

/// Something that can paint a frame at a point in time.
pub trait Effect {
    /// Render `leds` colors at time `t` (seconds).
    fn render(&mut self, t: f32, leds: usize) -> Vec<Rgb>;
}

/// A single constant color.
#[derive(Debug, Clone, Copy)]
pub struct Static(pub Rgb);

impl Effect for Static {
    fn render(&mut self, _t: f32, leds: usize) -> Vec<Rgb> {
        vec![self.0; leds]
    }
}

/// Hue-rotating rainbow, `speed` revolutions per second.
#[derive(Debug, Clone, Copy)]
pub struct Rainbow {
    pub speed: f32,
}

impl Effect for Rainbow {
    fn render(&mut self, t: f32, leds: usize) -> Vec<Rgb> {
        (0..leds)
            .map(|i| {
                let hue = (i as f32 / leds.max(1) as f32 + t * self.speed).fract();
                hsv_to_rgb(hue, 1.0, 1.0)
            })
            .collect()
    }
}

/// Fade a color in and out, `speed` cycles per second.
#[derive(Debug, Clone, Copy)]
pub struct Breathing {
    pub color: Rgb,
    pub speed: f32,
}

impl Effect for Breathing {
    fn render(&mut self, t: f32, leds: usize) -> Vec<Rgb> {
        let level = ((t * self.speed * std::f32::consts::TAU).sin() + 1.0) / 2.0;
        let c = self.color.map(|v| (f32::from(v) * level) as u8);
        vec![c; leds]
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
    fn render(&mut self, t: f32, leds: usize) -> Vec<Rgb> {
        (0..leds)
            .map(|i| {
                let phase = i as f32 / leds.max(1) as f32 * self.waves - t * self.speed;
                let level = ((phase * std::f32::consts::TAU).sin() + 1.0) / 2.0;
                self.color.map(|v| (f32::from(v) * level) as u8)
            })
            .collect()
    }
}

/// Linear two-color gradient across the LEDs.
#[derive(Debug, Clone, Copy)]
pub struct Gradient {
    pub from: Rgb,
    pub to: Rgb,
}

impl Effect for Gradient {
    fn render(&mut self, _t: f32, leds: usize) -> Vec<Rgb> {
        (0..leds)
            .map(|i| {
                let f = if leds <= 1 {
                    0.0
                } else {
                    i as f32 / (leds - 1) as f32
                };
                std::array::from_fn(|ch| {
                    (f32::from(self.from[ch]) * (1.0 - f) + f32::from(self.to[ch]) * f) as u8
                })
            })
            .collect()
    }
}

/// A stack of effects composited over each other with per-layer opacity.
pub struct LayerStack {
    pub layers: Vec<(Box<dyn Effect>, f32)>,
}

impl Effect for LayerStack {
    fn render(&mut self, t: f32, leds: usize) -> Vec<Rgb> {
        let mut out = vec![[0u8; 3]; leds];
        for (fx, opacity) in &mut self.layers {
            let frame = fx.render(t, leds);
            let a = opacity.clamp(0.0, 1.0);
            for (o, c) in out.iter_mut().zip(frame) {
                for ch in 0..3 {
                    o[ch] = (f32::from(o[ch]) * (1.0 - a) + f32::from(c[ch]) * a) as u8;
                }
            }
        }
        out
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
        let mut e = Static([10, 20, 30]);
        assert_eq!(e.render(0.0, 3), vec![[10, 20, 30]; 3]);
    }

    #[test]
    fn rainbow_varies_across_leds_and_time() {
        let mut e = Rainbow { speed: 0.5 };
        let frame = e.render(0.0, 8);
        assert_eq!(frame.len(), 8);
        assert_ne!(frame[0], frame[4]);
        let later = e.render(1.0, 8);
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
        let mut e = Breathing {
            color: [200, 100, 50],
            speed: 1.0,
        };
        let frames: Vec<_> = (0..4).map(|i| e.render(i as f32 * 0.25, 2)).collect();
        assert!(frames.iter().all(|f| f.len() == 2 && f[0] == f[1]));
        assert!(frames[0] != frames[1]);
        // brightness stays within the base color
        assert!(frames
            .iter()
            .flatten()
            .all(|c| c[0] <= 200 && c[1] <= 100 && c[2] <= 50));
    }

    #[test]
    fn gradient_endpoints() {
        let mut e = Gradient {
            from: [0, 0, 0],
            to: [255, 128, 64],
        };
        let f = e.render(0.0, 3);
        assert_eq!(f[0], [0, 0, 0]);
        assert_eq!(f[2], [255, 128, 64]);
    }

    #[test]
    fn wave_varies_across_strip() {
        let mut e = Wave {
            color: [255, 255, 255],
            speed: 1.0,
            waves: 1.0,
        };
        let f = e.render(0.0, 16);
        assert!(f.iter().any(|c| *c != f[0]));
    }

    #[test]
    fn layer_stack_composites() {
        let mut full = LayerStack {
            layers: vec![
                (Box::new(Static([255, 0, 0])), 1.0),
                (Box::new(Static([0, 0, 255])), 1.0),
            ],
        };
        assert_eq!(full.render(0.0, 1), vec![[0, 0, 255]]);

        let mut transparent = LayerStack {
            layers: vec![
                (Box::new(Static([255, 0, 0])), 1.0),
                (Box::new(Static([0, 0, 255])), 0.0),
            ],
        };
        assert_eq!(transparent.render(0.0, 1), vec![[255, 0, 0]]);

        let mut half = LayerStack {
            layers: vec![
                (Box::new(Static([0, 0, 0])), 1.0),
                (Box::new(Static([100, 100, 100])), 0.5),
            ],
        };
        assert_eq!(half.render(0.0, 1), vec![[50, 50, 50]]);
    }
}
