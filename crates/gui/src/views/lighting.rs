//! Lighting view: full-bleed keyboard stage + docked 330px right inspector.

use iced::widget::{
    button, canvas, column, container, pick_list, row, scrollable, slider, text, text_input, Space,
};
use iced::{Alignment, Element, Length};

use crate::color_picker::color_picker;
use crate::icons;
use crate::keyboard::{KeyboardCanvas, KeyboardMode};
use crate::model::{BlendMode, EffectKind};
use crate::theme;
use crate::{App, Message};

pub fn view(app: &App) -> Element<'_, Message> {
    let kb_canvas = canvas(KeyboardCanvas {
        keymap: app.keymap,
        mode: KeyboardMode::Lighting,
        effect: app.effect_kind,
        c1: app.color1,
        c2: app.color2,
        speed: app.speed,
        brightness_pct: app.brightness_pct,
        time: app.anim_time,
        per_key: &app.per_key,
        selected_keys: &app.selected_keys,
        brush_enabled: app.brush_enabled,
        selected_bind_key: &app.selected_bind_key,
        bound_keys: &app.bound_keys,
        win_lock: app.win_lock,
        wheel_color: app.active_wheel_color(),
    })
    .width(Length::Fill)
    .height(Length::Fill);

    let top_bar = row![
        container(Space::new(10, 10))
            .style(theme::color_dot(app.effect_kind.accent(app.color1))),
        text(app.effect_kind.label())
            .size(16)
            .font(theme::FONT_SEMIBOLD)
            .color(theme::TEXT_PRIMARY),
        text(app.effect_kind.subtitle())
            .size(12.5)
            .color(theme::TEXT_DIM),
        Space::with_width(Length::Fill),
        button(
            row![
                icons::icon(
                    if app.brush_enabled {
                        icons::BRUSH
                    } else {
                        icons::CURSOR
                    },
                    14.0,
                    if app.brush_enabled {
                        theme::ACCENT
                    } else {
                        theme::TEXT_MUTED
                    },
                ),
                text(if app.brush_enabled { "Brush" } else { "Select" })
                    .size(12)
                    .font(theme::FONT_MEDIUM),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .style(theme::chip(app.brush_enabled))
        .padding([6, 12])
        .on_press(Message::ToggleBrush),
        if !app.selected_keys.is_empty() {
            Element::from(
                button(
                    text(format!("Paint {}", app.selected_keys.len()))
                        .size(12)
                        .font(theme::FONT_MEDIUM),
                )
                .style(theme::primary_btn)
                .padding([6, 12])
                .on_press(Message::PaintSelectedKeys),
            )
        } else {
            Space::new(0, 0).into()
        },
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    // Compact 6-column effect strip under the keyboard stage
    let mut effect_grid = column![].spacing(6);
    for chunk in EffectKind::ALL.chunks(6) {
        let mut r = row![].spacing(6);
        for &kind in chunk {
            let active = kind == app.effect_kind;
            let dot = kind.accent(app.color1);
            r = r.push(
                button(
                    row![
                        container(Space::new(7, 7)).style(theme::color_dot(dot)),
                        text(kind.label())
                            .size(12)
                            .font(if active {
                                theme::FONT_SEMIBOLD
                            } else {
                                theme::FONT_MEDIUM
                            })
                            .color(if active {
                                theme::TEXT_PRIMARY
                            } else {
                                theme::TEXT_MUTED
                            }),
                    ]
                    .spacing(7)
                    .align_y(Alignment::Center),
                )
                .width(Length::FillPortion(1))
                .padding([9, 10])
                .style(theme::effect_card(active))
                .on_press(Message::SelectEffect(kind)),
            );
        }
        for _ in chunk.len()..6 {
            r = r.push(Space::with_width(Length::FillPortion(1)));
        }
        effect_grid = effect_grid.push(r);
    }

    let mut stage = column![
        top_bar,
        container(Element::from(kb_canvas).map(Message::Keyboard))
            .width(Length::Fill)
            .height(Length::FillPortion(5)),
        row![
            text("EFFECTS")
                .size(10)
                .font(theme::FONT_SEMIBOLD)
                .color(theme::TEXT_DIM),
            Space::with_width(Length::Fill),
            button(
                row![
                    icons::icon(icons::PLUS, 12.0, theme::TEXT_MUTED),
                    text("Layer").size(11.5).font(theme::FONT_MEDIUM),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .style(theme::ghost_btn)
            .padding([4, 10])
            .on_press(Message::AddLayer),
            button(
                text(if app.show_layers {
                    "Hide layers"
                } else {
                    "Layers"
                })
                .size(11.5),
            )
            .style(theme::chip(app.show_layers))
            .padding([4, 10])
            .on_press(Message::ToggleLayers),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        effect_grid,
    ]
    .padding([20, 26])
    .spacing(12)
    .width(Length::Fill)
    .height(Length::Fill);

    if app.show_layers || !app.layers.is_empty() {
        let mut layer_list = column![].spacing(6);
        for (idx, layer) in app.layers.iter().enumerate() {
            layer_list = layer_list.push(
                container(
                    row![
                        pick_list(EffectKind::ALL, Some(layer.kind), move |k| {
                            Message::LayerEffect(idx, k)
                        })
                        .style(theme::pick_list_style)
                        .menu_style(theme::pick_list_menu_style)
                        .width(114)
                        .text_size(12),
                        pick_list(BlendMode::ALL, Some(layer.blend), move |b| {
                            Message::LayerBlend(idx, b)
                        })
                        .style(theme::pick_list_style)
                        .menu_style(theme::pick_list_menu_style)
                        .width(92)
                        .text_size(12),
                        slider(0..=100, layer.opacity, move |o| Message::LayerOpacity(idx, o))
                            .style(theme::slider_style)
                            .width(Length::Fill),
                        text_input("@wasd", &layer.mask)
                            .on_input(move |m| Message::LayerMask(idx, m))
                            .style(theme::text_input_style)
                            .font(theme::FONT_MONO)
                            .width(88)
                            .size(11.5)
                            .padding([5, 8]),
                        button(icons::icon(icons::TRASH, 13.0, theme::DANGER))
                            .style(theme::danger_btn)
                            .padding([5, 8])
                            .on_press(Message::RemoveLayer(idx)),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([7, 10])
                .style(theme::recessed_card),
            );
        }
        stage = stage.push(layer_list);
        if !app.layers.is_empty() {
            stage = stage.push(
                row![
                    button(text("Apply Mix").size(12).font(theme::FONT_SEMIBOLD))
                        .style(theme::primary_btn)
                        .padding([6, 14])
                        .on_press(Message::ApplyLayers),
                    button(text("Clear").size(12))
                        .style(theme::ghost_btn)
                        .padding([6, 12])
                        .on_press(Message::ClearLayers),
                ]
                .spacing(8),
            );
        }
    }

    // Docked Right Inspector Drawer (330px)
    let mut insp = column![
        text("INSPECTOR")
            .size(10)
            .font(theme::FONT_SEMIBOLD)
            .color(theme::TEXT_DIM),
        column![
            row![
                text("Brightness")
                    .size(12.5)
                    .font(theme::FONT_MEDIUM)
                    .color(theme::TEXT_MUTED),
                Space::with_width(Length::Fill),
                text(format!("{}%", app.brightness_pct))
                    .size(12)
                    .font(theme::FONT_MONO)
                    .color(theme::TEXT_PRIMARY),
            ],
            slider(0..=100, app.brightness_pct, Message::BrightnessChanged)
                .style(theme::slider_style)
                .on_release(Message::BrightnessCommit),
        ]
        .spacing(8),
    ]
    .spacing(18);

    if app.effect_kind.uses_speed() {
        insp = insp.push(
            column![
                row![
                    text("Speed")
                        .size(12.5)
                        .font(theme::FONT_MEDIUM)
                        .color(theme::TEXT_MUTED),
                    Space::with_width(Length::Fill),
                    text(format!("{:.2}×", app.speed))
                        .size(12)
                        .font(theme::FONT_MONO)
                        .color(theme::TEXT_PRIMARY),
                ],
                slider(0.05..=3.0, app.speed, Message::SpeedChanged)
                    .step(0.05_f32)
                    .style(theme::slider_style)
                    .on_release(Message::ApplyCurrentEffect),
            ]
            .spacing(8),
        );
    }

    if app.effect_kind.uses_c1() {
        if app.effect_kind.uses_c2() {
            insp = insp.push(
                row![
                    button(
                        container(text("Primary").size(11.5).font(theme::FONT_MEDIUM))
                            .width(Length::Fill)
                            .center_x(Length::Fill),
                    )
                    .width(Length::Fill)
                    .padding([6, 10])
                    .style(theme::chip(app.active_color_slot == 0))
                    .on_press(Message::SelectColorSlot(0)),
                    button(
                        container(text("Secondary").size(11.5).font(theme::FONT_MEDIUM))
                            .width(Length::Fill)
                            .center_x(Length::Fill),
                    )
                    .width(Length::Fill)
                    .padding([6, 10])
                    .style(theme::chip(app.active_color_slot == 1))
                    .on_press(Message::SelectColorSlot(1)),
                ]
                .spacing(6),
            );
        }

        let picker_el = if app.effect_kind.uses_c2() && app.active_color_slot == 1 {
            color_picker(
                app.color2,
                &app.color2_hex,
                164.0,
                Message::SetColor2,
                Message::SetColor2Hex,
            )
        } else {
            color_picker(
                app.color1,
                &app.color1_hex,
                164.0,
                Message::SetColor1,
                Message::SetColor1Hex,
            )
        };
        insp = insp.push(picker_el);
    }

    if app.effect_kind == EffectKind::PerKey {
        insp = insp.push(
            column![
                text("QUICK ZONES")
                    .size(10)
                    .font(theme::FONT_SEMIBOLD)
                    .color(theme::TEXT_DIM),
                row![
                    zone_btn("WASD", "@wasd"),
                    zone_btn("Mods", "@modifiers"),
                    zone_btn("Func", "@function"),
                ]
                .spacing(6),
                row![
                    zone_btn("Num", "@numpad"),
                    zone_btn("Edge", "@edge"),
                    zone_btn("All", "all"),
                ]
                .spacing(6),
                Space::with_height(4),
                row![
                    button(
                        row![
                            icons::icon(icons::CHECK, 14.0, iced::Color::WHITE),
                            text("Apply").size(12.5).font(theme::FONT_SEMIBOLD),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .style(theme::primary_btn)
                    .padding([9, 14])
                    .on_press(Message::ApplyCurrentEffect),
                    button(text("Clear").size(12))
                        .style(theme::ghost_btn)
                        .padding([9, 12])
                        .on_press(Message::ClearPerKey),
                ]
                .spacing(8),
            ]
            .spacing(8),
        );
    } else if app.effect_kind.uses_c1() || app.effect_kind.uses_c2() {
        insp = insp.push(
            button(
                container(
                    row![
                        icons::icon(icons::CHECK, 14.0, iced::Color::WHITE),
                        text("Apply Effect").size(12.5).font(theme::FONT_SEMIBOLD),
                    ]
                    .spacing(7)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .center_x(Length::Fill),
            )
            .width(Length::Fill)
            .style(theme::primary_btn)
            .padding([10, 16])
            .on_press(Message::ApplyCurrentEffect),
        );
    }

    let inspector = container(
        scrollable(insp.padding([22, 20]))
            .style(theme::scrollable_style)
            .height(Length::Fill),
    )
    .width(Length::Fixed(330.0))
    .height(Length::Fill)
    .style(theme::inspector_drawer);

    row![
        stage,
        container(Space::new(1, Length::Fill))
            .height(Length::Fill)
            .style(theme::divider),
        inspector,
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn zone_btn<'a>(label: &'static str, token: &'static str) -> Element<'a, Message> {
    button(
        container(text(label).size(11.5).font(theme::FONT_MEDIUM))
            .width(Length::Fill)
            .center_x(Length::Fill),
    )
    .width(Length::Fill)
    .style(theme::chip(false))
    .padding([6, 8])
    .on_press(Message::PaintZone(token))
    .into()
}
