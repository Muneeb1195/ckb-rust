//! Smooth 2D HSV color picker canvas (Saturation/Value square + Hue bar).

use iced::mouse;
use iced::widget::canvas::{self, Event, Frame, Geometry, Path, Stroke};
use iced::widget::{button, column, container, row, text, text_input, Space};
use iced::{Alignment, Color, Element, Length, Point, Rectangle, Renderer, Size, Theme};

use crate::model::{hsv_to_rgb, rgb_to_hsv, Rgb, SWATCHES};
use crate::theme;

const HUE_BAR_HEIGHT: f32 = 14.0;
const GAP: f32 = 10.0;

#[derive(Default)]
pub struct HsvPickerState {
    dragging_sv: bool,
    dragging_hue: bool,
}

pub struct HsvPickerCanvas {
    pub color: Rgb,
}

impl HsvPickerCanvas {
    fn sv_rect(bounds: Rectangle) -> Rectangle {
        let h = (bounds.height - HUE_BAR_HEIGHT - GAP).max(32.0);
        Rectangle::new(Point::ORIGIN, Size::new(bounds.width.max(32.0), h))
    }

    fn hue_rect(bounds: Rectangle) -> Rectangle {
        let sv = Self::sv_rect(bounds);
        Rectangle::new(Point::new(0.0, sv.height + GAP), Size::new(bounds.width.max(32.0), HUE_BAR_HEIGHT))
    }

    fn sample_sv(&self, pt: Point, sv: Rectangle) -> Rgb {
        let (h, _, _) = rgb_to_hsv(self.color);
        let s = ((pt.x - sv.x) / sv.width).clamp(0.0, 1.0);
        let v = (1.0 - (pt.y - sv.y) / sv.height).clamp(0.0, 1.0);
        hsv_to_rgb(h, s, v)
    }

    fn sample_hue(&self, pt: Point, hue_r: Rectangle) -> Rgb {
        let (_, s, v) = rgb_to_hsv(self.color);
        let h = ((pt.x - hue_r.x) / hue_r.width).clamp(0.0, 0.999);
        hsv_to_rgb(h, s.max(0.01), v.max(0.05))
    }
}

impl canvas::Program<Rgb> for HsvPickerCanvas {
    type State = HsvPickerState;

