//! Profiles view: clean neutral zinc workspace with Lucide icons.

use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{Alignment, Element, Length};

use crate::icons;
use crate::model::{human_effect_summary, parse_effect_spec};
use crate::theme;
use crate::{App, Message};

pub fn view(app: &App) -> Element<'_, Message> {
    let header = row![
        column![
            text("Profiles")
                .size(18)
                .font(theme::FONT_SEMIBOLD)
                .color(theme::TEXT_PRIMARY),
            text(format!(
                "Current: {} · {}%",
                human_effect_summary(&app.current_effect_raw),
                app.brightness_pct
            ))
            .size(12.5)
            .color(theme::TEXT_DIM),
        ]
        .spacing(2),
        Space::with_width(Length::Fill),
        button(
            row![
                icons::icon(icons::UPLOAD, 13.0, theme::TEXT_PRIMARY),
                text("Import .ckb").size(12).font(theme::FONT_MEDIUM),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .style(theme::ghost_btn)
        .padding([8, 14])
        .on_press(Message::ImportCkb),
    ]
    .align_y(Alignment::Center);

    let save_bar = container(
        row![
            text_input("New profile name…", &app.profile_name_input)
                .on_input(Message::ProfileNameChanged)
                .on_submit(Message::SaveProfile)
                .style(theme::text_input_style)
                .width(Length::Fill)
                .padding([10, 14])
                .size(13),
            button(
                row![
                    icons::icon(icons::PLUS, 14.0, iced::Color::WHITE),
                    text("Save Look").size(12.5).font(theme::FONT_SEMIBOLD),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .style(theme::primary_btn)
            .padding([10, 18])
            .on_press(Message::SaveProfile),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding(16)
    .width(Length::Fill)
    .style(theme::card);

    let grid: Element<'_, Message> = if app.profiles.is_empty() {
        container(
            column![
                icons::icon(icons::LAYERS, 28.0, theme::TEXT_DIM),
                text("No profiles saved yet")
                    .size(14.5)
                    .font(theme::FONT_SEMIBOLD)
                    .color(theme::TEXT_PRIMARY),
                text("Save your current lighting, bindings, and wheel settings above.")
                    .size(12.5)
                    .color(theme::TEXT_DIM),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .padding(48)
        .width(Length::Fill)
        .center_x(Length::Fill)
        .style(theme::card)
        .into()
    } else {
        let mut rows = column![].spacing(12);
        for chunk in app.profiles.chunks(3) {
            let mut r = row![].spacing(12);
            for p in chunk {
                let name_apply = p.name.clone();
                let name_del = p.name.clone();
                let is_current = p.effect == app.current_effect_raw;
                let (kind, c1, _, _, _) = parse_effect_spec(&p.effect);
                let accent = kind.accent(c1);
                r = r.push(
                    container(
                        column![
                            container(Space::new(Length::Fill, 3))
                                .width(Length::Fill)
                                .style(theme::accent_bar(accent)),
                            row![
                                text(&p.name)
                                    .size(14.5)
                                    .font(theme::FONT_SEMIBOLD)
                                    .color(theme::TEXT_PRIMARY),
                                Space::with_width(Length::Fill),
                                if is_current {
                                    Element::from(
                                        text("ACTIVE")
                                            .size(10)
                                            .font(theme::FONT_BOLD)
                                            .color(theme::EMERALD),
                                    )
                                } else {
                                    Space::new(0, 0).into()
                                },
                            ]
                            .align_y(Alignment::Center),
                            text(human_effect_summary(&p.effect))
                                .size(12)
                                .color(theme::TEXT_DIM),
                            Space::with_height(4),
                            row![
                                button(
                                    container(
                                        text(if is_current { "Applied" } else { "Apply" })
                                            .size(12)
                                            .font(theme::FONT_MEDIUM),
                                    )
                                    .width(Length::Fill)
                                    .center_x(Length::Fill),
                                )
                                .width(Length::Fill)
                                .style(if is_current {
                                    theme::ghost_btn
                                } else {
                                    theme::primary_btn
                                })
                                .padding([7, 14])
                                .on_press(Message::ApplyProfile(name_apply)),
                                button(icons::icon(icons::TRASH, 13.0, theme::DANGER))
                                    .style(theme::danger_btn)
                                    .padding([7, 10])
                                    .on_press(Message::DeleteProfile(name_del)),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                        ]
                        .spacing(10),
                    )
                    .padding(18)
                    .width(Length::FillPortion(1))
                    .style(theme::card),
                );
            }
            for _ in chunk.len()..3 {
                r = r.push(Space::with_width(Length::FillPortion(1)));
            }
            rows = rows.push(r);
        }
        rows.into()
    };

    scrollable(
        container(
            column![header, save_bar, grid]
                .padding([24, 28])
                .spacing(16),
        )
        .max_width(980)
        .center_x(Length::Fill),
    )
    .style(theme::scrollable_style)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
