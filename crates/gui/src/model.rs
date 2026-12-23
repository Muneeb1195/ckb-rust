//! Pure data types, effect specs, presets, and helpers for the iced GUI.

use std::collections::BTreeMap;

use ckb_devices::keymap::KeyDef;
use serde::{Deserialize, Serialize};

pub type Rgb = [u8; 3];

/// Active top-level view tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Lighting,
    Keys,
    Wheel,
    Profiles,
    Device,
}

/// Curated modern color swatches used across lighting, per-key, and wheel pickers.
pub const SWATCHES: &[Rgb] = &[
    [0x4f, 0x8c, 0xff], // Cobalt
    [0x00, 0xd2, 0xff], // Cyan
    [0x34, 0xd3, 0x99], // Emerald
    [0xa7, 0x8b, 0xfa], // Violet
    [0xff, 0x4d, 0x8d], // Rose
    [0xff, 0x8c, 0x38], // Amber
    [0xff, 0x3b, 0x30], // Crimson
    [0xff, 0xf1, 0xd0], // Warm White
    [0xff, 0xff, 0xff], // Pure White
    [0x00, 0x00, 0x00], // Off
];

/// Supported polling rates in Hz.
pub const POLL_RATES: &[u32] = &[125, 250, 500, 1000, 2000, 4000, 8000];

/// Returns `true` when `key` is a real physical button (excludes LightEdge,
/// logo segments, and the 8 Control Wheel ring LEDs).
pub fn is_remappable_key(key: &KeyDef) -> bool {
    if key.zone == "edge" || key.zone == "logo" {
        return false;
    }
    if key.zone == "wheel" && key.id != "ctrlwheelb" {
        return false;
    }
    true
}

pub fn format_hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

pub fn parse_hex(raw: &str) -> Option<Rgb> {
    let s = raw.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    Some([
        u8::from_str_radix(&s[0..2], 16).ok()?,
        u8::from_str_radix(&s[2..4], 16).ok()?,
        u8::from_str_radix(&s[4..6], 16).ok()?,
    ])
}

