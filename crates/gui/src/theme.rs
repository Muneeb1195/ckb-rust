//! Neutral zinc/obsidian Linear-style design system with Adwaita Sans (Inter 4.0).

use iced::widget::{
    button, checkbox, container, overlay::menu, pick_list, scrollable, slider, text_input,
};
use iced::{font, Border, Color, Font, Shadow, Theme, Vector};

use crate::model::Rgb;

pub const FONT_REGULAR: Font = Font {
    family: font::Family::Name("Adwaita Sans"),
    weight: font::Weight::Normal,
    ..Font::DEFAULT
};
pub const FONT_MEDIUM: Font = Font {
    family: font::Family::Name("Adwaita Sans"),
    weight: font::Weight::Medium,
    ..Font::DEFAULT
};
pub const FONT_SEMIBOLD: Font = Font {
    family: font::Family::Name("Adwaita Sans"),
    weight: font::Weight::Semibold,
    ..Font::DEFAULT
};
pub const FONT_BOLD: Font = Font {
    family: font::Family::Name("Adwaita Sans"),
    weight: font::Weight::Bold,
    ..Font::DEFAULT
};
pub const FONT_MONO: Font = Font {
    family: font::Family::Name("Adwaita Mono"),
    ..Font::MONOSPACE
};

// Pure neutral zinc/obsidian palette (no muddy navy blue)
pub const BG_CANVAS: Color = Color::from_rgb(0.035, 0.035, 0.043); // #09090b
pub const BG_PANEL: Color = Color::from_rgb(0.067, 0.067, 0.078); // #111114
pub const BG_TILE: Color = Color::from_rgb(0.094, 0.094, 0.110); // #18181c
pub const BG_HOVER: Color = Color::from_rgb(0.133, 0.133, 0.157); // #222228

pub const BORDER_SUBTLE: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 0.06 };
pub const BORDER_HOVER: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 0.13 };

pub const TEXT_PRIMARY: Color = Color::from_rgb(0.980, 0.980, 0.980); // #fafafa
pub const TEXT_MUTED: Color = Color::from_rgb(0.631, 0.631, 0.667); // #a1a1aa
pub const TEXT_DIM: Color = Color::from_rgb(0.443, 0.443, 0.478); // #71717a

pub const ACCENT: Color = Color::from_rgb(0.231, 0.510, 0.965); // #3b82f6
pub const ACCENT_SOFT: Color = Color { r: 0.231, g: 0.510, b: 0.965, a: 0.16 };
pub const EMERALD: Color = Color::from_rgb(0.063, 0.725, 0.506); // #10b981
pub const DANGER: Color = Color::from_rgb(0.937, 0.267, 0.267); // #ef4444

pub fn app_theme() -> Theme {
    Theme::custom(
        "ckb-rust zinc".into(),
        iced::theme::Palette {
            background: BG_CANVAS,
            text: TEXT_PRIMARY,
            primary: ACCENT,
            success: EMERALD,
            danger: DANGER,
        },
    )
}

pub fn rail_bar(_: &Theme) -> container::Style {
    container::Style {
        background: Some(BG_PANEL.into()),
        ..Default::default()
    }
}

pub fn inspector_drawer(_: &Theme) -> container::Style {
    container::Style {
        background: Some(BG_PANEL.into()),
        ..Default::default()
    }
}

pub fn divider(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Color::from_rgba(1.0, 1.0, 1.0, 0.065).into()),
        ..Default::default()
    }
}

pub fn card(_: &Theme) -> container::Style {
    container::Style {
        background: Some(BG_PANEL.into()),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 14.0.into(),
        },
        ..Default::default()
    }
}

