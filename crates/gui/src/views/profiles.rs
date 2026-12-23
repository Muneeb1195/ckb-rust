//! Profiles view: save current look, import `.ckb`, and switch profiles.

use iced::widget::{button, column, container, row, text, text_input, Space};
use iced::{Alignment, Element, Length};

use crate::model::parse_effect_spec;
use crate::theme;
use crate::{App, Message};

pub fn view(app: &App) -> Element<'_, Message> {
    let save_bar = container(
        column![
            row![
                text("SAVE CURRENT LOOK")
                    .size(10.5)
                    .font(theme::FONT_SEMIBOLD)
                    .color(theme::TEXT_DIM),
                Space::with_width(Length::Fill),
                text(format!("{}% · {}", app.brightness_pct, app.current_effect_raw))
                    .size(11.5)
                    .font(theme::FONT_MONO)
                    .color(theme::TEXT_MUTED),
            ],
            row![
                text_input("Profile name, e.g. Work or Gaming…", &app.profile_name_input)
                    .on_input(Message::ProfileNameChanged)
                    .on_submit(Message::SaveProfile)
                    .style(theme::text_input_style)
                    .width(Length::Fill)
                    .padding([10, 14])
                    .size(13),
                button(text("Save Profile").size(12.5).font(theme::FONT_SEMIBOLD))
                    .style(theme::primary_btn)
                    .padding([10, 18])
                    .on_press(Message::SaveProfile),
                button(text("Import .ckb").size(12.5))
                    .style(theme::ghost_btn)
                    .padding([10, 14])
                    .on_press(Message::ImportCkb),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(12),
    )
    .padding(20)
    .width(Length::Fill)
    .style(theme::card);

    let grid: Element<'_, Message> = if app.profiles.is_empty() {
        container(
            column![
                text("No profiles saved yet")
                    .size(15)
                    .font(theme::FONT_SEMIBOLD)
                    .color(theme::TEXT_PRIMARY),
                text("Set up lighting, bindings, and wheel modes, then save them here.")
                    .size(12.5)
                    .color(theme::TEXT_MUTED),
            ]
            .spacing(6)
            .align_x(Alignment::Center),
        )
        .padding(42)
        .width(Length::Fill)
        .center_x(Length::Fill)
        .style(theme::recessed_card)
        .into()
    } else {
        let mut rows = column![].spacing(14);
        for chunk in app.profiles.chunks(3) {
            let mut r = row![].spacing(14);
            for p in chunk {
                let name_apply = p.name.clone();
                let name_del = p.name.clone();
                let is_current = p.effect == app.current_effect_raw;
                let (kind, c1, _, _, _) = parse_effect_spec(&p.effect);
                let accent = kind.accent(c1);
                let preview = if p.effect.len() > 36 {
                    format!("{}…", &p.effect[..36])
                } else {
                    p.effect.clone()
                };
                r = r.push(
                    container(
                        column![
                            container(Space::new(Length::Fill, 4))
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
                            text(preview)
                                .size(11)
                                .font(theme::FONT_MONO)
                                .color(theme::TEXT_DIM),
                            Space::with_height(6),
                            row![
                                button(text("Apply").size(12).font(theme::FONT_SEMIBOLD))
                                    .style(if is_current {
                                        theme::ghost_btn
                                    } else {
                                        theme::primary_btn
                                    })
                                    .padding([7, 16])
                                    .on_press(Message::ApplyProfile(name_apply)),
                                Space::with_width(Length::Fill),
                                button(text("Delete").size(12))
                                    .style(theme::danger_btn)
                                    .padding([7, 12])
                                    .on_press(Message::DeleteProfile(name_del)),
                            ]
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

    column![save_bar, grid].spacing(14).into()
}
