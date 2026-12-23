//! GPU-accelerated interactive keyboard and Control Wheel ring canvases.

use std::collections::{BTreeMap, HashSet};

use ckb_devices::keymap::{KeyDef, Keymap};
use iced::alignment;
use iced::mouse;
use iced::widget::canvas::{self, Event, Frame, Geometry, Path, Stroke, Text};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme};

use crate::model::{
    hsv_to_rgb, is_remappable_key, mix_rgb, rgb_to_iced, scale_rgb, EffectKind, Rgb,
};
use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardMode {
    Lighting,
    Keys,
}

#[derive(Debug, Clone)]
pub enum KeyboardEvent {
    LightingSelect(Vec<String>, bool), // (key_ids, additive)
    LightingPaint(String),
    BindSelect(String),
}

#[derive(Default)]
pub struct KeyboardCanvasState {
    hovered: Option<String>,
    drag_start: Option<Point>,
    drag_current: Option<Point>,
    painting: bool,
}

pub struct KeyboardCanvas<'a> {
    pub keymap: &'static Keymap,
    pub mode: KeyboardMode,
    pub effect: EffectKind,
    pub c1: Rgb,
    pub c2: Rgb,
    pub speed: f32,
    pub brightness_pct: u8,
    pub time: f32,
    pub per_key: &'a BTreeMap<String, Rgb>,
    pub selected_keys: &'a HashSet<String>,
    pub brush_enabled: bool,
    pub selected_bind_key: &'a str,
    pub bound_keys: &'a HashSet<String>,
    pub win_lock: bool,
    pub wheel_color: Rgb,
}

impl<'a> KeyboardCanvas<'a> {
    fn layout_rect(&self, bounds: Rectangle) -> (f32, f32, f32) {
        let pad = 16.0;
        let avail_w = (bounds.width - pad * 2.0).max(1.0);
        let avail_h = (bounds.height - pad * 2.0).max(1.0);
        let scale = (avail_w / self.keymap.width).min(avail_h / self.keymap.height);
        let total_w = self.keymap.width * scale;
        let total_h = self.keymap.height * scale;
        let ox = (bounds.width - total_w) * 0.5;
        let oy = (bounds.height - total_h) * 0.5;
        (ox, oy, scale)
    }

    fn key_rect(&self, k: &KeyDef, ox: f32, oy: f32, scale: f32) -> Rectangle {
        Rectangle::new(
            Point::new(ox + k.x * scale, oy + k.y * scale),
            Size::new((k.w * scale).max(2.0), (k.h * scale).max(2.0)),
        )
    }

