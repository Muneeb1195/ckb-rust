//! Dedicated Control Wheel view: circular dial stage + docked 330px inspector.

use iced::widget::{
    button, canvas, checkbox, column, container, pick_list, row, scrollable, text, text_input,
    Space,
};
use iced::{Alignment, Element, Length};

use crate::color_picker::color_picker;
use crate::icons;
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

    let mut list = column![].spacing(6);
    for (idx, p) in app.bindings.wheel_profiles.iter().enumerate() {
        let is_selected = idx == active_idx;
        let is_active = p.id == app.bindings.active_wheel;
        list = list.push(
            container(
                row![
                    checkbox("", p.enabled)
                        .style(theme::checkbox_style)
                        .on_toggle(move |v| Message::WheelToggleEnabled(idx, v)),
                    container(Space::new(10, 10)).style(theme::color_dot(p.color)),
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
                        button(text("Use").size(11).font(theme::FONT_MEDIUM))
                            .style(theme::chip(false))
                            .padding([4, 10])
                            .on_press(Message::WheelActivate(p.id.clone()))
                            .into()
                    },
                ]
                .spacing(9)
                .align_y(Alignment::Center),
            )
            .padding([7, 12])
            .style(theme::recessed_card),
        );
    }

    let stage = scrollable(
        column![
            row![
                text("Control Wheel")
                    .size(16)
                    .font(theme::FONT_SEMIBOLD)
                    .color(theme::TEXT_PRIMARY),
                text("Press the center dial button to cycle enabled modes")
                    .size(12.5)
                    .color(theme::TEXT_DIM),
                Space::with_width(Length::Fill),
                button(
                    row![
                        icons::icon(icons::PLUS, 13.0, theme::TEXT_PRIMARY),
                        text("Add").size(12).font(theme::FONT_MEDIUM),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .style(theme::ghost_btn)
                .padding([6, 12])
                .on_press(Message::WheelAddProfile),
                button(
                    row![
                        icons::icon(icons::ROTATE_CCW, 13.0, theme::TEXT_MUTED),
                        text("Reset").size(12),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .style(theme::ghost_btn)
                .padding([6, 12])
                .on_press(Message::WheelResetProfiles),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            column![
                canvas(WheelRingCanvas { color: ring_color })
                    .width(Length::Fill)
                    .height(Length::Fixed(190.0)),
                text(ring_label)
                    .size(16)
                    .font(theme::FONT_SEMIBOLD)
                    .color(theme::TEXT_PRIMARY),
            ]
            .spacing(4)
            .align_x(Alignment::Center),
            text("PROFILES")
                .size(10)
                .font(theme::FONT_SEMIBOLD)
                .color(theme::TEXT_DIM),
            list,
        ]
        .padding([20, 26])
        .spacing(14),
    )
    .style(theme::scrollable_style)
    .width(Length::Fill)
    .height(Length::Fill);

    let right_body: Element<'_, Message> = if let Some(p) = edited {
        let cw_selected = preset_for_action(&presets, &p.cw);
        let ccw_selected = preset_for_action(&presets, &p.ccw);

        column![
            text("EDIT PROFILE")
                .size(10)
                .font(theme::FONT_SEMIBOLD)
                .color(theme::TEXT_DIM),
            column![
                text("Name")
                    .size(12)
                    .font(theme::FONT_MEDIUM)
                    .color(theme::TEXT_MUTED),
                text_input("Profile name", &p.name)
                    .on_input(move |s| Message::WheelEditName(active_idx, s))
                    .style(theme::text_input_style)
                    .padding([8, 11])
                    .size(13),
            ]
            .spacing(6),
            column![
                text("Ring Color")
                    .size(12)
                    .font(theme::FONT_MEDIUM)
                    .color(theme::TEXT_MUTED),
                color_picker(
                    p.color,
                    &app.wheel_color_hex,
                    160.0,
                    move |c| Message::WheelEditColor(active_idx, c),
                    move |h| Message::WheelEditColorHex(active_idx, h),
                ),
            ]
            .spacing(8),
            column![
                text("Clockwise (CW)")
                    .size(12)
                    .font(theme::FONT_MEDIUM)
                    .color(theme::TEXT_MUTED),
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
                    .font(theme::FONT_MEDIUM)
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
            Space::with_height(6),
            row![
                button(
                    container(
                        row![
                            icons::icon(icons::CHECK, 14.0, iced::Color::WHITE),
                            text("Save").size(12.5).font(theme::FONT_SEMIBOLD),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .center_x(Length::Fill),
                )
                .width(Length::Fill)
                .style(theme::primary_btn)
                .padding([9, 16])
                .on_press(Message::WheelSaveProfiles),
                button(icons::icon(icons::TRASH, 14.0, theme::DANGER))
                    .style(theme::danger_btn)
                    .padding([9, 12])
                    .on_press(Message::WheelDeleteProfile(active_idx)),
            ]
            .spacing(8),
        ]
        .padding([22, 20])
        .spacing(16)
        .into()
    } else {
        container(text("Select a profile").color(theme::TEXT_DIM))
            .padding(22)
            .into()
    };

    let inspector = container(
        scrollable(right_body)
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
