//! Cohesive dark obsidian design system with custom styles for every `iced` widget.

use iced::widget::{button, checkbox, container, overlay::menu, pick_list, scrollable, slider, text_input};
use iced::{font, Background, Border, Color, Font, Gradient, Radians, Shadow, Theme, Vector};

use crate::model::Rgb;

pub const FONT_SEMIBOLD: Font = Font {
    weight: font::Weight::Semibold,
    ..Font::DEFAULT
};
pub const FONT_BOLD: Font = Font {
    weight: font::Weight::Bold,
    ..Font::DEFAULT
};
pub const FONT_MONO: Font = Font::MONOSPACE;

pub const BG_CANVAS: Color = Color::from_rgb(0.039, 0.047, 0.067); // #0a0c11
pub const BG_ELEVATED: Color = Color::from_rgb(0.110, 0.137, 0.200); // #1c2333
pub const BG_RECESSED: Color = Color::from_rgb(0.047, 0.059, 0.086); // #0c0f16

pub const BORDER_HAIRLINE: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 0.045 };
pub const BORDER_STRONG: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 0.11 };

pub const TEXT_PRIMARY: Color = Color::from_rgb(0.949, 0.965, 0.984); // #f2f6fb
pub const TEXT_MUTED: Color = Color::from_rgb(0.588, 0.651, 0.741); // #96a6bd
pub const TEXT_DIM: Color = Color::from_rgb(0.388, 0.455, 0.553); // #63748d

pub const ACCENT: Color = Color::from_rgb(0.310, 0.549, 1.0); // #4f8cff
pub const ACCENT_SOFT: Color = Color { r: 0.310, g: 0.549, b: 1.0, a: 0.16 };
pub const EMERALD: Color = Color::from_rgb(0.204, 0.827, 0.600); // #34d399
pub const DANGER: Color = Color::from_rgb(0.937, 0.267, 0.267); // #ef4444

pub fn app_theme() -> Theme {
    Theme::custom(
        "ckb-rust obsidian".into(),
        iced::theme::Palette {
            background: BG_CANVAS,
            text: TEXT_PRIMARY,
            primary: ACCENT,
            success: EMERALD,
            danger: DANGER,
        },
    )
}

fn vertical_gradient(top: Color, bottom: Color) -> Background {
    Gradient::Linear(
        iced::gradient::Linear::new(Radians(std::f32::consts::PI))
            .add_stop(0.0, top)
            .add_stop(1.0, bottom),
    )
    .into()
}

pub fn header_bar(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Color::from_rgba(0.047, 0.059, 0.086, 0.98).into()),
        border: Border {
            color: BORDER_HAIRLINE,
            width: 0.0,
            radius: 0.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
            offset: Vector::new(0.0, 2.0),
            blur_radius: 14.0,
        },
        ..Default::default()
    }
}

pub fn card(_: &Theme) -> container::Style {
    container::Style {
        background: Some(vertical_gradient(
            Color::from_rgb(0.086, 0.106, 0.153),
            Color::from_rgb(0.063, 0.078, 0.114),
        )),
        border: Border {
            color: BORDER_HAIRLINE,
            width: 1.0,
            radius: 18.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
            offset: Vector::new(0.0, 10.0),
            blur_radius: 28.0,
        },
        ..Default::default()
    }
}

pub fn recessed_card(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Color::from_rgb(0.090, 0.110, 0.165).into()),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 12.0.into(),
        },
        ..Default::default()
    }
}

pub fn pill_container(_: &Theme) -> container::Style {
    container::Style {
        background: Some(BG_RECESSED.into()),
        border: Border {
            color: BORDER_HAIRLINE,
            width: 1.0,
            radius: 999.0.into(),
        },
        ..Default::default()
    }
}

pub fn accent_bar(rgb: Rgb) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Color::from_rgb8(rgb[0], rgb[1], rgb[2]).into()),
        border: Border {
            radius: 999.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn toast_style(is_err: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(
            if is_err {
                Color::from_rgba(0.32, 0.08, 0.10, 0.96)
            } else {
                Color::from_rgba(0.09, 0.14, 0.23, 0.96)
            }
            .into(),
        ),
        border: Border {
            color: if is_err {
                Color::from_rgba(0.94, 0.27, 0.27, 0.50)
            } else {
                Color::from_rgba(0.31, 0.55, 1.0, 0.45)
            },
            width: 1.0,
            radius: 12.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.50),
            offset: Vector::new(0.0, 8.0),
            blur_radius: 22.0,
        },
        ..Default::default()
    }
}