    fn hit_test(&self, pt: Point, bounds: Rectangle) -> Option<&'static KeyDef> {
        let (ox, oy, scale) = self.layout_rect(bounds);
        self.keymap.keys.iter().find(|k| {
            if self.mode == KeyboardMode::Keys && !is_remappable_key(k) {
                return false;
            }
            self.key_rect(k, ox, oy, scale).contains(pt)
        })
    }

    fn preview_color(&self, k: &KeyDef) -> Rgb {
        if self.mode == KeyboardMode::Keys {
            return [26, 31, 44];
        }
        // Keep low hardware brightness clearly visible in the app preview.
        let dim = 0.48 + 0.52 * (f32::from(self.brightness_pct) / 100.0).clamp(0.0, 1.0);
        let nx = (k.x + k.w * 0.5) / self.keymap.width.max(1.0);
        let ny = (k.y + k.h * 0.5) / self.keymap.height.max(1.0);
        let t = self.time;
        let sp = self.speed.max(0.05);

        let base = match self.effect {
            EffectKind::Off => return [22, 26, 36],
            EffectKind::Solid => self.c1,
            EffectKind::Rainbow => hsv_to_rgb((nx + t * sp).fract(), 0.92, 1.0),
            EffectKind::Breathing => {
                let lvl = ((t * sp * std::f32::consts::TAU).sin() + 1.0) * 0.5;
                scale_rgb(self.c1, lvl.max(0.12))
            }
            EffectKind::Wave => {
                let phase = nx * 2.0 - t * sp;
                let lvl = ((phase * std::f32::consts::TAU).sin() + 1.0) * 0.5;
                scale_rgb(self.c1, lvl.max(0.08))
            }
            EffectKind::Gradient => mix_rgb(self.c1, self.c2, nx),
            EffectKind::Pulse => {
                let p = (t * sp).fract();
                scale_rgb(self.c1, (1.0 - p).powi(3).max(0.06))
            }
            EffectKind::Comet => {
                let head = (t * sp).fract();
                let d = (head - nx).rem_euclid(1.0);
                let lvl = if d <= 0.28 {
                    (1.0 - d / 0.28).powi(2)
                } else {
                    0.06
                };
                scale_rgb(self.c1, lvl)
            }
            EffectKind::Visor => {
                let head = (t * sp).fract();
                let raw = (head - nx).abs();
                let d = raw.min(1.0 - raw);
                if d < 0.22 {
                    let f = d / 0.22;
                    scale_rgb(mix_rgb(self.c1, self.c2, f), (1.0 - f * 0.8).max(0.15))
                } else {
                    [20, 24, 34]
                }
            }
            EffectKind::Raindrops => {
                let hash = ((k.led as f32 * 12.9898 + (t * sp * 3.0).floor() * 78.233).sin()
                    * 43_758.547)
                    .fract()
                    .abs();
                if hash > 0.72 {
                    self.c1
                } else {
                    scale_rgb(self.c1, hash * 0.35)
                }
            }
            EffectKind::Reactive | EffectKind::Ripple => {
                let dist = ((nx - 0.5).powi(2) + (ny - 0.5).powi(2)).sqrt();
                let wave = ((dist * 6.0 - t * sp * 2.0).sin() + 1.0) * 0.5;
                mix_rgb(self.c1, self.c2, wave.powi(3))
            }
            EffectKind::Audio => {
                let band = (nx * 12.0).floor();
                let lvl = ((band * 0.9 + t * 5.0).sin() * 0.5 + 0.5) * 0.9;
                if (1.0 - ny) <= lvl {
                    mix_rgb(self.c1, self.c2, 1.0 - ny)
                } else {
                    [20, 24, 34]
                }
            }
            EffectKind::Screen => hsv_to_rgb((nx * 0.4 + ny * 0.3 + t * 0.08).fract(), 0.75, 0.95),
            EffectKind::Thermal => hsv_to_rgb(0.45 - nx * 0.45, 0.9, 1.0),
            EffectKind::Load => hsv_to_rgb(0.33 - (0.35 + (t * 0.5).sin() * 0.25) * 0.33, 0.9, 1.0),
            EffectKind::PerKey => self.per_key.get(&k.id).copied().unwrap_or([24, 28, 38]),
        };

        // Overlay Win-Lock & Wheel Ring indicators cleanly in Lighting preview.
        if k.id == "lock" && self.win_lock {
            return [255, 35, 35];
        }
        if k.zone == "wheel" && k.id != "ctrlwheelb" {
            return self.wheel_color;
        }
        scale_rgb(base, dim)
    }
}