pub fn rgb_to_iced(c: Rgb) -> iced::Color {
    iced::Color::from_rgb8(c[0], c[1], c[2])
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> Rgb {
    let h = h.rem_euclid(1.0);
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

/// Convert RGB (`0..=255`) into `(hue 0..=1, sat 0..=1, val 0..=1)`.
pub fn rgb_to_hsv(rgb: Rgb) -> (f32, f32, f32) {
    let r = f32::from(rgb[0]) / 255.0;
    let g = f32::from(rgb[1]) / 255.0;
    let b = f32::from(rgb[2]) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d < 1e-6 {
        0.0
    } else if (max - r).abs() < 1e-6 {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if (max - g).abs() < 1e-6 {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    let s = if max < 1e-6 { 0.0 } else { d / max };
    (h, s, max)
}

pub fn mix_rgb(a: Rgb, b: Rgb, f: f32) -> Rgb {
    let f = f.clamp(0.0, 1.0);
    std::array::from_fn(|i| (f32::from(a[i]) * (1.0 - f) + f32::from(b[i]) * f).round() as u8)
}

pub fn scale_rgb(c: Rgb, level: f32) -> Rgb {
    let l = level.clamp(0.0, 1.0);
    c.map(|v| (f32::from(v) * l).round() as u8)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EffectKind {
    Off,
    Solid,
    #[default]
    Rainbow,
    Breathing,
    Wave,
    Gradient,
    Pulse,
    Comet,
    Visor,
    Raindrops,
    Reactive,
    Ripple,
    Audio,
    Screen,
    Thermal,
    Load,
    PerKey,
}

impl EffectKind {
    pub const ALL: &'static [EffectKind] = &[
        Self::Off,
        Self::Solid,
        Self::Rainbow,
        Self::Breathing,
        Self::Wave,
        Self::Gradient,
        Self::Pulse,
        Self::Comet,
        Self::Visor,
        Self::Raindrops,
        Self::Reactive,
        Self::Ripple,
        Self::Audio,
        Self::Screen,
        Self::Thermal,
        Self::Load,
        Self::PerKey,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Solid => "Solid",
            Self::Rainbow => "Rainbow",
            Self::Breathing => "Breathing",
            Self::Wave => "Wave",
            Self::Gradient => "Gradient",
            Self::Pulse => "Pulse",
            Self::Comet => "Comet",
            Self::Visor => "Visor",
            Self::Raindrops => "Raindrops",
            Self::Reactive => "Reactive",
            Self::Ripple => "Ripple",
            Self::Audio => "Audio",
            Self::Screen => "Screen",
            Self::Thermal => "Thermal",
            Self::Load => "Load",
            Self::PerKey => "Per-Key",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Off => "Hardware mode",
            Self::Solid => "Static color",
            Self::Rainbow => "Spectrum wave",
            Self::Breathing => "Soft pulse",
            Self::Wave => "Traveling glow",
            Self::Gradient => "Two-tone blend",
            Self::Pulse => "Sharp decay",
            Self::Comet => "Sweeping tail",
            Self::Visor => "Scanner beam",
            Self::Raindrops => "Soft sparkles",
            Self::Reactive => "Key flash",
            Self::Ripple => "Radial wave",
            Self::Audio => "Live spectrum",
            Self::Screen => "Ambilight",
            Self::Thermal => "CPU temp",
            Self::Load => "CPU load",
            Self::PerKey => "Paint keys",
        }
    }

    pub fn accent(self, c1: Rgb) -> Rgb {
        match self {
            Self::Off => [70, 78, 96],
            Self::Rainbow => [167, 139, 250],
            Self::Screen => [0, 210, 255],
            Self::Thermal => [255, 110, 64],
            Self::Load => [52, 211, 153],
            Self::Audio => [0, 229, 255],
            Self::PerKey => [79, 140, 255],
            _ => c1,
        }
    }

    pub fn uses_c1(self) -> bool {
        matches!(
            self,
            Self::Solid
                | Self::Breathing
                | Self::Wave
                | Self::Gradient
                | Self::Pulse
                | Self::Comet
                | Self::Visor
                | Self::Raindrops
                | Self::Reactive
                | Self::Ripple
                | Self::Audio
                | Self::PerKey
        )
    }

    pub fn uses_c2(self) -> bool {
        matches!(
            self,
            Self::Gradient | Self::Visor | Self::Reactive | Self::Ripple | Self::Audio
        )
    }

    pub fn uses_speed(self) -> bool {
        matches!(
            self,
            Self::Rainbow
                | Self::Breathing
                | Self::Wave
                | Self::Pulse
                | Self::Comet
                | Self::Visor
                | Self::Raindrops
                | Self::Reactive
                | Self::Ripple
        )
    }

    pub fn default_speed(self) -> f32 {
        match self {
            Self::Rainbow => 0.2,
            Self::Breathing => 0.5,
            Self::Wave => 0.5,
            Self::Pulse => 0.8,
            Self::Comet => 0.5,
            Self::Visor => 0.4,
            Self::Raindrops => 0.8,
            Self::Reactive => 2.0,
            Self::Ripple => 1.5,
            _ => 0.5,
        }
    }
}

impl std::fmt::Display for EffectKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlendMode {
    #[default]
    Normal,
    Add,
    Multiply,
    Screen,
}

impl BlendMode {
    pub const ALL: &'static [BlendMode] = &[Self::Normal, Self::Add, Self::Multiply, Self::Screen];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Add => "add",
            Self::Multiply => "multiply",
            Self::Screen => "screen",
        }
    }
}

impl std::fmt::Display for BlendMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let label = match self {
            Self::Normal => "Normal",
            Self::Add => "Add",
            Self::Multiply => "Multiply",
            Self::Screen => "Screen",
        };
        f.write_str(label)
    }
}

#[derive(Debug, Clone)]
pub struct LayerDraft {
    pub kind: EffectKind,
    pub c1: Rgb,
    pub opacity: u8,
    pub blend: BlendMode,
    pub mask: String,
}

impl LayerDraft {
    pub fn new(kind: EffectKind, c1: Rgb) -> Self {
        Self {
            kind,
            c1,
            opacity: 100,
            blend: BlendMode::Normal,
            mask: String::new(),
        }
    }

