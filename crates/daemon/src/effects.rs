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
}