pub fn recessed_card(_: &Theme) -> container::Style {
    container::Style {
        background: Some(BG_TILE.into()),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

pub fn pill_container(_: &Theme) -> container::Style {
    container::Style {
        background: Some(BG_TILE.into()),
        border: Border {
            color: BORDER_SUBTLE,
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
                Color::from_rgba(0.24, 0.06, 0.07, 0.96)
            } else {
                Color::from_rgba(0.11, 0.11, 0.14, 0.96)
            }
            .into(),
        ),
        border: Border {
            color: if is_err {
                Color::from_rgba(0.94, 0.27, 0.27, 0.45)
            } else {
                BORDER_HOVER
            },
            width: 1.0,
            radius: 10.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.55),
            offset: Vector::new(0.0, 8.0),
            blur_radius: 24.0,
        },
        ..Default::default()
    }
}

pub fn rail_btn(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            Color::from_rgb(0.125, 0.125, 0.153)
        } else if matches!(status, button::Status::Hovered) {
            Color::from_rgba(1.0, 1.0, 1.0, 0.045)
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: Some(bg.into()),
            text_color: if active { TEXT_PRIMARY } else { TEXT_DIM },
            border: Border {
                color: if active { BORDER_SUBTLE } else { Color::TRANSPARENT },
                width: 1.0,
                radius: 10.0.into(),
            },
            ..Default::default()
        }
    }
}

pub fn nav_pill(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            BG_HOVER
        } else if matches!(status, button::Status::Hovered) {
            Color::from_rgba(1.0, 1.0, 1.0, 0.045)
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: Some(bg.into()),
            text_color: if active { TEXT_PRIMARY } else { TEXT_MUTED },
            border: Border {
                color: if active { BORDER_SUBTLE } else { Color::TRANSPARENT },
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        }
    }
}

pub fn effect_card(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            Color::from_rgba(0.231, 0.510, 0.965, 0.14)
        } else if matches!(status, button::Status::Hovered) {
            BG_HOVER
        } else {
            BG_TILE
        };
        button::Style {
            background: Some(bg.into()),
            text_color: if active { TEXT_PRIMARY } else { TEXT_MUTED },
            border: Border {
                color: if active {
                    Color::from_rgba(0.231, 0.510, 0.965, 0.65)
                } else if matches!(status, button::Status::Hovered) {
                    BORDER_HOVER
                } else {
                    Color::TRANSPARENT
                },
                width: 1.0,
                radius: 9.0.into(),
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
            BG_HOVER
        } else {
            BG_TILE
        };
        button::Style {
            background: Some(bg.into()),
            text_color: if active {
                Color::from_rgb(0.66, 0.80, 1.0)
            } else {
                TEXT_MUTED
            },
            border: Border {
                color: if active {
                    Color::from_rgba(0.231, 0.510, 0.965, 0.55)
                } else {
                    Color::TRANSPARENT
                },
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        }
    }
}

pub fn primary_btn(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Color::from_rgb(0.30, 0.56, 0.98),
        button::Status::Pressed => Color::from_rgb(0.18, 0.44, 0.88),
        button::Status::Disabled => Color::from_rgba(0.231, 0.510, 0.965, 0.35),
        _ => ACCENT,
    };
    button::Style {
        background: Some(bg.into()),
        text_color: Color::WHITE,
        border: Border {
            color: Color::from_rgba(1.0, 1.0, 1.0, 0.10),
            width: 1.0,
            radius: 9.0.into(),
        },
        ..Default::default()
    }
}

pub fn ghost_btn(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => BG_HOVER,
        button::Status::Pressed => Color::from_rgb(0.10, 0.10, 0.12),
        _ => BG_TILE,
    };
    button::Style {
        background: Some(bg.into()),
        text_color: TEXT_PRIMARY,
        border: Border {
            color: if matches!(status, button::Status::Hovered) {
                BORDER_HOVER
            } else {
                BORDER_SUBTLE
            },
            width: 1.0,
            radius: 9.0.into(),
        },
        ..Default::default()
    }
}

pub fn danger_btn(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Color::from_rgba(0.94, 0.27, 0.27, 0.26),
        _ => Color::from_rgba(0.94, 0.27, 0.27, 0.14),
    };
    button::Style {
        background: Some(bg.into()),
        text_color: Color::from_rgb(0.99, 0.65, 0.65),
        border: Border {
            color: Color::from_rgba(0.94, 0.27, 0.27, 0.36),
            width: 1.0,
            radius: 9.0.into(),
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
                Color::from_rgba(1.0, 1.0, 1.0, 0.68)
            } else {
                Color::from_rgba(1.0, 1.0, 1.0, 0.18)
            },
            width: if active { 2.0 } else { 1.0 },
            radius: 999.0.into(),
        },
        ..Default::default()
    }
}

