//! Keys view: full-bleed keyboard stage + docked 330px right inspector.

use iced::widget::{
    button, canvas, column, container, pick_list, row, scrollable, text, text_input, Space,
};
use iced::{Alignment, Element, Length};

use crate::icons;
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
    .height(Length::Fill);

    let mut active_strip = row![].spacing(6).align_y(Alignment::Center);
    if app.bindings.bindings.is_empty() {
        active_strip = active_strip.push(
            text("No custom bindings yet — click any key to remap it.")
                .size(12)
                .color(theme::TEXT_DIM),
        );
    } else {
        for (k, act) in app.bindings.bindings.iter().take(8) {
            active_strip = active_strip.push(
                button(
                    text(format!("{} · {}", k.to_uppercase(), act.summary()))
                        .size(11.5)
                        .font(theme::FONT_MEDIUM),
                )
                .style(theme::chip(k == &app.selected_bind_key))
                .padding([5, 10])
                .on_press(Message::Keyboard(crate::keyboard::KeyboardEvent::BindSelect(
                    k.clone(),
                ))),
            );
        }
    }

    let stage = column![
        row![
            text("Key Remapping")
                .size(16)
                .font(theme::FONT_SEMIBOLD)
                .color(theme::TEXT_PRIMARY),
            text("Click any physical button")
                .size(12.5)
                .color(theme::TEXT_DIM),
            Space::with_width(Length::Fill),
            text("LightEdge & wheel ring locked")
                .size(11.5)
                .color(theme::TEXT_DIM),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
        container(Element::from(kb_canvas).map(Message::Keyboard))
            .width(Length::Fill)
            .height(Length::FillPortion(5)),
        row![
            quick_chip(app, "g1", "G1"),
            quick_chip(app, "g2", "G2"),
            quick_chip(app, "g3", "G3"),
            quick_chip(app, "g4", "G4"),
            quick_chip(app, "g5", "G5"),
            quick_chip(app, "g6", "G6"),
            quick_chip(app, "profswitch", "Profile"),
            quick_chip(app, "light", "Light"),
            quick_chip(app, "lock", "Lock"),
            quick_chip(app, "ctrlwheelb", "Dial"),
            quick_chip(app, "mute", "Mute"),
            quick_chip(app, "volup", "Vol+"),
            quick_chip(app, "voldn", "Vol−"),
        ]
        .spacing(6),
        Space::with_height(4),
        text("ACTIVE BINDINGS")
            .size(10)
            .font(theme::FONT_SEMIBOLD)
            .color(theme::TEXT_DIM),
        active_strip,
    ]
    .padding([20, 26])
    .spacing(12)
    .width(Length::Fill)
    .height(Length::Fill);

    // Docked Right Inspector Drawer (330px)
    let mut insp = column![
        text("KEY INSPECTOR")
            .size(10)
            .font(theme::FONT_SEMIBOLD)
            .color(theme::TEXT_DIM),
        row![
            container(
                text(app.selected_bind_key.to_uppercase())
                    .size(14)
                    .font(theme::FONT_BOLD)
                    .color(theme::TEXT_PRIMARY),
            )
            .padding([7, 14])
            .style(theme::recessed_card),
            Space::with_width(Length::Fill),
            if app.bound_keys.contains(&app.selected_bind_key) {
                Element::from(
                    text("BOUND")
                        .size(10)
                        .font(theme::FONT_BOLD)
                        .color(theme::EMERALD),
                )
            } else {
                Element::from(text("DEFAULT").size(10).color(theme::TEXT_DIM))
            },
        ]
        .align_y(Alignment::Center),
        column![
            text("Action Type")
                .size(12)
                .font(theme::FONT_MEDIUM)
                .color(theme::TEXT_MUTED),
            pick_list(ActionKind::ALL, Some(app.bind_kind), Message::BindKindChanged)
                .style(theme::pick_list_style)
                .menu_style(theme::pick_list_menu_style)
                .width(Length::Fill)
                .text_size(12.5),
        ]
        .spacing(6),
    ]
    .spacing(16);

    let detail: Option<Element<'_, Message>> = match app.bind_kind {
        ActionKind::System => Some(
            column![
                text("System Action")
                    .size(12)
                    .font(theme::FONT_MEDIUM)
                    .color(theme::TEXT_MUTED),
                pick_list(
                    SystemAction::ALL,
                    Some(app.bind_system),
                    Message::BindSystemChanged,
                )
                .style(theme::pick_list_style)
                .menu_style(theme::pick_list_menu_style)
                .width(Length::Fill)
                .text_size(12.5),
            ]
            .spacing(6)
            .into(),
        ),
        ActionKind::Key => Some(
            column![
                text("Shortcut Key")
                    .size(12)
                    .font(theme::FONT_MEDIUM)
                    .color(theme::TEXT_MUTED),
                row![
                    button(
                        text(if app.capturing_key {
                            "Press any key…"
                        } else {
                            "Capture key"
                        })
                        .size(12)
                        .font(theme::FONT_MEDIUM),
                    )
                    .style(theme::chip(app.capturing_key))
                    .padding([8, 14])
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
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(6)
            .into(),
        ),
        ActionKind::MouseButton => Some(
            column![
                text("Mouse Button")
                    .size(12)
                    .font(theme::FONT_MEDIUM)
                    .color(theme::TEXT_MUTED),
                pick_list(MOUSE_OPTIONS, Some(app.bind_mouse), Message::BindMouseChanged)
                    .style(theme::pick_list_style)
                    .menu_style(theme::pick_list_menu_style)
                    .width(Length::Fill)
                    .text_size(12.5),
            ]
            .spacing(6)
            .into(),
        ),
        ActionKind::MouseScroll => Some(
            column![
                text("Direction")
                    .size(12)
                    .font(theme::FONT_MEDIUM)
                    .color(theme::TEXT_MUTED),
                row![
                    button(
                        container(text("Scroll Up").size(12))
                            .width(Length::Fill)
                            .center_x(Length::Fill),
                    )
                    .width(Length::Fill)
                    .style(theme::chip(app.bind_scroll >= 0))
                    .padding([8, 10])
                    .on_press(Message::BindScrollChanged(1)),
                    button(
                        container(text("Scroll Down").size(12))
                            .width(Length::Fill)
                            .center_x(Length::Fill),
                    )
                    .width(Length::Fill)
                    .style(theme::chip(app.bind_scroll < 0))
                    .padding([8, 10])
                    .on_press(Message::BindScrollChanged(-1)),
                ]
                .spacing(6),
            ]
            .spacing(6)
            .into(),
        ),
        ActionKind::Text => Some(
            column![
                text("Text to Type")
                    .size(12)
                    .font(theme::FONT_MEDIUM)
                    .color(theme::TEXT_MUTED),
                text_input("Enter text…", &app.bind_text)
                    .on_input(Message::BindTextChanged)
                    .style(theme::text_input_style)
                    .width(Length::Fill)
                    .size(12.5)
                    .padding([8, 10]),
            ]
            .spacing(6)
            .into(),
        ),
        ActionKind::Command => Some(
            column![
                text("Shell Command")
                    .size(12)
                    .font(theme::FONT_MEDIUM)
                    .color(theme::TEXT_MUTED),
                text_input("e.g. konsole", &app.bind_command)
                    .on_input(Message::BindCommandChanged)
                    .style(theme::text_input_style)
                    .font(theme::FONT_MONO)
                    .width(Length::Fill)
                    .size(12.5)
                    .padding([8, 10]),
            ]
            .spacing(6)
            .into(),
        ),
        ActionKind::SwitchProfile => {
            let names: Vec<String> = app.profiles.iter().map(|p| p.name.clone()).collect();
            Some(
                column![
                    text("Target Profile")
                        .size(12)
                        .font(theme::FONT_MEDIUM)
                        .color(theme::TEXT_MUTED),
                    pick_list(names, app.bind_profile.clone(), Message::BindProfileChanged)
                        .style(theme::pick_list_style)
                        .menu_style(theme::pick_list_menu_style)
                        .width(Length::Fill)
                        .text_size(12.5),
                ]
                .spacing(6)
                .into(),
            )
        }
        ActionKind::BrightnessStep => Some(
            column![
                text("Step (%)")
                    .size(12)
                    .font(theme::FONT_MEDIUM)
                    .color(theme::TEXT_MUTED),
                text_input("10", &app.bind_brightness_delta)
                    .on_input(Message::BindBrightnessDeltaChanged)
                    .style(theme::text_input_style)
                    .font(theme::FONT_MONO)
                    .width(Length::Fill)
                    .size(12.5)
                    .padding([8, 10]),
            ]
            .spacing(6)
            .into(),
        ),
        _ => None,
    };

    if let Some(d) = detail {
        insp = insp.push(d);
    }

    insp = insp.push(Space::with_height(8));
    insp = insp.push(
        row![
            button(
                container(
                    row![
                        icons::icon(icons::CHECK, 14.0, iced::Color::WHITE),
                        text("Save Binding").size(12.5).font(theme::FONT_SEMIBOLD),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .center_x(Length::Fill),
            )
            .width(Length::Fill)
            .style(theme::primary_btn)
            .padding([9, 14])
            .on_press(Message::SaveBinding),
            button(icons::icon(icons::ROTATE_CCW, 14.0, theme::TEXT_MUTED))
                .style(theme::ghost_btn)
                .padding([9, 12])
                .on_press(Message::ResetBinding),
        ]
        .spacing(8),
    );

    let inspector = container(
        scrollable(insp.padding([22, 20]))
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

fn quick_chip<'a>(app: &App, id: &'static str, label: &'static str) -> Element<'a, Message> {
    let active = app.selected_bind_key == id;
    let bound = app.bound_keys.contains(id);
    let txt = if bound {
        format!("• {label}")
    } else {
        label.to_string()
    };
    button(text(txt).size(11).font(theme::FONT_MEDIUM))
        .style(theme::chip(active))
        .padding([5, 9])
        .on_press(Message::Keyboard(crate::keyboard::KeyboardEvent::BindSelect(
            id.into(),
        )))
        .into()
}
