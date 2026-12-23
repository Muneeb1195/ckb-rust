//! Effect specification syntax, parser, formatter, and effect factory.

use std::collections::BTreeMap;
use std::sync::Arc;

use ckb_devices::keymap::Keymap;

use crate::audio::AudioSpectrum;
use crate::effects::{
    AudioVis, BlendMode, Breathing, Comet, Effect, Gradient, KeyReactive, Layer, LayerStack, Load,
    PerKey, Pulse, Rainbow, Raindrops, Rgb, Ripple, ScreenAmbilight, Static, Thermal, Visor, Wave,
};
use crate::reactive::ReactiveState;
use crate::screen::ScreenSampler;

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

pub fn parse_hex(s: &str) -> Option<Rgb> {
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

/// Instantiate a boxed [`Effect`] from an [`EffectSpec`].
pub fn make_effect(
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
                    let effect = make_effect(&layer.effect, reactive, keymap, leds)?;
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
                Some(Box::new(LayerStack::new(layers)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::Layout;
    use crate::engine::LEDS;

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
        let mut fx = make_effect(&pk, &reactive, Some(km), LEDS).unwrap();
        let mut frame = vec![[0u8; 3]; LEDS];
        fx.render(0.0, &layout, &mut frame);
        assert_eq!(frame[26], [0xff, 0x00, 0x00]); // W
        assert_eq!(frame[4], [0x00, 0xff, 0x00]); // A
        assert_eq!(frame[88], [0, 0, 0]); // numenter

        let masked = EffectSpec::parse("static:#0000ff@100,static:#ff0000@100~add|@wasd").unwrap();
        assert_eq!(
            masked.name(),
            "static:#0000ff@100,static:#ff0000@100~add|@wasd"
        );
        let mut mfx = make_effect(&masked, &reactive, Some(km), LEDS).unwrap();
        let mut mframe = vec![[0u8; 3]; LEDS];
        mfx.render(0.0, &layout, &mut mframe);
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
}