    pub fn to_spec(&self) -> String {
        let base = build_effect_spec(
            self.kind,
            self.c1,
            [0xff, 0x4d, 0x8d],
            self.kind.default_speed(),
            &BTreeMap::new(),
        );
        let mut s = format!("{base}@{}", self.opacity.min(100));
        if self.blend != BlendMode::Normal {
            s.push('~');
            s.push_str(self.blend.as_str());
        }
        let mask = self.mask.trim();
        if !mask.is_empty() {
            s.push('|');
            s.push_str(mask);
        }
        s
    }
}

pub fn build_effect_spec(
    kind: EffectKind,
    c1: Rgb,
    c2: Rgb,
    speed: f32,
    per_key: &BTreeMap<String, Rgb>,
) -> String {
    let sp = format!("{speed:.2}");
    let sp = sp.trim_end_matches('0').trim_end_matches('.');
    match kind {
        EffectKind::Off => "off".into(),
        EffectKind::Solid => format!("static:{}", format_hex(c1)),
        EffectKind::Rainbow => format!("rainbow:{sp}"),
        EffectKind::Breathing => format!("breathing:{}:{sp}", format_hex(c1)),
        EffectKind::Wave => format!("wave:{}:{sp}", format_hex(c1)),
        EffectKind::Gradient => format!("gradient:{}-{}", format_hex(c1), format_hex(c2)),
        EffectKind::Pulse => format!("pulse:{}:{sp}", format_hex(c1)),
        EffectKind::Comet => format!("comet:{}:{sp}", format_hex(c1)),
        EffectKind::Visor => format!("visor:{}-{}:{sp}", format_hex(c1), format_hex(c2)),
        EffectKind::Raindrops => format!("raindrops:{}:{sp}", format_hex(c1)),
        EffectKind::Reactive => format!("reactive:{}-{}:{sp}", format_hex(c1), format_hex(c2)),
        EffectKind::Ripple => format!("ripple:{}-{}:{sp}", format_hex(c1), format_hex(c2)),
        EffectKind::Audio => format!("audio:{}-{}", format_hex(c1), format_hex(c2)),
        EffectKind::Screen => "screen".into(),
        EffectKind::Thermal => "thermal".into(),
        EffectKind::Load => "load".into(),
        EffectKind::PerKey => {
            let body = per_key
                .iter()
                .map(|(k, v)| format!("{k}={}", format_hex(*v)))
                .collect::<Vec<_>>()
                .join(";");
            format!("perkey:{body}")
        }
    }
}