pub fn nav_pill(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            BG_ELEVATED
        } else if matches!(status, button::Status::Hovered) {
            Color::from_rgba(1.0, 1.0, 1.0, 0.055)
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: Some(bg.into()),
            text_color: if active { TEXT_PRIMARY } else { TEXT_MUTED },
            border: Border {
                color: if active { BORDER_STRONG } else { Color::TRANSPARENT },
                width: 1.0,
                radius: 999.0.into(),
            },
            shadow: if active {
                Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.3),
                    offset: Vector::new(0.0, 2.0),
                    blur_radius: 6.0,
                }
            } else {
                Shadow::default()
            },
        }
    }
}

pub fn effect_card(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            vertical_gradient(
                Color::from_rgb(0.118, 0.172, 0.290),
                Color::from_rgb(0.090, 0.129, 0.220),
            )
        } else if matches!(status, button::Status::Hovered) {
            Color::from_rgb(0.114, 0.141, 0.208).into()
        } else {
            Color::from_rgb(0.090, 0.110, 0.165).into()
        };
        button::Style {
            background: Some(bg),
            text_color: if active { TEXT_PRIMARY } else { TEXT_MUTED },
            border: Border {
                color: if active {
                    Color::from_rgba(0.31, 0.55, 1.0, 0.72)
                } else if matches!(status, button::Status::Hovered) {
                    BORDER_STRONG
                } else {
                    Color::TRANSPARENT
                },
                width: 1.0,
                radius: 12.0.into(),
            },
            ..Default::default()
        }
    }
}

pub fn chip(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            ACCENT_SOFT
        } else if matches!(status, button::Status::Hovered) {
            Color::from_rgb(0.125, 0.153, 0.220)
        } else {
            Color::from_rgb(0.094, 0.114, 0.169)
        };
        button::Style {
            background: Some(bg.into()),
            text_color: if active {
                Color::from_rgb(0.84, 0.91, 1.0)
            } else {
                TEXT_MUTED
            },
            border: Border {
                color: if active {
                    Color::from_rgba(0.31, 0.55, 1.0, 0.60)
                } else if matches!(status, button::Status::Hovered) {
                    BORDER_STRONG
                } else {
                    Color::TRANSPARENT
                },
                width: 1.0,
                radius: 10.0.into(),
            },
            ..Default::default()
        }
    }
}

pub fn primary_btn(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Color::from_rgb(0.38, 0.61, 1.0),
        button::Status::Pressed => Color::from_rgb(0.24, 0.47, 0.90),
        button::Status::Disabled => Color::from_rgba(0.31, 0.55, 1.0, 0.35),
        _ => ACCENT,
    };
    button::Style {
        background: Some(bg.into()),
        text_color: Color::WHITE,
        border: Border {
            color: Color::from_rgba(1.0, 1.0, 1.0, 0.14),
            width: 1.0,
            radius: 10.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.31, 0.55, 1.0, 0.25),
            offset: Vector::new(0.0, 3.0),
            blur_radius: 10.0,
        },
    }
}

pub fn ghost_btn(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Color::from_rgba(1.0, 1.0, 1.0, 0.10),
        button::Status::Pressed => Color::from_rgba(1.0, 1.0, 1.0, 0.05),
        _ => Color::from_rgba(1.0, 1.0, 1.0, 0.045),
    };
    button::Style {
        background: Some(bg.into()),
        text_color: TEXT_PRIMARY,
        border: Border {
            color: if matches!(status, button::Status::Hovered) {
                BORDER_STRONG
            } else {
                BORDER_HAIRLINE
            },
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

pub fn danger_btn(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Color::from_rgba(0.94, 0.27, 0.27, 0.28),
        _ => Color::from_rgba(0.94, 0.27, 0.27, 0.15),
    };
    button::Style {
        background: Some(bg.into()),
        text_color: Color::from_rgb(1.0, 0.68, 0.68),
        border: Border {
            color: Color::from_rgba(0.94, 0.27, 0.27, 0.42),
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

pub fn swatch_btn(rgb: Rgb, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(Color::from_rgb8(rgb[0], rgb[1], rgb[2]).into()),
        text_color: Color::TRANSPARENT,
        border: Border {
            color: if active {
                Color::WHITE
            } else if matches!(status, button::Status::Hovered) {
                Color::from_rgba(1.0, 1.0, 1.0, 0.72)
            } else {
                Color::from_rgba(1.0, 1.0, 1.0, 0.20)
            },
            width: if active { 2.2 } else { 1.0 },
            radius: 999.0.into(),
        },
        ..Default::default()
    }
}

pub fn color_dot(rgb: Rgb) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Color::from_rgb8(rgb[0], rgb[1], rgb[2]).into()),
        border: Border {
            color: Color::from_rgba(1.0, 1.0, 1.0, 0.22),
            width: 1.0,
            radius: 999.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba8(rgb[0], rgb[1], rgb[2], 0.42),
            offset: Vector::new(0.0, 0.0),
            blur_radius: 8.0,
        },
        ..Default::default()
    }
}