pub fn color_dot(rgb: Rgb) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Color::from_rgb8(rgb[0], rgb[1], rgb[2]).into()),
        border: Border {
            color: Color::from_rgba(1.0, 1.0, 1.0, 0.20),
            width: 1.0,
            radius: 999.0.into(),
        },
        ..Default::default()
    }
}

pub fn slider_style(_: &Theme, status: slider::Status) -> slider::Style {
    let hovered = matches!(status, slider::Status::Hovered | slider::Status::Dragged);
    slider::Style {
        rail: slider::Rail {
            backgrounds: (
                ACCENT.into(),
                Color::from_rgb(0.165, 0.165, 0.196).into(),
            ),
            width: 4.0,
            border: Border {
                radius: 999.0.into(),
                ..Default::default()
            },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle {
                radius: if hovered { 7.5 } else { 6.0 },
            },
            background: Color::WHITE.into(),
            border_width: 2.0,
            border_color: ACCENT,
        },
    }
}

pub fn text_input_style(_: &Theme, status: text_input::Status) -> text_input::Style {
    let (border_color, bg) = match status {
        text_input::Status::Focused => (
            Color::from_rgba(0.231, 0.510, 0.965, 0.78),
            Color::from_rgb(0.055, 0.055, 0.067),
        ),
        text_input::Status::Hovered => (BORDER_HOVER, BG_TILE),
        _ => (BORDER_SUBTLE, BG_TILE),
    };
    text_input::Style {
        background: bg.into(),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 9.0.into(),
        },
        icon: TEXT_DIM,
        placeholder: TEXT_DIM,
        value: TEXT_PRIMARY,
        selection: ACCENT_SOFT,
    }
}

pub fn pick_list_style(_: &Theme, status: pick_list::Status) -> pick_list::Style {
    let border_color = match status {
        pick_list::Status::Opened => Color::from_rgba(0.231, 0.510, 0.965, 0.78),
        pick_list::Status::Hovered => BORDER_HOVER,
        _ => BORDER_SUBTLE,
    };
    pick_list::Style {
        text_color: TEXT_PRIMARY,
        placeholder_color: TEXT_DIM,
        handle_color: TEXT_MUTED,
        background: BG_TILE.into(),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 9.0.into(),
        },
    }
}

pub fn pick_list_menu_style(_: &Theme) -> menu::Style {
    menu::Style {
        text_color: TEXT_PRIMARY,
        background: Color::from_rgb(0.102, 0.102, 0.122).into(),
        border: Border {
            color: BORDER_HOVER,
            width: 1.0,
            radius: 10.0.into(),
        },
        selected_text_color: Color::WHITE,
        selected_background: ACCENT_SOFT.into(),
    }
}

pub fn checkbox_style(_: &Theme, status: checkbox::Status) -> checkbox::Style {
    let (checked, hovered) = match status {
        checkbox::Status::Active { is_checked } => (is_checked, false),
        checkbox::Status::Hovered { is_checked } => (is_checked, true),
        checkbox::Status::Disabled { is_checked } => (is_checked, false),
    };
    checkbox::Style {
        background: if checked { ACCENT } else { BG_TILE }.into(),
        icon_color: Color::WHITE,
        border: Border {
            color: if checked {
                ACCENT
            } else if hovered {
                BORDER_HOVER
            } else {
                Color::from_rgba(1.0, 1.0, 1.0, 0.22)
            },
            width: 1.2,
            radius: 5.0.into(),
        },
        text_color: Some(TEXT_PRIMARY),
    }
}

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
                Color::from_rgba(1.0, 1.0, 1.0, 0.22)
            } else {
                Color::from_rgba(1.0, 1.0, 1.0, 0.08)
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