/// Parse a daemon effect spec back into UI state (`(kind, c1, c2, speed, per_key)`).
pub fn parse_effect_spec(spec: &str) -> (EffectKind, Rgb, Rgb, f32, BTreeMap<String, Rgb>) {
    let s = spec.trim();
    let mut c1 = [0x4f, 0x8c, 0xff];
    let c2 = [0xff, 0x4d, 0x8d];
    let mut per_key = BTreeMap::new();

    if s.is_empty() || s == "off" {
        return (EffectKind::Off, c1, c2, 0.5, per_key);
    }
    if s == "screen" {
        return (EffectKind::Screen, c1, c2, 0.5, per_key);
    }
    if s == "thermal" {
        return (EffectKind::Thermal, c1, c2, 0.5, per_key);
    }
    if s == "load" {
        return (EffectKind::Load, c1, c2, 0.5, per_key);
    }
    if let Some(rest) = s.strip_prefix("perkey:") {
        for pair in rest.split(';') {
            if let Some((k, hex)) = pair.split_once('=') {
                if let Some(rgb) = parse_hex(hex) {
                    per_key.insert(k.trim().to_ascii_lowercase(), rgb);
                }
            }
        }
        return (EffectKind::PerKey, c1, c2, 0.5, per_key);
    }
    if s == "rainbow" {
        return (EffectKind::Rainbow, c1, c2, EffectKind::Rainbow.default_speed(), per_key);
    }
    if let Some(sp) = s.strip_prefix("rainbow:") {
        let speed = sp.parse().unwrap_or(EffectKind::Rainbow.default_speed());
        return (EffectKind::Rainbow, c1, c2, speed, per_key);
    }
    if let Some(hex) = s.strip_prefix("static:").or_else(|| s.strip_prefix("solid:")) {
        if let Some(rgb) = parse_hex(hex) {
            c1 = rgb;
        }
        return (EffectKind::Solid, c1, c2, 0.5, per_key);
    }
    if s == "audio" {
        return (EffectKind::Audio, [0x00, 0xe5, 0xff], [0xff, 0x4d, 0x8d], 0.5, per_key);
    }

    let parse_one = |rest: &str, kind: EffectKind| -> (EffectKind, Rgb, Rgb, f32, BTreeMap<String, Rgb>) {
        let (hex, sp) = match rest.split_once(':') {
            Some((h, s)) => (h, s.parse().unwrap_or(kind.default_speed())),
            None => (rest, kind.default_speed()),
        };
        let color = parse_hex(hex).unwrap_or(c1);
        (kind, color, c2, sp, BTreeMap::new())
    };
    let parse_two = |rest: &str, kind: EffectKind| -> (EffectKind, Rgb, Rgb, f32, BTreeMap<String, Rgb>) {
        let (a, b_sp) = rest.split_once('-').unwrap_or((rest, ""));
        let (b, sp) = match b_sp.split_once(':') {
            Some((h, s)) => (h, s.parse().unwrap_or(kind.default_speed())),
            None => (b_sp, kind.default_speed()),
        };
        (
            kind,
            parse_hex(a).unwrap_or(c1),
            parse_hex(b).unwrap_or(c2),
            sp,
            BTreeMap::new(),
        )
    };

    if let Some(r) = s.strip_prefix("breathing:") {
        return parse_one(r, EffectKind::Breathing);
    }
    if let Some(r) = s.strip_prefix("wave:") {
        return parse_one(r, EffectKind::Wave);
    }
    if let Some(r) = s.strip_prefix("pulse:") {
        return parse_one(r, EffectKind::Pulse);
    }
    if let Some(r) = s.strip_prefix("comet:") {
        return parse_one(r, EffectKind::Comet);
    }
    if let Some(r) = s.strip_prefix("raindrops:") {
        return parse_one(r, EffectKind::Raindrops);
    }
    if let Some(r) = s.strip_prefix("gradient:") {
        return parse_two(r, EffectKind::Gradient);
    }
    if let Some(r) = s.strip_prefix("visor:") {
        return parse_two(r, EffectKind::Visor);
    }
    if let Some(r) = s.strip_prefix("reactive:") {
        return parse_two(r, EffectKind::Reactive);
    }
    if let Some(r) = s.strip_prefix("ripple:") {
        return parse_two(r, EffectKind::Ripple);
    }
    if let Some(r) = s.strip_prefix("audio:") {
        return parse_two(r, EffectKind::Audio);
    }
    (EffectKind::Rainbow, c1, c2, 0.2, per_key)
}

/// Concise human-readable summary of a raw daemon effect spec for cards/headers.
pub fn human_effect_summary(spec: &str) -> String {
    let s = spec.trim();
    if s.is_empty() || s == "off" {
        return "Off (Hardware)".into();
    }
    if s.contains(',') {
        let count = s.split(',').count();
        return format!("{count}-Layer Mix");
    }
    if let Some(rest) = s.strip_prefix("perkey:") {
        let n = rest.split(';').filter(|p| p.contains('=')).count();
        return if n == 0 {
            "Per-Key (empty)".into()
        } else {
            format!("Per-Key ({n} keys)")
        };
    }
    let (kind, c1, _, _, _) = parse_effect_spec(s);
    if kind == EffectKind::Solid {
        format!("Solid · {}", format_hex(c1))
    } else {
        kind.label().to_string()
    }
}

/// System/media/desktop/driver actions matching `ckb-rust-daemon`.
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

