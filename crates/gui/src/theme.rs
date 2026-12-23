//! Minimalist dark obsidian theme and reusable widget styles for `iced`.

use iced::widget::{button, container};
use iced::{Border, Color, Shadow, Theme, Vector};

use crate::model::Rgb;

pub const BG_CANVAS: Color = Color::from_rgb(0.043, 0.051, 0.071); // #0b0d12
pub const BG_SURFACE: Color = Color::from_rgb(0.075, 0.090, 0.133); // #131722
pub const BG_ELEVATED: Color = Color::from_rgb(0.102, 0.122, 0.176); // #1a1f2d
pub const BG_RECESSED: Color = Color::from_rgb(0.059, 0.071, 0.102); // #0f121a

pub const BORDER_HAIRLINE: Color = Color {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.07,
};
pub const BORDER_STRONG: Color = Color {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.14,
};

pub const TEXT_PRIMARY: Color = Color::from_rgb(0.945, 0.961, 0.976); // #f1f5f9
pub const TEXT_MUTED: Color = Color::from_rgb(0.580, 0.639, 0.722); // #94a3b8
pub const TEXT_DIM: Color = Color::from_rgb(0.392, 0.455, 0.545); // #64748b

pub const ACCENT: Color = Color::from_rgb(0.310, 0.549, 1.0); // #4f8cff
pub const ACCENT_SOFT: Color = Color {
    r: 0.310,
    g: 0.549,
    b: 1.0,
    a: 0.18,
};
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

pub fn header_bar(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Color {
            r: 0.055,
            g: 0.067,
            b: 0.098,
            a: 0.96,
        }
        .into()),
        border: Border {
            color: BORDER_HAIRLINE,
            width: 0.0,
            radius: 0.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
            offset: Vector::new(0.0, 1.0),
            blur_radius: 10.0,
        },
        ..Default::default()
    }
}

pub fn card(_: &Theme) -> container::Style {
    container::Style {
        background: Some(BG_SURFACE.into()),
        border: Border {
            color: BORDER_HAIRLINE,
            width: 1.0,
            radius: 16.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.3),
            offset: Vector::new(0.0, 8.0),
            blur_radius: 24.0,
        },
        ..Default::default()
    }
}

pub fn recessed_card(_: &Theme) -> container::Style {
    container::Style {
        background: Some(BG_RECESSED.into()),
        border: Border {
            color: BORDER_HAIRLINE,
            width: 1.0,
            radius: 14.0.into(),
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

pub fn toast_style(is_err: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(
            if is_err {
                Color::from_rgba(0.35, 0.09, 0.11, 0.96)
            } else {
                Color::from_rgba(0.09, 0.14, 0.22, 0.96)
            }
            .into(),
        ),
        border: Border {
            color: if is_err {
                Color::from_rgba(0.94, 0.27, 0.27, 0.45)
            } else {
                Color::from_rgba(0.31, 0.55, 1.0, 0.4)
            },
            width: 1.0,
            radius: 12.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
            offset: Vector::new(0.0, 6.0),
            blur_radius: 18.0,
        },
        ..Default::default()
    }
}

pub fn nav_pill(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            BG_ELEVATED
        } else if matches!(status, button::Status::Hovered) {
            Color::from_rgba(1.0, 1.0, 1.0, 0.05)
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
            ..Default::default()
        }
    }
}

pub fn chip(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            ACCENT_SOFT
        } else if matches!(status, button::Status::Hovered) {
            Color::from_rgba(1.0, 1.0, 1.0, 0.07)
        } else {
            BG_RECESSED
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
                    Color::from_rgba(0.31, 0.55, 1.0, 0.55)
                } else {
                    BORDER_HAIRLINE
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
        button::Status::Hovered => Color::from_rgb(0.38, 0.60, 1.0),
        button::Status::Pressed => Color::from_rgb(0.25, 0.48, 0.92),
        button::Status::Disabled => Color::from_rgba(0.31, 0.55, 1.0, 0.35),
        _ => ACCENT,
    };
    button::Style {
        background: Some(bg.into()),
        text_color: Color::WHITE,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

pub fn ghost_btn(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Color::from_rgba(1.0, 1.0, 1.0, 0.09),
        button::Status::Pressed => Color::from_rgba(1.0, 1.0, 1.0, 0.05),
        _ => Color::from_rgba(1.0, 1.0, 1.0, 0.04),
    };
    button::Style {
        background: Some(bg.into()),
        text_color: TEXT_PRIMARY,
        border: Border {
            color: BORDER_HAIRLINE,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

pub fn danger_btn(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Color::from_rgba(0.94, 0.27, 0.27, 0.25),
        _ => Color::from_rgba(0.94, 0.27, 0.27, 0.14),
    };
    button::Style {
        background: Some(bg.into()),
        text_color: Color::from_rgb(1.0, 0.65, 0.65),
        border: Border {
            color: Color::from_rgba(0.94, 0.27, 0.27, 0.35),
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
                Color::from_rgba(1.0, 1.0, 1.0, 0.65)
            } else {
                Color::from_rgba(1.0, 1.0, 1.0, 0.20)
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
            color: Color::from_rgba(1.0, 1.0, 1.0, 0.22),
            width: 1.0,
            radius: 999.0.into(),
        },
        ..Default::default()
    }
}