impl canvas::Program<KeyboardEvent> for KeyboardCanvas<'_> {
    type State = KeyboardCanvasState;

    fn update(
        &self,
        state: &mut Self::State,
        event: Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<KeyboardEvent>) {
        let Some(pos) = cursor.position_in(bounds) else {
            if state.hovered.is_some() {
                state.hovered = None;
            }
            if matches!(event, Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))) {
                state.drag_start = None;
                state.drag_current = None;
                state.painting = false;
            }
            return (canvas::event::Status::Ignored, None);
        };

        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                state.hovered = self.hit_test(pos, bounds).map(|k| k.id.clone());
                if self.mode == KeyboardMode::Lighting && state.painting && self.brush_enabled {
                    if let Some(k) = self.hit_test(pos, bounds) {
                        return (
                            canvas::event::Status::Captured,
                            Some(KeyboardEvent::LightingPaint(k.id.clone())),
                        );
                    }
                }
                if state.drag_start.is_some() {
                    state.drag_current = Some(pos);
                    return (canvas::event::Status::Captured, None);
                }
                (canvas::event::Status::Ignored, None)
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if self.mode == KeyboardMode::Keys {
                    if let Some(k) = self.hit_test(pos, bounds) {
                        return (
                            canvas::event::Status::Captured,
                            Some(KeyboardEvent::BindSelect(k.id.clone())),
                        );
                    }
                    return (canvas::event::Status::Ignored, None);
                }
                if self.brush_enabled {
                    state.painting = true;
                    if let Some(k) = self.hit_test(pos, bounds) {
                        return (
                            canvas::event::Status::Captured,
                            Some(KeyboardEvent::LightingPaint(k.id.clone())),
                        );
                    }
                } else {
                    state.drag_start = Some(pos);
                    state.drag_current = Some(pos);
                }
                (canvas::event::Status::Captured, None)
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.painting = false;
                if let (Some(a), Some(b)) = (state.drag_start.take(), state.drag_current.take()) {
                    let dx = (a.x - b.x).abs();
                    let dy = (a.y - b.y).abs();
                    if dx < 5.0 && dy < 5.0 {
                        if let Some(k) = self.hit_test(b, bounds) {
                            return (
                                canvas::event::Status::Captured,
                                Some(KeyboardEvent::LightingSelect(vec![k.id.clone()], false)),
                            );
                        }
                        return (
                            canvas::event::Status::Captured,
                            Some(KeyboardEvent::LightingSelect(Vec::new(), false)),
                        );
                    }
                    let sel_rect = Rectangle::new(
                        Point::new(a.x.min(b.x), a.y.min(b.y)),
                        Size::new(dx, dy),
                    );
                    let (ox, oy, scale) = self.layout_rect(bounds);
                    let ids: Vec<String> = self
                        .keymap
                        .keys
                        .iter()
                        .filter(|k| sel_rect.intersects(&self.key_rect(k, ox, oy, scale)))
                        .map(|k| k.id.clone())
                        .collect();
                    return (
                        canvas::event::Status::Captured,
                        Some(KeyboardEvent::LightingSelect(ids, false)),
                    );
                }
                (canvas::event::Status::Ignored, None)
            }
            _ => (canvas::event::Status::Ignored, None),
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let (ox, oy, scale) = self.layout_rect(bounds);

        // Outer neutral graphite bezel + recessed dark deck.
        let outer = Path::rounded_rectangle(
            Point::new(ox - 16.0, oy - 16.0),
            Size::new(
                self.keymap.width * scale + 32.0,
                self.keymap.height * scale + 32.0,
            ),
            18.0.into(),
        );
        frame.fill(&outer, Color::from_rgb(0.086, 0.086, 0.102));
        frame.stroke(
            &outer,
            Stroke::default()
                .with_width(1.0)
                .with_color(Color::from_rgba(1.0, 1.0, 1.0, 0.08)),
        );

        let deck = Path::rounded_rectangle(
            Point::new(ox - 9.0, oy - 9.0),
            Size::new(
                self.keymap.width * scale + 18.0,
                self.keymap.height * scale + 18.0,
            ),
            12.0.into(),
        );
        frame.fill(&deck, Color::from_rgb(0.043, 0.043, 0.051));
        frame.stroke(
            &deck,
            Stroke::default()
                .with_width(1.0)
                .with_color(Color::from_rgba(0.0, 0.0, 0.0, 0.7)),
        );

        for k in &self.keymap.keys {
            let rect = self.key_rect(k, ox, oy, scale);
            let bindable = is_remappable_key(k);
            let is_non_bind = self.mode == KeyboardMode::Keys && !bindable;
            let is_selected = match self.mode {
                KeyboardMode::Lighting => self.selected_keys.contains(&k.id),
                KeyboardMode::Keys => k.id == self.selected_bind_key,
            };
            let is_hovered = state.hovered.as_deref() == Some(k.id.as_str());
            let is_bound = self.mode == KeyboardMode::Keys && self.bound_keys.contains(&k.id);

            let radius = if k.zone == "wheel" {
                (rect.width.min(rect.height) * 0.5).into()
            } else if k.zone == "edge" {
                3.0.into()
            } else {
                6.0.into()
            };

            let rgb = self.preview_color(k);
            let mut fill_color = rgb_to_iced(rgb);
            if is_non_bind {
                fill_color.a = 0.16;
            }

            let path = Path::rounded_rectangle(rect.position(), rect.size(), radius);

            // Soft LED underglow on lit keys in Lighting mode.
            let lum = (f32::from(rgb[0]) + f32::from(rgb[1]) + f32::from(rgb[2])) / 765.0;
            if self.mode == KeyboardMode::Lighting && lum > 0.18 && k.zone != "edge" {
                let mut gc = fill_color;
                gc.a = (lum * 0.28).min(0.30);
                frame.fill(
                    &Path::rounded_rectangle(
                        Point::new(rect.x - 2.0, rect.y - 2.0),
                        Size::new(rect.width + 4.0, rect.height + 4.0),
                        radius,
                    ),
                    gc,
                );
            }

            if self.mode == KeyboardMode::Lighting && !is_non_bind {
                if k.zone == "edge" {
                    frame.fill(&path, fill_color);
                } else {
                    // Keycap skirt (darker base) + inset top dish for realistic depth.
                    let base_bg = Color {
                        r: (fill_color.r * 0.22 + 0.045).min(1.0),
                        g: (fill_color.g * 0.22 + 0.052).min(1.0),
                        b: (fill_color.b * 0.22 + 0.072).min(1.0),
                        a: 1.0,
                    };
                    frame.fill(&path, base_bg);

                    let inset = (scale * 0.055).clamp(1.2, 2.4);
                    let top_path = Path::rounded_rectangle(
                        Point::new(rect.x + inset, rect.y + inset * 0.7),
                        Size::new(
                            (rect.width - inset * 2.0).max(1.0),
                            (rect.height - inset * 2.1).max(1.0),
                        ),
                        (radius.top_left - 1.0).max(1.5).into(),
                    );
                    let top_bg = Color {
                        r: (fill_color.r * 0.52 + 0.10).min(1.0),
                        g: (fill_color.g * 0.52 + 0.11).min(1.0),
                        b: (fill_color.b * 0.52 + 0.14).min(1.0),
                        a: 1.0,
                    };
                    frame.fill(&top_path, top_bg);
                    frame.stroke(
                        &path,
                        Stroke::default()
                            .with_width(if is_selected { 2.0 } else { 1.1 })
                            .with_color(if is_selected {
                                theme::ACCENT
                            } else if is_hovered {
                                Color::from_rgba(1.0, 1.0, 1.0, 0.85)
                            } else {
                                Color {
                                    a: 0.72,
                                    ..fill_color
                                }
                            }),
                    );
                }
            } else {
                // Keys mode: calm neutral graphite keycaps with crisp selection state.
                let body = if is_selected {
                    Color::from_rgb(0.11, 0.24, 0.48)
                } else if is_hovered && !is_non_bind {
                    Color::from_rgb(0.16, 0.16, 0.20)
                } else if is_non_bind {
                    Color::from_rgba(0.08, 0.08, 0.10, 0.42)
                } else {
                    Color::from_rgb(0.102, 0.102, 0.122)
                };
                frame.fill(&path, body);

                if !is_non_bind && rect.width > 10.0 && rect.height > 10.0 {
                    let inset = (scale * 0.055).clamp(1.2, 2.2);
                    let top_path = Path::rounded_rectangle(
                        Point::new(rect.x + inset, rect.y + inset * 0.65),
                        Size::new(
                            (rect.width - inset * 2.0).max(1.0),
                            (rect.height - inset * 2.0).max(1.0),
                        ),
                        4.5.into(),
                    );
                    frame.fill(
                        &top_path,
                        if is_selected {
                            Color::from_rgb(0.16, 0.34, 0.64)
                        } else if is_hovered {
                            Color::from_rgb(0.21, 0.21, 0.26)
                        } else {
                            Color::from_rgb(0.145, 0.145, 0.173)
                        },
                    );
                }
                frame.stroke(
                    &path,
                    Stroke::default()
                        .with_width(if is_selected { 1.8 } else { 1.0 })
                        .with_color(if is_selected {
                            theme::ACCENT
                        } else if is_hovered && !is_non_bind {
                            Color::from_rgba(1.0, 1.0, 1.0, 0.50)
                        } else if is_non_bind {
                            Color::from_rgba(1.0, 1.0, 1.0, 0.04)
                        } else {
                            Color::from_rgba(1.0, 1.0, 1.0, 0.10)
                        }),
                );
            }

            if !is_non_bind {
                let display_label: &str = match k.id.as_str() {
                    "light" => "BRI",
                    "lock" => "LOCK",
                    "stop" => "STOP",
                    "prev" => "PREV",
                    "play" => "PLAY",
                    "next" => "NEXT",
                    "up" => "↑",
                    "down" => "↓",
                    "left" => "←",
                    "right" => "→",
                    "ctrlwheelb" => "DIAL",
                    _ => &k.label,
                };
                if !display_label.is_empty() {
                    let font_size = (scale * 0.25).clamp(7.0, 11.0);
                    let label_color = if self.mode == KeyboardMode::Lighting {
                        Color {
                            r: (fill_color.r * 0.35 + 0.65).min(1.0),
                            g: (fill_color.g * 0.35 + 0.65).min(1.0),
                            b: (fill_color.b * 0.35 + 0.65).min(1.0),
                            a: 0.98,
                        }
                    } else if is_selected {
                        Color::WHITE
                    } else {
                        Color::from_rgb(0.84, 0.89, 0.95)
                    };
                    frame.fill_text(Text {
                        content: display_label.to_string(),
                        position: Point::new(rect.x + rect.width * 0.5, rect.y + rect.height * 0.48),
                        color: label_color,
                        font: theme::FONT_SEMIBOLD,
                        size: font_size.into(),
                        horizontal_alignment: alignment::Horizontal::Center,
                        vertical_alignment: alignment::Vertical::Center,
                        ..Text::default()
                    });
                }
            }

            if is_bound {
                let dot = Path::circle(Point::new(rect.x + rect.width - 5.5, rect.y + 5.5), 3.0);
                frame.fill(&dot, theme::EMERALD);
            }
        }

        // Draw marquee selection box while dragging.
        if let (Some(a), Some(b)) = (state.drag_start, state.drag_current) {
            let x = a.x.min(b.x);
            let y = a.y.min(b.y);
            let w = (a.x - b.x).abs();
            let h = (a.y - b.y).abs();
            if w > 3.0 || h > 3.0 {
                let m = Path::rectangle(Point::new(x, y), Size::new(w, h));
                frame.fill(&m, Color::from_rgba(0.31, 0.55, 1.0, 0.16));
                frame.stroke(
                    &m,
                    Stroke::default()
                        .with_width(1.2)
                        .with_color(Color::from_rgba(0.49, 0.69, 1.0, 0.9)),
                );
            }
        }

        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.hovered.is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