impl SystemAction {
    pub const ALL: &'static [SystemAction] = &[
        Self::VolumeUp,
        Self::VolumeDown,
        Self::Mute,
        Self::MicMute,
        Self::PlayPause,
        Self::Stop,
        Self::NextTrack,
        Self::PrevTrack,
        Self::ScreenBrightnessUp,
        Self::ScreenBrightnessDown,
        Self::LockScreen,
        Self::Sleep,
        Self::Screenshot,
        Self::Calculator,
        Self::FileManager,
        Self::Mail,
        Self::Search,
        Self::BrowserHome,
        Self::BrowserBack,
        Self::BrowserForward,
        Self::BrowserRefresh,
        Self::ToggleWinLock,
        Self::CycleWheelMode,
        Self::ToggleLighting,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::VolumeUp => "Volume Up",
            Self::VolumeDown => "Volume Down",
            Self::Mute => "Mute Audio",
            Self::MicMute => "Mute Mic",
            Self::PlayPause => "Play / Pause",
            Self::Stop => "Stop Media",
            Self::NextTrack => "Next Track",
            Self::PrevTrack => "Previous Track",
            Self::ScreenBrightnessUp => "Screen Brightness +",
            Self::ScreenBrightnessDown => "Screen Brightness −",
            Self::Sleep => "Sleep",
            Self::LockScreen => "Lock Screen",
            Self::Screenshot => "Screenshot",
            Self::Calculator => "Calculator",
            Self::BrowserHome => "Browser Home",
            Self::BrowserBack => "Browser Back",
            Self::BrowserForward => "Browser Forward",
            Self::BrowserRefresh => "Browser Refresh",
            Self::FileManager => "File Manager",
            Self::Mail => "Mail",
            Self::Search => "Search",
            Self::ToggleWinLock => "Toggle Win-Lock",
            Self::CycleWheelMode => "Cycle Wheel Mode",
            Self::ToggleLighting => "Toggle Lighting",
        }
    }
}

impl std::fmt::Display for SystemAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MacroStep {
    KeyDown { code: u16 },
    KeyUp { code: u16 },
    Delay { ms: u32 },
}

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

impl Action {
    pub fn summary(&self) -> String {
        match self {
            Self::Default => "Default".into(),
            Self::Disabled => "Disabled".into(),
            Self::Key { code } => format!("Key #{code}"),
            Self::Combo { codes } => format!(
                "Combo ({})",
                codes.iter().map(|c| format!("#{c}")).collect::<Vec<_>>().join("+")
            ),
            Self::Macro { steps } => format!("Macro ({} steps)", steps.len()),
            Self::Text { text } => format!("Text: {text}"),
            Self::Command { command } => format!("Cmd: {command}"),
            Self::MouseButton { button } => match button {
                272 => "Left click",
                273 => "Right click",
                274 => "Middle click",
                275 => "Mouse back",
                276 => "Mouse forward",
                _ => "Mouse button",
            }
            .into(),
            Self::MouseScroll { delta } => {
                if *delta >= 0 { "Scroll Up" } else { "Scroll Down" }.into()
            }
            Self::System { action } => action.label().into(),
            Self::SwitchProfile { name } => format!("Profile: {name}"),
            Self::CycleProfile => "Cycle Profiles".into(),
            Self::BrightnessStep { delta } => format!("Brightness {delta:+}%"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActionKind {
    #[default]
    Default,
    System,
    MouseButton,
    MouseScroll,
    Text,
    Command,
    SwitchProfile,
    CycleProfile,
    BrightnessStep,
    Key,
    Disabled,
}

impl ActionKind {
    pub const ALL: &'static [ActionKind] = &[
        Self::Default,
        Self::System,
        Self::Key,
        Self::MouseButton,
        Self::MouseScroll,
        Self::Text,
        Self::Command,
        Self::SwitchProfile,
        Self::CycleProfile,
        Self::BrightnessStep,
        Self::Disabled,
    ];
}

impl std::fmt::Display for ActionKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::Default => "Default (built-in)",
            Self::System => "System & Media",
            Self::Key => "Key / Shortcut",
            Self::MouseButton => "Mouse Click",
            Self::MouseScroll => "Mouse Scroll",
            Self::Text => "Type Text",
            Self::Command => "Run Command",
            Self::SwitchProfile => "Switch Profile",
            Self::CycleProfile => "Cycle Profiles",
            Self::BrightnessStep => "Brightness Step",
            Self::Disabled => "Disabled",
        };
        f.write_str(s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseOption {
    pub code: u16,
    pub label: &'static str,
}

pub const MOUSE_OPTIONS: &[MouseOption] = &[
    MouseOption { code: 272, label: "Left click" },
    MouseOption { code: 273, label: "Right click" },
    MouseOption { code: 274, label: "Middle click" },
    MouseOption { code: 275, label: "Back (Mouse 4)" },
    MouseOption { code: 276, label: "Forward (Mouse 5)" },
];

impl std::fmt::Display for MouseOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label)
    }
}

