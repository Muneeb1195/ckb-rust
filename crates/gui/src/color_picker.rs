//! Smooth GPU-gradient 2D HSV color picker canvas (SV square + Hue bar).

use iced::mouse;
use iced::widget::canvas::{self, gradient, Event, Frame, Geometry, Path, Stroke};
use iced::widget::{button, column, container, row, text, text_input, Space};
use iced::{Alignment, Color, Element, Length, Point, Rectangle, Renderer, Size, Theme};

use crate::model::{hsv_to_rgb, rgb_to_hsv, Rgb, SWATCHES};
use crate::theme;

const PAD: f32 = 8.0;
const HUE_BAR_HEIGHT: f32 = 14.0;
const GAP: f32 = 12.0;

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
        let w = (bounds.width - PAD * 2.0).max(32.0);
        let h = (bounds.height - PAD * 2.0 - HUE_BAR_HEIGHT - GAP).max(32.0);
        Rectangle::new(Point::new(PAD, PAD), Size::new(w, h))
    }

    fn hue_rect(bounds: Rectangle) -> Rectangle {
        let sv = Self::sv_rect(bounds);
        Rectangle::new(
            Point::new(PAD, sv.y + sv.height + GAP),
            Size::new(sv.width, HUE_BAR_HEIGHT),
        )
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
        let pure_rgb = hsv_to_rgb(h, 1.0, 1.0);
        let pure_color = Color::from_rgb8(pure_rgb[0], pure_rgb[1], pure_rgb[2]);

        // Smooth GPU SV square: horizontal White -> Pure Hue, then vertical Transparent -> Black.
        let sv_path = Path::rounded_rectangle(sv.position(), sv.size(), 10.0.into());
        let sat_grad = gradient::Linear::new(
            Point::new(sv.x, sv.y),
            Point::new(sv.x + sv.width, sv.y),
        )
        .add_stop(0.0, Color::WHITE)
        .add_stop(1.0, pure_color);
        frame.fill(&sv_path, sat_grad);

        let val_grad = gradient::Linear::new(
            Point::new(sv.x, sv.y),
            Point::new(sv.x, sv.y + sv.height),
        )
        .add_stop(0.0, Color::TRANSPARENT)
        .add_stop(1.0, Color::BLACK);
        frame.fill(&sv_path, val_grad);

        frame.stroke(
            &sv_path,
            Stroke::default()
                .with_width(1.0)
                .with_color(Color::from_rgba(1.0, 1.0, 1.0, 0.12)),
        );

        // SV crosshair handle (dark outer ring + white inner ring for universal contrast).
        let hx = sv.x + s * sv.width;
        let hy = sv.y + (1.0 - v) * sv.height;
        frame.fill(
            &Path::circle(Point::new(hx, hy), 7.0),
            Color::from_rgb8(self.color[0], self.color[1], self.color[2]),
        );
        frame.stroke(
            &Path::circle(Point::new(hx, hy), 8.2),
            Stroke::default()
                .with_width(1.5)
                .with_color(Color::from_rgba(0.0, 0.0, 0.0, 0.55)),
        );
        frame.stroke(
            &Path::circle(Point::new(hx, hy), 7.0),
            Stroke::default().with_width(2.0).with_color(Color::WHITE),
        );

        // Smooth GPU rainbow Hue bar.
        let hue_path = Path::rounded_rectangle(hue_r.position(), hue_r.size(), 7.0.into());
        let hue_grad = gradient::Linear::new(
            Point::new(hue_r.x, hue_r.y),
            Point::new(hue_r.x + hue_r.width, hue_r.y),
        )
        .add_stop(0.0, Color::from_rgb8(255, 0, 0))
        .add_stop(1.0 / 6.0, Color::from_rgb8(255, 255, 0))
        .add_stop(2.0 / 6.0, Color::from_rgb8(0, 255, 0))
        .add_stop(3.0 / 6.0, Color::from_rgb8(0, 255, 255))
        .add_stop(4.0 / 6.0, Color::from_rgb8(0, 0, 255))
        .add_stop(5.0 / 6.0, Color::from_rgb8(255, 0, 255))
        .add_stop(1.0, Color::from_rgb8(255, 0, 0));
        frame.fill(&hue_path, hue_grad);

        // Hue thumb (dark outer ring + white inner ring).
        let tx = hue_r.x + h * hue_r.width;
        let ty = hue_r.y + hue_r.height * 0.5;
        frame.fill(&Path::circle(Point::new(tx, ty), 8.0), pure_color);
        frame.stroke(
            &Path::circle(Point::new(tx, ty), 9.2),
            Stroke::default()
                .with_width(1.5)
                .with_color(Color::from_rgba(0.0, 0.0, 0.0, 0.55)),
        );
        frame.stroke(
            &Path::circle(Point::new(tx, ty), 8.0),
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

/// Complete reusable color picker widget: 2D GPU SV square + hue bar + swatches + hex input.
pub fn color_picker<'a, M: Clone + 'a>(
    color: Rgb,
    hex_val: &'a str,
    height: f32,
    on_rgb: impl Fn(Rgb) -> M + 'a + Copy,
    on_hex: impl Fn(String) -> M + 'a,
) -> Element<'a, M> {
    let mut swatches = row![].spacing(7).align_y(Alignment::Center);
    for &sw in SWATCHES {
        swatches = swatches.push(
            button(Space::new(0, 0))
                .width(20)
                .height(20)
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