/// Circular 8-LED Control Wheel preview for the dedicated Wheel tab.
pub struct WheelRingCanvas {
    pub color: Rgb,
}

impl<M> canvas::Program<M> for WheelRingCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let center = Point::new(bounds.width * 0.5, bounds.height * 0.5);
        let radius = (bounds.width.min(bounds.height) * 0.36).max(24.0);
        let accent = rgb_to_iced(self.color);

        // Ambient glow
        let mut glow = accent;
        glow.a = 0.14;
        frame.fill(&Path::circle(center, radius + 16.0), glow);

        // Outer dial body (neutral graphite)
        let dial = Path::circle(center, radius + 6.0);
        frame.fill(&dial, Color::from_rgb(0.075, 0.075, 0.090));
        frame.stroke(
            &dial,
            Stroke::default()
                .with_width(1.2)
                .with_color(Color::from_rgba(1.0, 1.0, 1.0, 0.09)),
        );

        // 8 illuminated ring segments (clockwise from 12 o'clock)
        for i in 0..8 {
            let angle = (i as f32 / 8.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let px = center.x + angle.cos() * (radius - 6.0);
            let py = center.y + angle.sin() * (radius - 6.0);
            let seg = Path::circle(Point::new(px, py), 7.5);
            frame.fill(&seg, accent);
            let mut halo = accent;
            halo.a = 0.28;
            frame.fill(&Path::circle(Point::new(px, py), 12.0), halo);
        }

        // Center button cap (clean dot — label renders below canvas so it never overflows).
        let inner = Path::circle(center, radius * 0.52);
        frame.fill(&inner, Color::from_rgb(0.110, 0.110, 0.133));
        frame.stroke(
            &inner,
            Stroke::default()
                .with_width(1.2)
                .with_color(Color::from_rgba(1.0, 1.0, 1.0, 0.14)),
        );
        frame.fill(&Path::circle(center, 5.0), accent);

        vec![frame.into_geometry()]
    }
}