/// Curated presets for Control Wheel CW/CCW pick lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WheelActionPreset {
    pub label: String,
    pub action: Action,
}

impl std::fmt::Display for WheelActionPreset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

pub fn wheel_action_presets() -> Vec<WheelActionPreset> {
    vec![
        WheelActionPreset { label: "Volume Up".into(), action: Action::System { action: SystemAction::VolumeUp } },
        WheelActionPreset { label: "Volume Down".into(), action: Action::System { action: SystemAction::VolumeDown } },
        WheelActionPreset { label: "Mute Audio".into(), action: Action::System { action: SystemAction::Mute } },
        WheelActionPreset { label: "Brightness +10%".into(), action: Action::BrightnessStep { delta: 10 } },
        WheelActionPreset { label: "Brightness -10%".into(), action: Action::BrightnessStep { delta: -10 } },
        WheelActionPreset { label: "Screen Brightness +".into(), action: Action::System { action: SystemAction::ScreenBrightnessUp } },
        WheelActionPreset { label: "Screen Brightness -".into(), action: Action::System { action: SystemAction::ScreenBrightnessDown } },
        WheelActionPreset { label: "Scroll Up".into(), action: Action::MouseScroll { delta: 1 } },
        WheelActionPreset { label: "Scroll Down".into(), action: Action::MouseScroll { delta: -1 } },
        WheelActionPreset { label: "Next Track".into(), action: Action::System { action: SystemAction::NextTrack } },
        WheelActionPreset { label: "Previous Track".into(), action: Action::System { action: SystemAction::PrevTrack } },
        WheelActionPreset { label: "Play / Pause".into(), action: Action::System { action: SystemAction::PlayPause } },
        WheelActionPreset { label: "Zoom In (Ctrl+=)".into(), action: Action::Combo { codes: vec![29, 13] } },
        WheelActionPreset { label: "Zoom Out (Ctrl+-)".into(), action: Action::Combo { codes: vec![29, 12] } },
        WheelActionPreset { label: "Next Window (Alt+Tab)".into(), action: Action::Combo { codes: vec![56, 15] } },
        WheelActionPreset { label: "Prev Window (Alt+Shift+Tab)".into(), action: Action::Combo { codes: vec![56, 42, 15] } },
        WheelActionPreset { label: "Cycle Profile".into(), action: Action::CycleProfile },
        WheelActionPreset { label: "Disabled".into(), action: Action::Disabled },
    ]
}

