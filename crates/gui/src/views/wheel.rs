//! Dedicated Control Wheel view: circular 8-LED preview + 2D HSV picker editor.

use iced::widget::{
    button, canvas, checkbox, column, container, pick_list, row, text, text_input, Space,
};
use iced::{Alignment, Element, Length};

use crate::color_picker::color_picker;
use crate::keyboard::WheelRingCanvas;
use crate::model::{preset_for_action, wheel_action_presets};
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
            })
            .width(Length::Fill)
            .height(Length::Fixed(185.0)),
            text(ring_label)
                .size(15)
                .font(theme::FONT_SEMIBOLD)
                .color(theme::TEXT_PRIMARY),
            text("Press the center dial button on your K100 to cycle enabled modes")
                .size(11.5)
                .color(theme::TEXT_DIM),
        ]
        .spacing(6)
        .align_x(Alignment::Center),
    )
    .padding(18)
    .width(Length::Fill)
    .style(theme::recessed_card);

    let mut list = column![].spacing(7);
    for (idx, p) in app.bindings.wheel_profiles.iter().enumerate() {
        let is_selected = idx == active_idx;
        let is_active = p.id == app.bindings.active_wheel;
        list = list.push(
            container(
                row![
                    checkbox("", p.enabled)
                        .style(theme::checkbox_style)
                        .on_toggle(move |v| Message::WheelToggleEnabled(idx, v)),
                    container(Space::new(11, 11)).style(theme::color_dot(p.color)),
                    button(
                        column![
                            text(&p.name)
                                .size(13)
                                .font(theme::FONT_SEMIBOLD)
                                .color(if is_selected {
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
                    .padding([5, 8])
                    .style(theme::nav_pill(is_selected))
                    .on_press(Message::WheelSelectEdit(idx)),
                    if is_active {
                        Element::from(
                            text("ACTIVE")
                                .size(10)
                                .font(theme::FONT_BOLD)
                                .color(theme::EMERALD),
                        )
                    } else {
                        button(text("Use").size(11).font(theme::FONT_SEMIBOLD))
                            .style(theme::chip(false))
                            .padding([4, 10])
                            .on_press(Message::WheelActivate(p.id.clone()))
                            .into()
                    },
                ]
                .spacing(9)
                .align_y(Alignment::Center),
            )
            .padding([7, 11])
            .style(theme::recessed_card),
        );
    }

    let left = container(
        column![
            preview,
            row![
                text("WHEEL PROFILES")
                    .size(10.5)
                    .font(theme::FONT_SEMIBOLD)
                    .color(theme::TEXT_DIM),
                Space::with_width(Length::Fill),
                button(text("+ Add").size(11.5).font(theme::FONT_SEMIBOLD))
                    .style(theme::ghost_btn)
                    .padding([5, 11])
                    .on_press(Message::WheelAddProfile),
                button(text("Reset").size(11.5))
                    .style(theme::ghost_btn)
                    .padding([5, 11])
                    .on_press(Message::WheelResetProfiles),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            list,
        ]
        .spacing(12),
    )
    .padding(20)
    .width(Length::FillPortion(5))
    .style(theme::card);

    let right_body: Element<'_, Message> = if let Some(p) = edited {
        let cw_selected = preset_for_action(&presets, &p.cw);
        let ccw_selected = preset_for_action(&presets, &p.ccw);

        column![
            text("EDIT PROFILE")
                .size(10.5)
                .font(theme::FONT_SEMIBOLD)
                .color(theme::TEXT_DIM),
            column![
                text("Name").size(12).font(theme::FONT_SEMIBOLD).color(theme::TEXT_MUTED),
                text_input("Profile name", &p.name)
                    .on_input(move |s| Message::WheelEditName(active_idx, s))
                    .style(theme::text_input_style)
                    .padding([9, 12])
                    .size(13),
            ]
            .spacing(6),
            column![
                text("Ring Color").size(12).font(theme::FONT_SEMIBOLD).color(theme::TEXT_MUTED),
                color_picker(
                    p.color,
                    &app.wheel_color_hex,
                    148.0,
                    move |c| Message::WheelEditColor(active_idx, c),
                    move |h| Message::WheelEditColorHex(active_idx, h),
                ),
            ]
            .spacing(8),
            column![
                text("Clockwise (CW)").size(12).font(theme::FONT_SEMIBOLD).color(theme::TEXT_MUTED),
                pick_list(presets.clone(), Some(cw_selected), move |pr| {
                    Message::WheelEditCw(active_idx, pr.action)
                })
                .style(theme::pick_list_style)
                .menu_style(theme::pick_list_menu_style)
                .width(Length::Fill)
                .text_size(12.5),
            ]
            .spacing(6),
            column![
                text("Counter-Clockwise (CCW)")
                    .size(12)
                    .font(theme::FONT_SEMIBOLD)
                    .color(theme::TEXT_MUTED),
                pick_list(presets, Some(ccw_selected), move |pr| {
                    Message::WheelEditCcw(active_idx, pr.action)
                })
                .style(theme::pick_list_style)
                .menu_style(theme::pick_list_menu_style)
                .width(Length::Fill)
                .text_size(12.5),
            ]
            .spacing(6),
            Space::with_height(4),
            row![
                button(text("Save Profiles").size(12.5).font(theme::FONT_SEMIBOLD))
                    .style(theme::primary_btn)
                    .padding([9, 20])
                    .on_press(Message::WheelSaveProfiles),
                button(text("Delete").size(12.5))
                    .style(theme::danger_btn)
                    .padding([9, 14])
                    .on_press(Message::WheelDeleteProfile(active_idx)),
            ]
            .spacing(10),
        ]
        .spacing(16)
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
