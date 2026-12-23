//! Profiles view: save current look, import `.ckb`, and switch profiles.

use iced::widget::{button, column, container, row, text, text_input, Space};
use iced::{Alignment, Element, Length};

use crate::theme;
use crate::{App, Message};

pub fn view(app: &App) -> Element<'_, Message> {
    let save_bar = container(
        column![
            row![
                text("SAVE CURRENT LOOK").size(10).color(theme::TEXT_DIM),
                Space::with_width(Length::Fill),
                text(format!("{}% · {}", app.brightness_pct, app.current_effect_raw))
                    .size(11)
                    .color(theme::TEXT_MUTED),
            ],
            row![
                text_input("Profile name, e.g. Work or Gaming…", &app.profile_name_input)
                    .on_input(Message::ProfileNameChanged)
                    .on_submit(Message::SaveProfile)
                    .width(Length::Fill)
                    .padding([9, 12])
                    .size(13),
                button(text("Save Profile").size(12))
                    .style(theme::primary_btn)
                    .padding([9, 18])
                    .on_press(Message::SaveProfile),
                button(text("Import .ckb").size(12))
                    .style(theme::ghost_btn)
                    .padding([9, 14])
                    .on_press(Message::ImportCkb),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(12),
    )
    .padding(18)
    .width(Length::Fill)
    .style(theme::card);

    let grid: Element<'_, Message> = if app.profiles.is_empty() {
        container(
            column![
                text("No profiles saved yet").size(15).color(theme::TEXT_PRIMARY),
                text("Set up lighting, bindings, and wheel modes, then save them here.")
                    .size(12)
                    .color(theme::TEXT_MUTED),
            ]
            .spacing(6)
            .align_x(Alignment::Center),
        )
        .padding(36)
        .width(Length::Fill)
        .center_x(Length::Fill)
        .style(theme::recessed_card)
        .into()
    } else {
        let mut rows = column![].spacing(12);
        for chunk in app.profiles.chunks(3) {
            let mut r = row![].spacing(12);
            for p in chunk {
                let name_apply = p.name.clone();
                let name_del = p.name.clone();
                let is_current = p.effect == app.current_effect_raw;
                let preview = if p.effect.len() > 38 {
                    format!("{}…", &p.effect[..38])
                } else {
                    p.effect.clone()
                };
                r = r.push(
                    container(
                        column![
                            row![
                                text(&p.name).size(14).color(theme::TEXT_PRIMARY),
                                Space::with_width(Length::Fill),
                                if is_current {
                                    Element::from(text("ACTIVE").size(10).color(theme::EMERALD))
                                } else {
                                    Space::new(0, 0).into()
                                },
                            ]
                            .align_y(Alignment::Center),
                            text(preview).size(11).color(theme::TEXT_DIM),
                            Space::with_height(6),
                            row![
                                button(text("Apply").size(12))
                                    .style(if is_current {
                                        theme::ghost_btn
                                    } else {
                                        theme::primary_btn
                                    })
                                    .padding([6, 14])
                                    .on_press(Message::ApplyProfile(name_apply)),
                                Space::with_width(Length::Fill),
                                button(text("Delete").size(12))
                                    .style(theme::danger_btn)
                                    .padding([6, 12])
                                    .on_press(Message::DeleteProfile(name_del)),
                            ]
                            .align_y(Alignment::Center),
                        ]
                        .spacing(8),
                    )
                    .padding(16)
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

    column![save_bar, grid].spacing(14).into()
}
