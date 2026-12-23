//! Lighting view: spacious keyboard hero + clean 2-column dock.

use iced::widget::{button, canvas, column, container, pick_list, row, slider, text, text_input, Space};
use iced::{Alignment, Element, Length};

use crate::keyboard::{KeyboardCanvas, KeyboardMode};
use crate::model::{format_hex, BlendMode, EffectKind, Rgb, SWATCHES};
use crate::theme;
use crate::{App, Message};

fn color_picker_block<'a>(
    label: &'static str,
    color: Rgb,
    hex_val: &'a str,
    on_rgb: impl Fn(Rgb) -> Message + 'a + Copy,
    on_hex: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    let mut swatches = row![].spacing(6).align_y(Alignment::Center);
    for &sw in SWATCHES {
        let active = sw == color;
        swatches = swatches.push(
            button(Space::new(0, 0))
                .width(20)
                .height(20)
                .style(theme::swatch_btn(sw, active))
                .on_press(on_rgb(sw)),
        );
    }

    column![
        row![
            text(label).size(12).color(theme::TEXT_MUTED),
            Space::with_width(Length::Fill),
            container(Space::new(14, 14)).style(theme::color_dot(color)),
            text_input("#4f8cff", hex_val)
                .on_input(on_hex)
                .width(86)
                .size(12)
                .padding([5, 8]),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        swatches,
        row![
            text("R").size(11).color(theme::TEXT_DIM).width(14),
            slider(0..=255, color[0], move |r| on_rgb([r, color[1], color[2]])),
            text("G").size(11).color(theme::TEXT_DIM).width(14),
            slider(0..=255, color[1], move |g| on_rgb([color[0], g, color[2]])),
            text("B").size(11).color(theme::TEXT_DIM).width(14),
            slider(0..=255, color[2], move |b| on_rgb([color[0], color[1], b])),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(8)
    .into()
}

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
    .height(Length::Fixed(270.0));

    let hero = container(
        column![
            row![
                text(app.effect_kind.label()).size(14).color(theme::TEXT_PRIMARY),
                text(format!("{}%", app.brightness_pct))
                    .size(12)
                    .color(theme::TEXT_MUTED),
                Space::with_width(Length::Fill),
                button(
                    text(if app.brush_enabled { "Brush: ON" } else { "Select" })
                        .size(12),
                )
                .style(theme::chip(app.brush_enabled))
                .padding([5, 11])
                .on_press(Message::ToggleBrush),
                if !app.selected_keys.is_empty() {
                    Element::from(
                        button(text(format!("Paint {} keys", app.selected_keys.len())).size(12))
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
        .spacing(10),
    )
    .padding(16)
    .width(Length::Fill)
    .style(theme::card);

    // Compact Effect Picker grid (3 rows x 6 pills)
    let mut effect_rows = column![].spacing(6);
    for chunk in EffectKind::ALL.chunks(5) {
        let mut r = row![].spacing(6);
        for &kind in chunk {
            let active = kind == app.effect_kind;
            r = r.push(
                button(text(kind.label()).size(12))
                    .width(Length::Fill)
                    .padding([8, 8])
                    .style(theme::chip(active))
                    .on_press(Message::SelectEffect(kind)),
            );
        }
        effect_rows = effect_rows.push(r);
    }

    let layers_header = row![
        text("Layers").size(13).color(theme::TEXT_PRIMARY),
        Space::with_width(Length::Fill),
        button(text("+ Add layer").size(12))
            .style(theme::ghost_btn)
            .padding([4, 10])
            .on_press(Message::AddLayer),
        button(text(if app.show_layers { "Hide" } else { "Show" }).size(12))
            .style(theme::chip(app.show_layers))
            .padding([4, 10])
            .on_press(Message::ToggleLayers),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut left_col = column![
        text("EFFECT").size(10).color(theme::TEXT_DIM),
        effect_rows,
        Space::with_height(8),
        layers_header,
    ]
    .spacing(10);

    if app.show_layers || !app.layers.is_empty() {
        let mut layer_list = column![].spacing(8);
        for (idx, layer) in app.layers.iter().enumerate() {
            layer_list = layer_list.push(
                container(
                    row![
                        pick_list(EffectKind::ALL, Some(layer.kind), move |k| {
                            Message::LayerEffect(idx, k)
                        })
                        .width(110)
                        .text_size(12),
                        pick_list(BlendMode::ALL, Some(layer.blend), move |b| {
                            Message::LayerBlend(idx, b)
                        })
                        .width(90)
                        .text_size(12),
                        slider(0..=100, layer.opacity, move |o| Message::LayerOpacity(idx, o))
                            .width(75),
                        text_input("@wasd", &layer.mask)
                            .on_input(move |m| Message::LayerMask(idx, m))
                            .width(80)
                            .size(11)
                            .padding([4, 6]),
                        button(text("×").size(13))
                            .style(theme::danger_btn)
                            .padding([3, 8])
                            .on_press(Message::RemoveLayer(idx)),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding(8)
                .style(theme::recessed_card),
            );
        }
        left_col = left_col.push(layer_list);
        if !app.layers.is_empty() {
            left_col = left_col.push(
                row![
                    button(text("Apply Mix").size(12))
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

    let left_card = container(left_col)
        .padding(18)
        .width(Length::FillPortion(6))
        .style(theme::card);

    // Contextual right-hand Inspector
    let mut insp = column![
        text("CONTROLS").size(10).color(theme::TEXT_DIM),
        column![
            row![
                text("Brightness").size(12).color(theme::TEXT_MUTED),
                Space::with_width(Length::Fill),
                text(format!("{}%", app.brightness_pct))
                    .size(12)
                    .color(theme::TEXT_PRIMARY),
            ],
            slider(0..=100, app.brightness_pct, Message::BrightnessChanged)
                .on_release(Message::BrightnessCommit),
        ]
        .spacing(6),
    ]
    .spacing(16);

    if app.effect_kind.uses_speed() {
        insp = insp.push(
            column![
                row![
                    text("Speed").size(12).color(theme::TEXT_MUTED),
                    Space::with_width(Length::Fill),
                    text(format!("{:.2}×", app.speed))
                        .size(12)
                        .color(theme::TEXT_PRIMARY),
                ],
                slider(0.05..=3.0, app.speed, Message::SpeedChanged)
                    .step(0.05_f32)
                    .on_release(Message::ApplyCurrentEffect),
            ]
            .spacing(6),
        );
    }

    if app.effect_kind.uses_c1() {
        insp = insp.push(color_picker_block(
            if app.effect_kind == EffectKind::PerKey {
                "Brush color"
            } else {
                "Primary color"
            },
            app.color1,
            &app.color1_hex,
            Message::SetColor1,
            Message::SetColor1Hex,
        ));
    }

    if app.effect_kind.uses_c2() {
        insp = insp.push(color_picker_block(
            "Secondary color",
            app.color2,
            &app.color2_hex,
            Message::SetColor2,
            Message::SetColor2Hex,
        ));
    }

    if app.effect_kind == EffectKind::PerKey {
        insp = insp.push(
            column![
                text("Quick zones").size(12).color(theme::TEXT_MUTED),
                row![
                    button(text("WASD").size(11)).style(theme::chip(false)).padding([4, 9]).on_press(Message::PaintZone("@wasd")),
                    button(text("Mods").size(11)).style(theme::chip(false)).padding([4, 9]).on_press(Message::PaintZone("@modifiers")),
                    button(text("Func").size(11)).style(theme::chip(false)).padding([4, 9]).on_press(Message::PaintZone("@function")),
                    button(text("Num").size(11)).style(theme::chip(false)).padding([4, 9]).on_press(Message::PaintZone("@numpad")),
                    button(text("Edge").size(11)).style(theme::chip(false)).padding([4, 9]).on_press(Message::PaintZone("@edge")),
                    button(text("All").size(11)).style(theme::chip(false)).padding([4, 9]).on_press(Message::PaintZone("all")),
                ]
                .spacing(6),
                row![
                    button(text("Apply Per-Key").size(12))
                        .style(theme::primary_btn)
                        .padding([6, 14])
                        .on_press(Message::ApplyCurrentEffect),
                    button(text("Clear Keys").size(12))
                        .style(theme::ghost_btn)
                        .padding([6, 12])
                        .on_press(Message::ClearPerKey),
                ]
                .spacing(8),
            ]
            .spacing(8),
        );
    } else if app.effect_kind.uses_c1() || app.effect_kind.uses_c2() {
        insp = insp.push(
            row![
                text(format_hex(app.color1)).size(11).color(theme::TEXT_DIM),
                Space::with_width(Length::Fill),
                button(text("Apply").size(12))
                    .style(theme::primary_btn)
                    .padding([6, 16])
                    .on_press(Message::ApplyCurrentEffect),
            ]
            .align_y(Alignment::Center),
        );
    }

    let right_card = container(insp)
        .padding(18)
        .width(Length::FillPortion(4))
        .style(theme::card);

    column![
        hero,
        row![left_card, right_card].spacing(14),
    ]
    .spacing(14)
    .into()
}