pub fn preset_for_action(presets: &[WheelActionPreset], action: &Action) -> WheelActionPreset {
    presets
        .iter()
        .find(|p| &p.action == action)
        .cloned()
        .unwrap_or_else(|| WheelActionPreset {
            label: action.summary(),
            action: action.clone(),
        })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WheelProfile {
    pub id: String,
    pub name: String,
    pub color: Rgb,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub cw: Action,
    pub ccw: Action,
}

fn default_true() -> bool {
    true
}

fn default_active_wheel() -> String {
    "volume".into()
}

pub fn default_wheel_profiles() -> Vec<WheelProfile> {
    vec![
        WheelProfile {
            id: "volume".into(),
            name: "Volume".into(),
            color: [0, 210, 255],
            enabled: true,
            cw: Action::System { action: SystemAction::VolumeUp },
            ccw: Action::System { action: SystemAction::VolumeDown },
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
            cw: Action::System { action: SystemAction::NextTrack },
            ccw: Action::System { action: SystemAction::PrevTrack },
        },
        WheelProfile {
            id: "zoom".into(),
            name: "Zoom".into(),
            color: [255, 140, 40],
            enabled: true,
            cw: Action::Combo { codes: vec![29, 13] },
            ccw: Action::Combo { codes: vec![29, 12] },
        },
        WheelProfile {
            id: "app_switch".into(),
            name: "App Switch".into(),
            color: [255, 77, 141],
            enabled: true,
            cw: Action::Combo { codes: vec![56, 15] },
            ccw: Action::Combo { codes: vec![56, 42, 15] },
        },
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindingsConfig {
    #[serde(default)]
    pub bindings: BTreeMap<String, Action>,
    #[serde(default = "default_wheel_profiles")]
    pub wheel_profiles: Vec<WheelProfile>,
    #[serde(default = "default_active_wheel")]
    pub active_wheel: String,
}

impl Default for BindingsConfig {
    fn default() -> Self {
        Self {
            bindings: BTreeMap::new(),
            wheel_profiles: default_wheel_profiles(),
            active_wheel: default_active_wheel(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DeviceDto {
    pub id: String,
    pub name: String,
    pub protocol: String,
    pub capabilities: String,
}

#[derive(Debug, Clone)]
pub struct ProfileDto {
    pub name: String,
    pub effect: String,
    pub brightness: u8,
}

#[derive(Debug, Clone)]
pub struct DaemonSnapshot {
    pub devices: Vec<DeviceDto>,
    pub active_device: String,
    pub effect: String,
    pub brightness_pct: u8,
    pub app_ver: u32,
    pub bld_ver: u32,
    pub poll_idx: u8,
    pub battery: (u8, u8),
    pub win_lock: bool,
    pub bindings: BindingsConfig,
    pub profiles: Vec<ProfileDto>,
}

#[derive(Debug, Clone)]
pub struct StateChangedEvent {
    pub effect: String,
    pub brightness_pct: u8,
    pub wheel_mode: String,
    pub win_lock: bool,
}

/// Map an `iced::keyboard::Key` to a Linux evdev keycode for shortcut capture.
pub fn iced_key_to_evdev(key: &iced::keyboard::Key) -> Option<u16> {
    use iced::keyboard::key::Named;
    use iced::keyboard::Key;
    match key {
        Key::Character(s) => match s.to_ascii_lowercase().as_str() {
            "a" => Some(30), "b" => Some(48), "c" => Some(46), "d" => Some(32),
            "e" => Some(18), "f" => Some(33), "g" => Some(34), "h" => Some(35),
            "i" => Some(23), "j" => Some(36), "k" => Some(37), "l" => Some(38),
            "m" => Some(50), "n" => Some(49), "o" => Some(24), "p" => Some(25),
            "q" => Some(16), "r" => Some(19), "s" => Some(31), "t" => Some(20),
            "u" => Some(22), "v" => Some(47), "w" => Some(17), "x" => Some(45),
            "y" => Some(21), "z" => Some(44),
            "1" => Some(2), "2" => Some(3), "3" => Some(4), "4" => Some(5),
            "5" => Some(6), "6" => Some(7), "7" => Some(8), "8" => Some(9),
            "9" => Some(10), "0" => Some(11),
            "-" => Some(12), "=" => Some(13), "[" => Some(26), "]" => Some(27),
            ";" => Some(39), "'" => Some(40), "`" => Some(41), "\\" => Some(43),
            "," => Some(51), "." => Some(52), "/" => Some(53),
            _ => None,
        },
        Key::Named(n) => match n {
            Named::Enter => Some(28),
            Named::Escape => Some(1),
            Named::Backspace => Some(14),
            Named::Tab => Some(15),
            Named::Space => Some(57),
            Named::ArrowUp => Some(103),
            Named::ArrowDown => Some(108),
            Named::ArrowLeft => Some(105),
            Named::ArrowRight => Some(106),
            Named::Home => Some(102),
            Named::End => Some(107),
            Named::PageUp => Some(104),
            Named::PageDown => Some(109),
            Named::Insert => Some(110),
            Named::Delete => Some(111),
            Named::F1 => Some(59), Named::F2 => Some(60), Named::F3 => Some(61),
            Named::F4 => Some(62), Named::F5 => Some(63), Named::F6 => Some(64),
            Named::F7 => Some(65), Named::F8 => Some(66), Named::F9 => Some(67),
            Named::F10 => Some(68), Named::F11 => Some(87), Named::F12 => Some(88),
            _ => None,
        },
        _ => None,
    }
}
