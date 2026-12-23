//! Dedicated Control Wheel view: circular 8-LED preview + spacious editor.

use iced::widget::{
    button, canvas, checkbox, column, container, pick_list, row, slider, text, text_input, Space,
};
use iced::{Alignment, Element, Length};

use crate::keyboard::WheelRingCanvas;
use crate::model::{preset_for_action, wheel_action_presets, SWATCHES};
use crate::theme;
use crate::{App, Message};

pub fn view(app: &App) -> Element<'_, Message> {
    let presets = wheel_action_presets();
    let active_idx = app
        .editing_wheel_idx
        .min(app.bindings.wheel_profiles.len().saturating_sub(1));
    let edited = app.bindings.wheel_profiles.get(active_idx);

    let ring_color = edited.map(|p| p.color).unwrap_or([0, 210, 255]);
    let ring_label = edited
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "Wheel".into());

    let preview = container(
        column![
            canvas(WheelRingCanvas {
                color: ring_color,
                label: ring_label,
            })
            .width(Length::Fill)
            .height(Length::Fixed(185.0)),
            text("Press the center dial button on your K100 to cycle enabled modes")
                .size(11)
                .color(theme::TEXT_DIM),
        ]
        .spacing(8)
        .align_x(Alignment::Center),
    )
    .padding(16)
    .width(Length::Fill)
    .style(theme::recessed_card);

    let mut list = column![].spacing(6);
    for (idx, p) in app.bindings.wheel_profiles.iter().enumerate() {
        let is_selected = idx == active_idx;
        let is_active = p.id == app.bindings.active_wheel;
        list = list.push(
            container(
                row![
                    checkbox("", p.enabled).on_toggle(move |v| Message::WheelToggleEnabled(idx, v)),
                    container(Space::new(10, 10)).style(theme::color_dot(p.color)),
                    button(
                        column![
                            text(&p.name).size(13).color(if is_selected {
                                theme::TEXT_PRIMARY
                            } else {
                                theme::TEXT_MUTED
                            }),
                            text(format!("{} / {}", p.cw.summary(), p.ccw.summary()))
                                .size(11)
                                .color(theme::TEXT_DIM),
                        ]
                        .spacing(1),
                    )
                    .width(Length::Fill)
                    .padding([4, 6])
                    .style(theme::nav_pill(is_selected))
                    .on_press(Message::WheelSelectEdit(idx)),
                    if is_active {
                        Element::from(text("ACTIVE").size(10).color(theme::EMERALD))
                    } else {
                        button(text("Use").size(11))
                            .style(theme::chip(false))
                            .padding([3, 9])
                            .on_press(Message::WheelActivate(p.id.clone()))
                            .into()
                    },
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([6, 10])
            .style(theme::recessed_card),
        );
    }

    let left = container(
        column![
            preview,
            row![
                text("WHEEL PROFILES").size(10).color(theme::TEXT_DIM),
                Space::with_width(Length::Fill),
                button(text("+ Add").size(11))
                    .style(theme::ghost_btn)
                    .padding([4, 10])
                    .on_press(Message::WheelAddProfile),
                button(text("Reset").size(11))
                    .style(theme::ghost_btn)
                    .padding([4, 10])
                    .on_press(Message::WheelResetProfiles),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            list,
        ]
        .spacing(12),
    )
    .padding(18)
    .width(Length::FillPortion(5))
    .style(theme::card);

    // Right: Spacious Profile Editor
    let right_body: Element<'_, Message> = if let Some(p) = edited {
        let mut swatches = row![].spacing(7).align_y(Alignment::Center);
        for &sw in SWATCHES {
            swatches = swatches.push(
                button(Space::new(0, 0))
                    .width(22)
                    .height(22)
                    .style(theme::swatch_btn(sw, p.color == sw))
                    .on_press(Message::WheelEditColor(active_idx, sw)),
            );
        }

        let cw_selected = preset_for_action(&presets, &p.cw);
        let ccw_selected = preset_for_action(&presets, &p.ccw);

        column![
            text("EDIT PROFILE").size(10).color(theme::TEXT_DIM),
            column![
                text("Name").size(12).color(theme::TEXT_MUTED),
                text_input("Profile name", &p.name)
                    .on_input(move |s| Message::WheelEditName(active_idx, s))
                    .padding([8, 12])
                    .size(13),
            ]
            .spacing(6),
            column![
                text("Ring Color").size(12).color(theme::TEXT_MUTED),
                swatches,
                row![
                    text("R").size(11).color(theme::TEXT_DIM).width(14),
                    slider(0..=255, p.color[0], move |r| {
                        Message::WheelEditColor(active_idx, [r, p.color[1], p.color[2]])
                    }),
                    text("G").size(11).color(theme::TEXT_DIM).width(14),
                    slider(0..=255, p.color[1], move |g| {
                        Message::WheelEditColor(active_idx, [p.color[0], g, p.color[2]])
                    }),
                    text("B").size(11).color(theme::TEXT_DIM).width(14),
                    slider(0..=255, p.color[2], move |b| {
                        Message::WheelEditColor(active_idx, [p.color[0], p.color[1], b])
                    }),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            ]
            .spacing(8),
            column![
                text("Clockwise (CW)").size(12).color(theme::TEXT_MUTED),
                pick_list(presets.clone(), Some(cw_selected), move |pr| {
                    Message::WheelEditCw(active_idx, pr.action)
                })
                .width(Length::Fill)
                .text_size(12),
            ]
            .spacing(6),
            column![
                text("Counter-Clockwise (CCW)").size(12).color(theme::TEXT_MUTED),
                pick_list(presets, Some(ccw_selected), move |pr| {
                    Message::WheelEditCcw(active_idx, pr.action)
                })
                .width(Length::Fill)
                .text_size(12),
            ]
            .spacing(6),
            Space::with_height(8),
            row![
                button(text("Save Profiles").size(12))
                    .style(theme::primary_btn)
                    .padding([8, 18])
                    .on_press(Message::WheelSaveProfiles),
                button(text("Delete").size(12))
                    .style(theme::danger_btn)
                    .padding([8, 14])
                    .on_press(Message::WheelDeleteProfile(active_idx)),
            ]
            .spacing(10),
        ]
        .spacing(18)
        .into()
    } else {
        text("Select a wheel profile to edit.").color(theme::TEXT_MUTED).into()
    };

    let right = container(right_body)
        .padding(22)
        .width(Length::FillPortion(5))
        .style(theme::card);

    row![left, right].spacing(14).into()
}