    fn update(
        &self,
        state: &mut Self::State,
        event: Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<Rgb>) {
        let sv = Self::sv_rect(bounds);
        let hue_r = Self::hue_rect(bounds);

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_in(bounds) {
                    if sv.contains(pos) {
                        state.dragging_sv = true;
                        return (canvas::event::Status::Captured, Some(self.sample_sv(pos, sv)));
                    }
                    if hue_r.contains(pos) {
                        state.dragging_hue = true;
                        return (canvas::event::Status::Captured, Some(self.sample_hue(pos, hue_r)));
                    }
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if state.dragging_sv || state.dragging_hue {
                    if let Some(pos) = cursor.position_from(bounds.position()) {
                        if state.dragging_sv {
                            return (canvas::event::Status::Captured, Some(self.sample_sv(pos, sv)));
                        }
                        if state.dragging_hue {
                            return (canvas::event::Status::Captured, Some(self.sample_hue(pos, hue_r)));
                        }
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.dragging_sv || state.dragging_hue =>
            {
                state.dragging_sv = false;
                state.dragging_hue = false;
                return (canvas::event::Status::Captured, None);
            }
            _ => {}
        }
        (canvas::event::Status::Ignored, None)
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let sv = Self::sv_rect(bounds);
        let hue_r = Self::hue_rect(bounds);
        let (h, s, v) = rgb_to_hsv(self.color);

        // Smooth 2D Saturation x Value grid
        const COLS: usize = 32;
        const ROWS: usize = 20;
        let cw = sv.width / COLS as f32;
        let ch = sv.height / ROWS as f32;
        for row in 0..ROWS {
            let val = 1.0 - (row as f32 + 0.5) / ROWS as f32;
            for col in 0..COLS {
                let sat = (col as f32 + 0.5) / COLS as f32;
                let rgb = hsv_to_rgb(h, sat, val);
                frame.fill_rectangle(
                    Point::new(col as f32 * cw, row as f32 * ch),
                    Size::new(cw + 0.75, ch + 0.75),
                    Color::from_rgb8(rgb[0], rgb[1], rgb[2]),
                );
            }
        }
        frame.stroke(
            &Path::rectangle(sv.position(), sv.size()),
            Stroke::default()
                .with_width(1.0)
                .with_color(Color::from_rgba(1.0, 1.0, 1.0, 0.14)),
        );

        // SV crosshair handle
        let hx = sv.x + s * sv.width;
        let hy = sv.y + (1.0 - v) * sv.height;
        frame.fill(&Path::circle(Point::new(hx, hy), 6.5), Color::from_rgb8(self.color[0], self.color[1], self.color[2]));
        frame.stroke(
            &Path::circle(Point::new(hx, hy), 6.5),
            Stroke::default().with_width(2.0).with_color(Color::WHITE),
        );

        // Rainbow Hue bar
        const HSTEPS: usize = 48;
        let hw = hue_r.width / HSTEPS as f32;
        for i in 0..HSTEPS {
            let rgb = hsv_to_rgb(i as f32 / HSTEPS as f32, 1.0, 1.0);
            frame.fill_rectangle(
                Point::new(i as f32 * hw, hue_r.y),
                Size::new(hw + 0.75, hue_r.height),
                Color::from_rgb8(rgb[0], rgb[1], rgb[2]),
            );
        }
        frame.stroke(
            &Path::rounded_rectangle(hue_r.position(), hue_r.size(), 4.0.into()),
            Stroke::default()
                .with_width(1.0)
                .with_color(Color::from_rgba(1.0, 1.0, 1.0, 0.15)),
        );

        // Hue thumb
        let tx = hue_r.x + h * hue_r.width;
        let ty = hue_r.y + hue_r.height * 0.5;
        let thumb_rgb = hsv_to_rgb(h, 1.0, 1.0);
        frame.fill(&Path::circle(Point::new(tx, ty), 7.5), Color::from_rgb8(thumb_rgb[0], thumb_rgb[1], thumb_rgb[2]));
        frame.stroke(
            &Path::circle(Point::new(tx, ty), 7.5),
            Stroke::default().with_width(2.2).with_color(Color::WHITE),
        );

        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if let Some(pos) = cursor.position_in(bounds) {
            if Self::sv_rect(bounds).contains(pos) || Self::hue_rect(bounds).contains(pos) {
                return mouse::Interaction::Crosshair;
            }
        }
        mouse::Interaction::default()
    }
}

/// Complete reusable color picker widget: 2D SV square + hue bar + swatches + hex input.
pub fn color_picker<'a, M: Clone + 'a>(
    color: Rgb,
    hex_val: &'a str,
    height: f32,
    on_rgb: impl Fn(Rgb) -> M + 'a + Copy,
    on_hex: impl Fn(String) -> M + 'a,
) -> Element<'a, M> {
    let mut swatches = row![].spacing(6).align_y(Alignment::Center);
    for &sw in SWATCHES {
        swatches = swatches.push(
            button(Space::new(0, 0))
                .width(19)
                .height(19)
                .style(theme::swatch_btn(sw, sw == color))
                .on_press(on_rgb(sw)),
        );
    }

    let picker = Element::from(
        iced::widget::canvas(HsvPickerCanvas { color })
            .width(Length::Fill)
            .height(Length::Fixed(height)),
    )
    .map(on_rgb);

    column![
        picker,
        swatches,
        row![
            container(Space::new(18, 18)).style(theme::color_dot(color)),
            text_input("#4f8cff", hex_val)
                .on_input(on_hex)
                .font(theme::FONT_MONO)
                .style(theme::text_input_style)
                .width(96)
                .size(12)
                .padding([6, 10]),
            Space::with_width(Length::Fill),
            text(format!("{}, {}, {}", color[0], color[1], color[2]))
                .size(11)
                .font(theme::FONT_MONO)
                .color(theme::TEXT_DIM),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(10)
    .into()
}
