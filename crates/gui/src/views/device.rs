//! Device view: clean neutral hardware overview, Win-Lock & polling rate.

use ckb_devices::protocol::bragi::poll_hz;
use iced::widget::{button, column, container, row, scrollable, text, Space};
use iced::{Alignment, Element, Length};

use crate::icons;
use crate::model::POLL_RATES;
use crate::theme;
use crate::{App, Message};

fn stat_card<'a>(label: &'static str, value: String, sub: &'static str) -> Element<'a, Message> {
    container(
        column![
            text(label)
                .size(10)
                .font(theme::FONT_SEMIBOLD)
                .color(theme::TEXT_DIM),
            text(value)
                .size(19)
                .font(theme::FONT_BOLD)
                .color(theme::TEXT_PRIMARY),
            text(sub).size(11).color(theme::TEXT_DIM),
        ]
        .spacing(4),
    )
    .padding(18)
    .width(Length::FillPortion(1))
    .style(theme::card)
    .into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let active_dev = app
        .devices
        .iter()
        .find(|d| d.id == app.active_device)
        .or_else(|| app.devices.first());

    let dev_name = active_dev
        .map(|d| d.name.as_str())
        .unwrap_or("No Corsair device detected");
    let dev_id = active_dev.map(|d| d.id.as_str()).unwrap_or("—");
    let dev_proto = active_dev.map(|d| d.protocol.as_str()).unwrap_or("—");

    let mode_label = if app.current_effect_raw == "off" || app.current_effect_raw.is_empty() {
        "Hardware"
    } else {
        "Software"
    };

    let header = row![
        container(icons::icon(icons::KEYBOARD, 22.0, theme::TEXT_PRIMARY))
            .padding(12)
            .style(theme::recessed_card),
        column![
            text(dev_name)
                .size(19)
                .font(theme::FONT_BOLD)
                .color(theme::TEXT_PRIMARY),
            text(format!("{dev_id}  ·  {dev_proto}"))
                .size(12)
                .font(theme::FONT_MONO)
                .color(theme::TEXT_DIM),
        ]
        .spacing(3),
        Space::with_width(Length::Fill),
        container(
            text(format!("{mode_label} mode"))
                .size(12)
                .font(theme::FONT_MEDIUM)
                .color(if mode_label == "Software" {
                    theme::EMERALD
                } else {
                    theme::TEXT_MUTED
                }),
        )
        .padding([6, 14])
        .style(theme::pill_container),
    ]
    .spacing(14)
    .align_y(Alignment::Center);

    let mut stats = row![
        stat_card(
            "FIRMWARE",
            if app.app_ver > 0 {
                format!("0x{:04x}", app.app_ver)
            } else {
                "—".into()
            },
            "Application",
        ),
        stat_card(
            "BOOTLOADER",
            if app.bld_ver > 0 {
                format!("0x{:04x}", app.bld_ver)
            } else {
                "—".into()
            },
            "Recovery image",
        ),
        stat_card(
            "BRIGHTNESS",
            format!("{}%", app.brightness_pct),
            "Hardware level",
        ),
        stat_card("LIGHTING", mode_label.into(), "Active mode"),
    ]
    .spacing(12);

    if app.battery.0 > 0 {
        stats = stats.push(stat_card(
            "BATTERY",
            format!("{}%", app.battery.0),
            "Wireless",
        ));
    }

    let winlock_card = container(
        row![
            icons::icon(
                if app.win_lock {
                    icons::LOCK
                } else {
                    icons::UNLOCK
                },
                18.0,
                if app.win_lock {
                    theme::DANGER
                } else {
                    theme::TEXT_MUTED
                },
            ),
            column![
                text("Win-Lock")
                    .size(14)
                    .font(theme::FONT_SEMIBOLD)
                    .color(theme::TEXT_PRIMARY),
                text("Suppress Super/Win keys while gaming")
                    .size(12)
                    .color(theme::TEXT_DIM),
            ]
            .spacing(2),
            Space::with_width(Length::Fill),
            button(text("Unlocked").size(12).font(theme::FONT_MEDIUM))
                .style(theme::chip(!app.win_lock))
                .padding([7, 14])
                .on_press(Message::SetWinLock(false)),
            button(text("Locked").size(12).font(theme::FONT_MEDIUM))
                .style(if app.win_lock {
                    theme::danger_btn
                } else {
                    theme::ghost_btn
                })
                .padding([7, 14])
                .on_press(Message::SetWinLock(true)),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding(18)
    .width(Length::Fill)
    .style(theme::card);

    let current_hz = poll_hz(app.poll_idx);
    let mut poll_btns = row![].spacing(6);
    for &hz in POLL_RATES {
        let active = current_hz == Some(u16::try_from(hz).unwrap_or(0));
        poll_btns = poll_btns.push(
            button(
                container(text(format!("{hz} Hz")).size(12).font(theme::FONT_MEDIUM))
                    .width(Length::Fill)
                    .center_x(Length::Fill),
            )
            .width(Length::Fill)
            .padding([8, 6])
            .style(theme::chip(active))
            .on_press(Message::SetPollRate(hz)),
        );
    }

    let poll_card = container(
        column![
            row![
                text("Polling Rate")
                    .size(14)
                    .font(theme::FONT_SEMIBOLD)
                    .color(theme::TEXT_PRIMARY),
                Space::with_width(Length::Fill),
                text(
                    current_hz
                        .map(|h| format!("{h} Hz"))
                        .unwrap_or_else(|| "—".into()),
                )
                .size(12)
                .font(theme::FONT_MONO)
                .color(theme::ACCENT),
            ]
            .align_y(Alignment::Center),
            poll_btns,
        ]
        .spacing(12),
    )
    .padding(18)
    .width(Length::Fill)
    .style(theme::card);

    let mut list = column![].spacing(6);
    for d in &app.devices {
        let is_active = d.id == app.active_device;
        let id_clone = d.id.clone();
        list = list.push(
            container(
                row![
                    column![
                        text(&d.name)
                            .size(13)
                            .font(theme::FONT_SEMIBOLD)
                            .color(theme::TEXT_PRIMARY),
                        text(format!("{}  ·  {}", d.id, d.protocol))
                            .size(11.5)
                            .font(theme::FONT_MONO)
                            .color(theme::TEXT_DIM),
                    ]
                    .spacing(2),
                    Space::with_width(Length::Fill),
                    if is_active {
                        Element::from(
                            text("ACTIVE")
                                .size(10)
                                .font(theme::FONT_BOLD)
                                .color(theme::EMERALD),
                        )
                    } else {
                        button(text("Select").size(11.5).font(theme::FONT_MEDIUM))
                            .style(theme::chip(false))
                            .padding([5, 12])
                            .on_press(Message::SelectDevice(id_clone))
                            .into()
                    },
                ]
                .align_y(Alignment::Center),
            )
            .padding([11, 14])
            .style(theme::recessed_card),
        );
    }

    let devices_card = container(
        column![
            row![
                text("ATTACHED DEVICES")
                    .size(10)
                    .font(theme::FONT_SEMIBOLD)
                    .color(theme::TEXT_DIM),
                Space::with_width(Length::Fill),
                button(
                    row![
                        icons::icon(icons::REFRESH, 13.0, theme::TEXT_MUTED),
                        text("Refresh").size(11.5).font(theme::FONT_MEDIUM),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .style(theme::ghost_btn)
                .padding([5, 11])
                .on_press(Message::Refresh),
            ]
            .align_y(Alignment::Center),
            list,
        ]
        .spacing(10),
    )
    .padding(18)
    .width(Length::Fill)
    .style(theme::card);

    scrollable(
        container(
            column![header, stats, winlock_card, poll_card, devices_card]
                .padding([24, 28])
                .spacing(14),
        )
        .max_width(980)
        .center_x(Length::Fill),
    )
    .style(theme::scrollable_style)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