/// Slim pill slider with cobalt fill and white circular handle.
pub fn slider_style(_: &Theme, status: slider::Status) -> slider::Style {
    let hovered = matches!(status, slider::Status::Hovered | slider::Status::Dragged);
    slider::Style {
        rail: slider::Rail {
            backgrounds: (
                ACCENT.into(),
                Color::from_rgb(0.133, 0.165, 0.231).into(),
            ),
            width: 5.0,
            border: Border {
                radius: 999.0.into(),
                ..Default::default()
            },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle {
                radius: if hovered { 8.0 } else { 6.5 },
            },
            background: Color::WHITE.into(),
            border_width: 2.0,
            border_color: ACCENT,
        },
    }
}

/// Sleek recessed text input with cobalt focus ring.
pub fn text_input_style(_: &Theme, status: text_input::Status) -> text_input::Style {
    let (border_color, bg) = match status {
        text_input::Status::Focused => (Color::from_rgba(0.31, 0.55, 1.0, 0.80), Color::from_rgb(0.055, 0.071, 0.106)),
        text_input::Status::Hovered => (BORDER_STRONG, BG_RECESSED),
        _ => (BORDER_HAIRLINE, BG_RECESSED),
    };
    text_input::Style {
        background: bg.into(),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 10.0.into(),
        },
        icon: TEXT_DIM,
        placeholder: TEXT_DIM,
        value: TEXT_PRIMARY,
        selection: ACCENT_SOFT,
    }
}

/// Flat dark dropdown trigger matching text inputs.
pub fn pick_list_style(_: &Theme, status: pick_list::Status) -> pick_list::Style {
    let border_color = match status {
        pick_list::Status::Opened => Color::from_rgba(0.31, 0.55, 1.0, 0.80),
        pick_list::Status::Hovered => BORDER_STRONG,
        _ => BORDER_HAIRLINE,
    };
    pick_list::Style {
        text_color: TEXT_PRIMARY,
        placeholder_color: TEXT_DIM,
        handle_color: TEXT_MUTED,
        background: BG_RECESSED.into(),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 10.0.into(),
        },
    }
}

/// Elevated dark dropdown menu overlay.
pub fn pick_list_menu_style(_: &Theme) -> menu::Style {
    menu::Style {
        text_color: TEXT_PRIMARY,
        background: Color::from_rgb(0.086, 0.106, 0.157).into(),
        border: Border {
            color: BORDER_STRONG,
            width: 1.0,
            radius: 12.0.into(),
        },
        selected_text_color: Color::WHITE,
        selected_background: Color::from_rgba(0.31, 0.55, 1.0, 0.28).into(),
    }
}

/// Rounded minimalist checkbox.
pub fn checkbox_style(_: &Theme, status: checkbox::Status) -> checkbox::Style {
    let (checked, hovered) = match status {
        checkbox::Status::Active { is_checked } => (is_checked, false),
        checkbox::Status::Hovered { is_checked } => (is_checked, true),
        checkbox::Status::Disabled { is_checked } => (is_checked, false),
    };
    checkbox::Style {
        background: if checked { ACCENT } else { BG_RECESSED }.into(),
        icon_color: Color::WHITE,
        border: Border {
            color: if checked {
                ACCENT
            } else if hovered {
                BORDER_STRONG
            } else {
                Color::from_rgba(1.0, 1.0, 1.0, 0.22)
            },
            width: 1.2,
            radius: 5.0.into(),
        },
        text_color: Some(TEXT_PRIMARY),
    }
}

/// Ultra-thin dark translucent scrollbar.
pub fn scrollable_style(_: &Theme, status: scrollable::Status) -> scrollable::Style {
    let active = matches!(
        status,
        scrollable::Status::Hovered { .. } | scrollable::Status::Dragged { .. }
    );
    let rail = scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            color: if active {
                Color::from_rgba(1.0, 1.0, 1.0, 0.24)
            } else {
                Color::from_rgba(1.0, 1.0, 1.0, 0.10)
            },
            border: Border {
                radius: 999.0.into(),
                ..Default::default()
            },
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
    }
}
