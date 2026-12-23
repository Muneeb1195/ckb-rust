//! Keys view: sculpted keyboard canvas + sleek key inspector.

use iced::widget::{button, canvas, column, container, pick_list, row, text, text_input, Space};
use iced::{Alignment, Element, Length};

use crate::keyboard::{KeyboardCanvas, KeyboardMode};
use crate::model::{ActionKind, SystemAction, MOUSE_OPTIONS};
use crate::theme;
use crate::{App, Message};

pub fn view(app: &App) -> Element<'_, Message> {
    let kb_canvas = canvas(KeyboardCanvas {
        keymap: app.keymap,
        mode: KeyboardMode::Keys,
        effect: app.effect_kind,
        c1: app.color1,
        c2: app.color2,
        speed: app.speed,
        brightness_pct: app.brightness_pct,
        time: app.anim_time,
        per_key: &app.per_key,
        selected_keys: &app.selected_keys,
        brush_enabled: false,
        selected_bind_key: &app.selected_bind_key,
        bound_keys: &app.bound_keys,
        win_lock: app.win_lock,
        wheel_color: app.active_wheel_color(),
    })
    .width(Length::Fill)
    .height(Length::Fixed(310.0));

    let hero = container(
        column![
            row![
                text("Click any physical button to remap")
                    .size(13)
                    .font(theme::FONT_SEMIBOLD)
                    .color(theme::TEXT_MUTED),
                Space::with_width(Length::Fill),
                text("LightEdge, logo & wheel ring are disabled")
                    .size(11)
                    .color(theme::TEXT_DIM),
            ]
            .align_y(Alignment::Center),
            Element::from(kb_canvas).map(Message::Keyboard),
            row![
                quick_chip(app, "g1", "G1"),
                quick_chip(app, "g2", "G2"),
                quick_chip(app, "g3", "G3"),
                quick_chip(app, "g4", "G4"),
                quick_chip(app, "g5", "G5"),
                quick_chip(app, "g6", "G6"),
                quick_chip(app, "profswitch", "Profile"),
                quick_chip(app, "light", "Light"),
                quick_chip(app, "lock", "Win-Lock"),
                quick_chip(app, "ctrlwheelb", "Wheel Btn"),
                quick_chip(app, "mute", "Mute"),
                quick_chip(app, "volup", "Vol+"),
                quick_chip(app, "voldn", "Vol−"),
            ]
            .spacing(6),
        ]
        .spacing(12),
    )
    .padding(18)
    .width(Length::Fill)
    .style(theme::card);

    let mut form = column![
        row![
            container(
                text(app.selected_bind_key.to_uppercase())
                    .size(12)
                    .font(theme::FONT_BOLD)
                    .color(theme::TEXT_PRIMARY),
            )
            .padding([6, 14])
            .style(theme::pill_container),
            text("Action").size(12.5).color(theme::TEXT_MUTED),
            pick_list(ActionKind::ALL, Some(app.bind_kind), Message::BindKindChanged)
                .style(theme::pick_list_style)
                .menu_style(theme::pick_list_menu_style)
                .width(210)
                .text_size(12.5),
            Space::with_width(Length::Fill),
            button(text("Save").size(12).font(theme::FONT_SEMIBOLD))
                .style(theme::primary_btn)
                .padding([8, 18])
                .on_press(Message::SaveBinding),
            button(text("Reset").size(12))
                .style(theme::ghost_btn)
                .padding([8, 14])
                .on_press(Message::ResetBinding),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    ]
    .spacing(14);

    let detail: Option<Element<'_, Message>> = match app.bind_kind {
        ActionKind::System => Some(
            row![
                text("System Action").size(12.5).color(theme::TEXT_MUTED).width(130),
                pick_list(SystemAction::ALL, Some(app.bind_system), Message::BindSystemChanged)
                    .style(theme::pick_list_style)
                    .menu_style(theme::pick_list_menu_style)
                    .width(260)
                    .text_size(12.5),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into(),
        ),
        ActionKind::Key => Some(
            row![
                text("Shortcut").size(12.5).color(theme::TEXT_MUTED).width(130),
                button(
                    text(if app.capturing_key {
                        "Press any key…"
                    } else {
                        "Capture key"
                    })
                    .size(12)
                    .font(theme::FONT_SEMIBOLD),
                )
                .style(theme::chip(app.capturing_key))
                .padding([7, 14])
                .on_press(Message::ToggleKeyCapture),
                text(
                    app.bind_keycode
                        .map(|c| format!("evdev #{c}"))
                        .unwrap_or_else(|| "None".into()),
                )
                .size(12)
                .font(theme::FONT_MONO)
                .color(theme::ACCENT),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into(),
        ),
        ActionKind::MouseButton => Some(
            row![
                text("Mouse Button").size(12.5).color(theme::TEXT_MUTED).width(130),
                pick_list(MOUSE_OPTIONS, Some(app.bind_mouse), Message::BindMouseChanged)
                    .style(theme::pick_list_style)
                    .menu_style(theme::pick_list_menu_style)
                    .width(210)
                    .text_size(12.5),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into(),
        ),
        ActionKind::MouseScroll => Some(
            row![
                text("Direction").size(12.5).color(theme::TEXT_MUTED).width(130),
                button(text("Scroll Up").size(12))
                    .style(theme::chip(app.bind_scroll >= 0))
                    .padding([7, 14])
                    .on_press(Message::BindScrollChanged(1)),
                button(text("Scroll Down").size(12))
                    .style(theme::chip(app.bind_scroll < 0))
                    .padding([7, 14])
                    .on_press(Message::BindScrollChanged(-1)),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
        ),
        ActionKind::Text => Some(
            row![
                text("Text to type").size(12.5).color(theme::TEXT_MUTED).width(130),
                text_input("Type text…", &app.bind_text)
                    .on_input(Message::BindTextChanged)
                    .style(theme::text_input_style)
                    .width(360)
                    .size(12.5)
                    .padding([8, 12]),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into(),
        ),
        ActionKind::Command => Some(
            row![
                text("Shell command").size(12.5).color(theme::TEXT_MUTED).width(130),
                text_input("e.g. konsole", &app.bind_command)
                    .on_input(Message::BindCommandChanged)
                    .style(theme::text_input_style)
                    .font(theme::FONT_MONO)
                    .width(360)
                    .size(12.5)
                    .padding([8, 12]),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into(),
        ),
        ActionKind::SwitchProfile => {
            let names: Vec<String> = app.profiles.iter().map(|p| p.name.clone()).collect();
            Some(
                row![
                    text("Profile").size(12.5).color(theme::TEXT_MUTED).width(130),
                    pick_list(names, app.bind_profile.clone(), Message::BindProfileChanged)
                        .style(theme::pick_list_style)
                        .menu_style(theme::pick_list_menu_style)
                        .width(240)
                        .text_size(12.5),
                ]
                .spacing(12)
                .align_y(Alignment::Center)
                .into(),
            )
        }
        ActionKind::BrightnessStep => Some(
            row![
                text("Step (%)").size(12.5).color(theme::TEXT_MUTED).width(130),
                text_input("10", &app.bind_brightness_delta)
                    .on_input(Message::BindBrightnessDeltaChanged)
                    .style(theme::text_input_style)
                    .font(theme::FONT_MONO)
                    .width(100)
                    .size(12.5)
                    .padding([8, 12]),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into(),
        ),
        _ => None,
    };

    if let Some(d) = detail {
        form = form.push(d);
    }

    let inspector = container(form).padding(20).width(Length::Fill).style(theme::card);

    let mut active_row = row![].spacing(8).align_y(Alignment::Center);
    if app.bindings.bindings.is_empty() {
        active_row = active_row.push(
            text("No custom key bindings yet.")
                .size(12)
                .color(theme::TEXT_DIM),
        );
    } else {
        for (k, act) in app.bindings.bindings.iter().take(10) {
            active_row = active_row.push(
                button(text(format!("{}: {}", k.to_uppercase(), act.summary())).size(11.5))
                    .style(theme::chip(k == &app.selected_bind_key))
                    .padding([5, 10])
                    .on_press(Message::Keyboard(crate::keyboard::KeyboardEvent::BindSelect(
                        k.clone(),
                    ))),
            );
        }
    }

    let summary = container(
        column![
            text("ACTIVE BINDINGS")
                .size(10.5)
                .font(theme::FONT_SEMIBOLD)
                .color(theme::TEXT_DIM),
            active_row,
        ]
        .spacing(8),
    )
    .padding(16)
    .width(Length::Fill)
    .style(theme::recessed_card);

    column![hero, inspector, summary].spacing(14).into()
}

fn quick_chip<'a>(app: &App, id: &'static str, label: &'static str) -> Element<'a, Message> {
    let active = app.selected_bind_key == id;
    let bound = app.bound_keys.contains(id);
    let txt = if bound {
        format!("• {label}")
    } else {
        label.to_string()
    };
    button(text(txt).size(11).font(theme::FONT_SEMIBOLD))
        .style(theme::chip(active))
        .padding([5, 10])
        .on_press(Message::Keyboard(crate::keyboard::KeyboardEvent::BindSelect(
            id.into(),
        )))
        .into()
}
