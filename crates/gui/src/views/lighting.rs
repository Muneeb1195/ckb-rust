//! Lighting view: shaded keyboard hero + visual effect gallery + 2D HSV picker.

use iced::widget::{button, canvas, column, container, pick_list, row, slider, text, text_input, Space};
use iced::{Alignment, Element, Length};

use crate::color_picker::color_picker;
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
    .height(Length::Fixed(340.0));

    let hero = container(
        column![
            row![
                container(Space::new(10, 10))
                    .style(theme::color_dot(app.effect_kind.accent(app.color1))),
                text(app.effect_kind.label())
                    .size(14)
                    .font(theme::FONT_SEMIBOLD)
                    .color(theme::TEXT_PRIMARY),
                text(app.effect_kind.subtitle())
                    .size(12)
                    .color(theme::TEXT_DIM),
                Space::with_width(Length::Fill),
                button(
                    text(if app.brush_enabled {
                        "Brush Mode"
                    } else {
                        "Select Mode"
                    })
                    .size(11.5)
                    .font(theme::FONT_SEMIBOLD),
                )
                .style(theme::chip(app.brush_enabled))
                .padding([5, 12])
                .on_press(Message::ToggleBrush),
                if !app.selected_keys.is_empty() {
                    Element::from(
                        button(
                            text(format!("Paint {} keys", app.selected_keys.len()))
                                .size(11.5)
                                .font(theme::FONT_SEMIBOLD),
                        )
                        .style(theme::primary_btn)
                        .padding([5, 12])
                        .on_press(Message::PaintSelectedKeys),
                    )
                } else {
                    Space::new(0, 0).into()
                },
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            Element::from(kb_canvas).map(Message::Keyboard),
        ]
        .spacing(12),
    )
    .padding(18)
    .width(Length::Fill)
    .style(theme::card);

    // Visual Effect Gallery (3 columns)
    let mut effect_rows = column![].spacing(8);
    for chunk in EffectKind::ALL.chunks(3) {
        let mut r = row![].spacing(8);
        for &kind in chunk {
            let active = kind == app.effect_kind;
            let dot_color = kind.accent(app.color1);
            r = r.push(
                button(
                    row![
                        container(Space::new(10, 10)).style(theme::color_dot(dot_color)),
                        column![
                            text(kind.label())
                                .size(12.5)
                                .font(theme::FONT_SEMIBOLD)
                                .color(if active {
                                    theme::TEXT_PRIMARY
                                } else {
                                    iced::Color::from_rgb(0.82, 0.87, 0.94)
                                }),
                            text(kind.subtitle()).size(10.5).color(theme::TEXT_DIM),
                        ]
                        .spacing(1),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .width(Length::FillPortion(1))
                .padding([10, 12])
                .style(theme::effect_card(active))
                .on_press(Message::SelectEffect(kind)),
            );
        }
        for _ in chunk.len()..3 {
            r = r.push(Space::with_width(Length::FillPortion(1)));
        }
        effect_rows = effect_rows.push(r);
    }

    let layers_header = row![
        text("LAYERS").size(10.5).font(theme::FONT_SEMIBOLD).color(theme::TEXT_DIM),
        Space::with_width(Length::Fill),
        button(text("+ Add layer").size(11.5))
            .style(theme::ghost_btn)
            .padding([5, 11])
            .on_press(Message::AddLayer),
        button(text(if app.show_layers { "Hide" } else { "Show" }).size(11.5))
            .style(theme::chip(app.show_layers))
            .padding([5, 11])
            .on_press(Message::ToggleLayers),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut left_col = column![
        text("EFFECTS").size(10.5).font(theme::FONT_SEMIBOLD).color(theme::TEXT_DIM),
        effect_rows,
        Space::with_height(8),
        layers_header,
    ]
    .spacing(12);

    if app.show_layers || !app.layers.is_empty() {
        let mut layer_list = column![].spacing(8);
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
                            .width(80),
                        text_input("@wasd", &layer.mask)
                            .on_input(move |m| Message::LayerMask(idx, m))
                            .style(theme::text_input_style)
                            .font(theme::FONT_MONO)
                            .width(84)
                            .size(11.5)
                            .padding([5, 8]),
                        button(text("×").size(13))
                            .style(theme::danger_btn)
                            .padding([4, 9])
                            .on_press(Message::RemoveLayer(idx)),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding(10)
                .style(theme::recessed_card),
            );
        }
        left_col = left_col.push(layer_list);
        if !app.layers.is_empty() {
            left_col = left_col.push(
                row![
                    button(text("Apply Mix").size(12).font(theme::FONT_SEMIBOLD))
                        .style(theme::primary_btn)
                        .padding([7, 16])
                        .on_press(Message::ApplyLayers),
                    button(text("Clear").size(12))
                        .style(theme::ghost_btn)
                        .padding([7, 12])
                        .on_press(Message::ClearLayers),
                ]
                .spacing(8),
            );
        }
    }

    let left_card = container(left_col)
        .padding(20)
        .width(Length::FillPortion(6))
        .style(theme::card);

    // Right Inspector: styled sliders + real 2D HSV Color Picker
    let mut insp = column![
        text("CONTROLS").size(10.5).font(theme::FONT_SEMIBOLD).color(theme::TEXT_DIM),
        column![
            row![
                text("Brightness").size(12.5).font(theme::FONT_SEMIBOLD).color(theme::TEXT_MUTED),
                Space::with_width(Length::Fill),
                text(format!("{}%", app.brightness_pct))
                    .size(12.5)
                    .font(theme::FONT_MONO)
                    .color(theme::TEXT_PRIMARY),
            ],
            slider(0..=100, app.brightness_pct, Message::BrightnessChanged)
                .style(theme::slider_style)
                .on_release(Message::BrightnessCommit),
        ]
        .spacing(8),
    ]
    .spacing(16);

    if app.effect_kind.uses_speed() {
        insp = insp.push(
            column![
                row![
                    text("Speed").size(12.5).font(theme::FONT_SEMIBOLD).color(theme::TEXT_MUTED),
                    Space::with_width(Length::Fill),
                    text(format!("{:.2}×", app.speed))
                        .size(12.5)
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
                        container(text("Primary").size(11.5).font(theme::FONT_SEMIBOLD))
                            .width(Length::Fill)
                            .center_x(Length::Fill),
                    )
                    .width(Length::Fill)
                    .padding([6, 10])
                    .style(theme::chip(app.active_color_slot == 0))
                    .on_press(Message::SelectColorSlot(0)),
                    button(
                        container(text("Secondary").size(11.5).font(theme::FONT_SEMIBOLD))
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
                148.0,
                Message::SetColor2,
                Message::SetColor2Hex,
            )
        } else {
            color_picker(
                app.color1,
                &app.color1_hex,
                148.0,
                Message::SetColor1,
                Message::SetColor1Hex,
            )
        };
        insp = insp.push(picker_el);
    }

    if app.effect_kind == EffectKind::PerKey {
        insp = insp.push(
            column![
                text("QUICK ZONES").size(10.5).font(theme::FONT_SEMIBOLD).color(theme::TEXT_DIM),
                row![
                    button(text("WASD").size(11)).style(theme::chip(false)).padding([5, 9]).on_press(Message::PaintZone("@wasd")),
                    button(text("Mods").size(11)).style(theme::chip(false)).padding([5, 9]).on_press(Message::PaintZone("@modifiers")),
                    button(text("Func").size(11)).style(theme::chip(false)).padding([5, 9]).on_press(Message::PaintZone("@function")),
                    button(text("Num").size(11)).style(theme::chip(false)).padding([5, 9]).on_press(Message::PaintZone("@numpad")),
                    button(text("Edge").size(11)).style(theme::chip(false)).padding([5, 9]).on_press(Message::PaintZone("@edge")),
                    button(text("All").size(11)).style(theme::chip(false)).padding([5, 9]).on_press(Message::PaintZone("all")),
                ]
                .spacing(6),
                row![
                    button(text("Apply Per-Key").size(12).font(theme::FONT_SEMIBOLD))
                        .style(theme::primary_btn)
                        .padding([8, 16])
                        .on_press(Message::ApplyCurrentEffect),
                    button(text("Clear").size(12))
                        .style(theme::ghost_btn)
                        .padding([8, 12])
                        .on_press(Message::ClearPerKey),
                ]
                .spacing(8),
            ]
            .spacing(10),
        );
    } else if app.effect_kind.uses_c1() || app.effect_kind.uses_c2() {
        insp = insp.push(
            button(
                container(text("Apply Effect").size(12.5).font(theme::FONT_SEMIBOLD))
                    .width(Length::Fill)
                    .center_x(Length::Fill),
            )
            .width(Length::Fill)
            .style(theme::primary_btn)
            .padding([9, 16])
            .on_press(Message::ApplyCurrentEffect),
        );
    }

    let right_card = container(insp)
        .padding(20)
        .width(Length::FillPortion(4))
        .style(theme::card);

    column![
        hero,
        row![left_card, right_card].spacing(14),
    ]
    .spacing(14)
    .into()
}
