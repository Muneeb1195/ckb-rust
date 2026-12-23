//! ckb-rust-gui: minimalist native Rust (`iced`) frontend for `ckb-rust-daemon`.

mod color_picker;
mod dbus;
mod icons;
mod keyboard;
mod model;
mod theme;
mod views;

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use ckb_devices::keymap::Keymap;
use iced::widget::{button, column, container, row, stack, text, Space};
use iced::{Alignment, Element, Length, Size, Subscription, Task, Theme};

use crate::keyboard::KeyboardEvent;
use crate::model::{
    build_effect_spec, default_wheel_profiles, format_hex, iced_key_to_evdev, parse_effect_spec,
    parse_hex, Action, ActionKind, BindingsConfig, BlendMode, DaemonSnapshot, DeviceDto,
    EffectKind, LayerDraft, MouseOption, ProfileDto, Rgb, StateChangedEvent, SystemAction, Tab,
    MOUSE_OPTIONS,
};

#[derive(Debug, Clone)]
pub enum Message {
    Loaded(Result<DaemonSnapshot, String>),
    StateChanged(StateChangedEvent),
    Tick,
    Refresh,
    SwitchTab(Tab),
    DismissToast,
    OpDone(Result<String, String>),
    EffectApplied(Result<String, String>),
    BrightnessApplied(Result<u8, String>),
    WinLockApplied(Result<bool, String>),
    PollRateApplied(Result<u32, String>),
    DeviceSwitched(Result<String, String>),
    BindingSaved(Result<(String, Action), String>),
    WheelModeApplied(Result<String, String>),
    WheelProfilesSaved(Result<(Vec<model::WheelProfile>, String), String>),
    ProfilesUpdated(Result<Vec<ProfileDto>, String>),
    ProfileApplied(Result<DaemonSnapshot, String>),
    ImportFilePicked(Result<Option<(String, String)>, String>),

    // Keyboard canvas
    Keyboard(KeyboardEvent),

    // Lighting
    SelectEffect(EffectKind),
    BrightnessChanged(u8),
    BrightnessCommit,
    SpeedChanged(f32),
    SetColor1(Rgb),
    SetColor1Hex(String),
    SetColor2(Rgb),
    SetColor2Hex(String),
    SelectColorSlot(u8),
    ToggleBrush,
    PaintSelectedKeys,
    PaintZone(&'static str),
    ClearPerKey,
    ApplyCurrentEffect,
    ToggleLayers,
    AddLayer,
    RemoveLayer(usize),
    LayerEffect(usize, EffectKind),
    LayerBlend(usize, BlendMode),
    LayerOpacity(usize, u8),
    LayerMask(usize, String),
    ApplyLayers,
    ClearLayers,

    // Keys
    BindKindChanged(ActionKind),
    BindSystemChanged(SystemAction),
    BindMouseChanged(MouseOption),
    BindScrollChanged(i32),
    BindTextChanged(String),
    BindCommandChanged(String),
    BindProfileChanged(String),
    BindBrightnessDeltaChanged(String),
    ToggleKeyCapture,
    KeyCaptured(iced::keyboard::Key),
    SaveBinding,
    ResetBinding,

    // Wheel
    WheelSelectEdit(usize),
    WheelToggleEnabled(usize, bool),
    WheelActivate(String),
    WheelAddProfile,
    WheelResetProfiles,
    WheelEditName(usize, String),
    WheelEditColor(usize, Rgb),
    WheelEditColorHex(usize, String),
    WheelEditCw(usize, Action),
    WheelEditCcw(usize, Action),
    WheelSaveProfiles,
    WheelDeleteProfile(usize),

    // Profiles
    ProfileNameChanged(String),
    SaveProfile,
    ImportCkb,
    ApplyProfile(String),
    DeleteProfile(String),

    // Device
    SetWinLock(bool),
    SetPollRate(u32),
    SelectDevice(String),
}

pub struct App {
    pub tab: Tab,
    pub connected: bool,
    pub keymap: &'static Keymap,
    pub devices: Vec<DeviceDto>,
    pub active_device: String,
    pub current_effect_raw: String,
    pub effect_kind: EffectKind,
    pub color1: Rgb,
    pub color1_hex: String,
    pub color2: Rgb,
    pub color2_hex: String,
    pub active_color_slot: u8,
    pub speed: f32,
    pub brightness_pct: u8,
    pub anim_time: f32,
    pub per_key: BTreeMap<String, Rgb>,
    pub selected_keys: HashSet<String>,
    pub brush_enabled: bool,
    pub show_layers: bool,
    pub layers: Vec<LayerDraft>,

    pub bindings: BindingsConfig,
    pub bound_keys: HashSet<String>,
    pub selected_bind_key: String,
    pub bind_kind: ActionKind,
    pub bind_system: SystemAction,
    pub bind_mouse: MouseOption,
    pub bind_scroll: i32,
    pub bind_text: String,
    pub bind_command: String,
    pub bind_profile: Option<String>,
    pub bind_brightness_delta: String,
    pub bind_keycode: Option<u16>,
    pub capturing_key: bool,

    pub editing_wheel_idx: usize,
    pub wheel_color_hex: String,

    pub profiles: Vec<ProfileDto>,
    pub profile_name_input: String,

    pub app_ver: u32,
    pub bld_ver: u32,
    pub poll_idx: u8,
    pub battery: (u8, u8),
    pub win_lock: bool,

    pub toast: Option<(String, bool)>,
}

impl App {
    pub fn new() -> (Self, Task<Message>) {
        let km = Keymap::by_name("k100").expect("k100 keymap exists");
        let app = Self {
            tab: Tab::Lighting,
            connected: false,
            keymap: km,
            devices: Vec::new(),
            active_device: String::new(),
            current_effect_raw: "off".into(),
            effect_kind: EffectKind::Rainbow,
            color1: [0x4f, 0x8c, 0xff],
            color1_hex: "#4f8cff".into(),
            color2: [0xff, 0x4d, 0x8d],
            color2_hex: "#ff4d8d".into(),
            active_color_slot: 0,
            speed: 0.2,
            brightness_pct: 100,
            anim_time: 0.0,
            per_key: BTreeMap::new(),
            selected_keys: HashSet::new(),
            brush_enabled: false,
            show_layers: false,
            layers: Vec::new(),
            bindings: BindingsConfig::default(),
            bound_keys: HashSet::new(),
            selected_bind_key: "g1".into(),
            bind_kind: ActionKind::Default,
            bind_system: SystemAction::VolumeUp,
            bind_mouse: MOUSE_OPTIONS[0],
            bind_scroll: 1,
            bind_text: String::new(),
            bind_command: String::new(),
            bind_profile: None,
            bind_brightness_delta: "10".into(),
            bind_keycode: None,
            capturing_key: false,
            editing_wheel_idx: 0,
            wheel_color_hex: "#00d2ff".into(),
            profiles: Vec::new(),
            profile_name_input: String::new(),
            app_ver: 0,
            bld_ver: 0,
            poll_idx: 0,
            battery: (0, 0),
            win_lock: false,
            toast: None,
        };
        (app, Task::perform(dbus::load_snapshot(), Message::Loaded))
    }

    pub fn active_wheel_color(&self) -> Rgb {
        self.bindings
            .wheel_profiles
            .iter()
            .find(|p| p.id == self.bindings.active_wheel)
            .map(|p| p.color)
            .unwrap_or([0, 210, 255])
    }

    fn apply_snapshot(&mut self, snap: DaemonSnapshot) {
        self.connected = true;
        self.devices = snap.devices;
        self.active_device = snap.active_device;
        self.current_effect_raw = snap.effect.clone();
        let (kind, c1, c2, speed, pk) = parse_effect_spec(&snap.effect);
        self.effect_kind = kind;
        self.color1 = c1;
        self.color1_hex = format_hex(c1);
        self.color2 = c2;
        self.color2_hex = format_hex(c2);
        self.speed = speed;
        self.per_key = pk;
        self.brightness_pct = snap.brightness_pct;
        self.app_ver = snap.app_ver;
        self.bld_ver = snap.bld_ver;
        self.poll_idx = snap.poll_idx;
        self.battery = snap.battery;
        self.win_lock = snap.win_lock;
        self.bindings = snap.bindings;
        self.bound_keys = self.bindings.bindings.keys().cloned().collect();
        self.profiles = snap.profiles;
        if self.bind_profile.is_none() {
            self.bind_profile = self.profiles.first().map(|p| p.name.clone());
        }
        self.sync_bind_editor();
    }

    fn sync_bind_editor(&mut self) {
        self.capturing_key = false;
        match self.bindings.bindings.get(&self.selected_bind_key) {
            None | Some(Action::Default) => {
                self.bind_kind = ActionKind::Default;
            }
            Some(Action::Disabled) => {
                self.bind_kind = ActionKind::Disabled;
            }
            Some(Action::System { action }) => {
                self.bind_kind = ActionKind::System;
                self.bind_system = *action;
            }
            Some(Action::Key { code }) => {
                self.bind_kind = ActionKind::Key;
                self.bind_keycode = Some(*code);
            }
            Some(Action::MouseButton { button }) => {
                self.bind_kind = ActionKind::MouseButton;
                self.bind_mouse = MOUSE_OPTIONS
                    .iter()
                    .copied()
                    .find(|m| m.code == *button)
                    .unwrap_or(MOUSE_OPTIONS[0]);
            }
            Some(Action::MouseScroll { delta }) => {
                self.bind_kind = ActionKind::MouseScroll;
                self.bind_scroll = if *delta >= 0 { 1 } else { -1 };
            }
            Some(Action::Text { text }) => {
                self.bind_kind = ActionKind::Text;
                self.bind_text = text.clone();
            }
            Some(Action::Command { command }) => {
                self.bind_kind = ActionKind::Command;
                self.bind_command = command.clone();
            }
            Some(Action::SwitchProfile { name }) => {
                self.bind_kind = ActionKind::SwitchProfile;
                self.bind_profile = Some(name.clone());
            }
            Some(Action::CycleProfile) => {
                self.bind_kind = ActionKind::CycleProfile;
            }
            Some(Action::BrightnessStep { delta }) => {
                self.bind_kind = ActionKind::BrightnessStep;
                self.bind_brightness_delta = delta.to_string();
            }
            _ => {
                self.bind_kind = ActionKind::Default;
            }
        }
    }

    fn build_current_action(&self) -> Result<Action, String> {
        Ok(match self.bind_kind {
            ActionKind::Default => Action::Default,
            ActionKind::Disabled => Action::Disabled,
            ActionKind::System => Action::System {
                action: self.bind_system,
            },
            ActionKind::Key => {
                let code = self
                    .bind_keycode
                    .ok_or_else(|| "Capture a key first".to_string())?;
                Action::Key { code }
            }
            ActionKind::MouseButton => Action::MouseButton {
                button: self.bind_mouse.code,
            },
            ActionKind::MouseScroll => Action::MouseScroll {
                delta: self.bind_scroll,
            },
            ActionKind::Text => {
                if self.bind_text.is_empty() {
                    return Err("Enter text to type".into());
                }
                Action::Text {
                    text: self.bind_text.clone(),
                }
            }
            ActionKind::Command => {
                if self.bind_command.trim().is_empty() {
                    return Err("Enter a shell command".into());
                }
                Action::Command {
                    command: self.bind_command.trim().to_string(),
                }
            }
            ActionKind::SwitchProfile => {
                let name = self
                    .bind_profile
                    .clone()
                    .ok_or_else(|| "Select a profile first".to_string())?;
                Action::SwitchProfile { name }
            }
            ActionKind::CycleProfile => Action::CycleProfile,
            ActionKind::BrightnessStep => {
                let delta: i8 = self
                    .bind_brightness_delta
                    .trim()
                    .parse()
                    .map_err(|_| "Enter a number between -100 and 100".to_string())?;
                Action::BrightnessStep {
                    delta: delta.clamp(-100, 100),
                }
            }
        })
    }

    fn show_toast(&mut self, msg: impl Into<String>, is_err: bool) {
        self.toast = Some((msg.into(), is_err));
    }

    fn push_effect(&self) -> Task<Message> {
        let spec = build_effect_spec(
            self.effect_kind,
            self.color1,
            self.color2,
            self.speed,
            &self.per_key,
        );
        Task::perform(dbus::set_effect(spec), Message::EffectApplied)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Loaded(Ok(snap)) => {
                self.apply_snapshot(snap);
                Task::none()
            }
            Message::Loaded(Err(e)) => {
                self.connected = false;
                self.show_toast(e, true);
                Task::none()
            }
            Message::StateChanged(ev) => {
                self.connected = true;
                self.current_effect_raw = ev.effect.clone();
                let (kind, c1, c2, speed, pk) = parse_effect_spec(&ev.effect);
                self.effect_kind = kind;
                self.color1 = c1;
                self.color1_hex = format_hex(c1);
                self.color2 = c2;
                self.color2_hex = format_hex(c2);
                self.speed = speed;
                if kind == EffectKind::PerKey {
                    self.per_key = pk;
                }
                self.brightness_pct = ev.brightness_pct;
                self.bindings.active_wheel = ev.wheel_mode;
                self.win_lock = ev.win_lock;
                Task::none()
            }
            Message::Tick => {
                self.anim_time += 0.033;
                Task::none()
            }
            Message::Refresh => Task::perform(dbus::load_snapshot(), Message::Loaded),
            Message::SwitchTab(t) => {
                self.tab = t;
                self.capturing_key = false;
                Task::none()
            }
            Message::DismissToast => {
                self.toast = None;
                Task::none()
            }
            Message::OpDone(Ok(msg)) => {
                self.show_toast(msg, false);
                Task::none()
            }
            Message::OpDone(Err(e)) => {
                self.show_toast(e, true);
                Task::none()
            }
            Message::EffectApplied(Ok(name)) => {
                self.current_effect_raw = name;
                Task::none()
            }
            Message::EffectApplied(Err(e)) => {
                self.show_toast(e, true);
                Task::none()
            }
            Message::BrightnessApplied(Ok(pct)) => {
                self.brightness_pct = pct;
                Task::none()
            }
            Message::BrightnessApplied(Err(e)) => {
                self.show_toast(e, true);
                Task::none()
            }
            Message::WinLockApplied(Ok(locked)) => {
                self.win_lock = locked;
                self.show_toast(if locked { "Win-Lock enabled" } else { "Win-Lock disabled" }, false);
                Task::none()
            }
            Message::WinLockApplied(Err(e)) => {
                self.show_toast(e, true);
                Task::none()
            }
            Message::PollRateApplied(Ok(hz)) => {
                self.poll_idx = ckb_devices::protocol::bragi::poll_index(hz as u16).unwrap_or(0);
                self.show_toast(format!("Polling rate set to {hz} Hz"), false);
                Task::none()
            }
            Message::PollRateApplied(Err(e)) => {
                self.show_toast(e, true);
                Task::none()
            }
            Message::DeviceSwitched(Ok(id)) => {
                self.active_device = id;
                self.show_toast("Switched active device", false);
                Task::perform(dbus::load_snapshot(), Message::Loaded)
            }
            Message::DeviceSwitched(Err(e)) => {
                self.show_toast(e, true);
                Task::none()
            }
            Message::BindingSaved(Ok((key_id, action))) => {
                if action == Action::Default {
                    self.bindings.bindings.remove(&key_id);
                    self.bound_keys.remove(&key_id);
                    self.show_toast(format!("Reset {}", key_id.to_uppercase()), false);
                } else {
                    self.bindings.bindings.insert(key_id.clone(), action);
                    self.bound_keys.insert(key_id.clone());
                    self.show_toast(format!("Saved {}", key_id.to_uppercase()), false);
                }
                Task::none()
            }
            Message::BindingSaved(Err(e)) => {
                self.show_toast(e, true);
                Task::none()
            }
            Message::WheelModeApplied(Ok(id)) => {
                self.bindings.active_wheel = id;
                self.show_toast("Switched Control Wheel mode", false);
                Task::none()
            }
            Message::WheelModeApplied(Err(e)) => {
                self.show_toast(e, true);
                Task::none()
            }
            Message::WheelProfilesSaved(Ok((profiles, active))) => {
                self.bindings.wheel_profiles = profiles;
                self.bindings.active_wheel = active;
                self.show_toast("Control Wheel profiles saved", false);
                Task::none()
            }
            Message::WheelProfilesSaved(Err(e)) => {
                self.show_toast(e, true);
                Task::none()
            }
            Message::ProfilesUpdated(Ok(list)) => {
                self.profiles = list;
                self.profile_name_input.clear();
                self.show_toast("Profiles updated", false);
                Task::none()
            }
            Message::ProfilesUpdated(Err(e)) => {
                self.show_toast(e, true);
                Task::none()
            }
            Message::ProfileApplied(Ok(snap)) => {
                self.apply_snapshot(snap);
                self.show_toast("Profile applied", false);
                Task::none()
            }
            Message::ProfileApplied(Err(e)) => {
                self.show_toast(e, true);
                Task::none()
            }
            Message::ImportFilePicked(Ok(Some((name, contents)))) => {
                Task::perform(dbus::import_ckb_profile(name, contents), Message::ProfilesUpdated)
            }
            Message::ImportFilePicked(Ok(None)) => Task::none(),
            Message::ImportFilePicked(Err(e)) => {
                self.show_toast(e, true);
                Task::none()
            }

            // Keyboard canvas events
            Message::Keyboard(KeyboardEvent::LightingSelect(ids, additive)) => {
                if !additive {
                    self.selected_keys.clear();
                }
                for id in ids {
                    self.selected_keys.insert(id);
                }
                Task::none()
            }
            Message::Keyboard(KeyboardEvent::LightingPaint(id)) => {
                self.effect_kind = EffectKind::PerKey;
                self.per_key.insert(id, self.color1);
                self.push_effect()
            }
            Message::Keyboard(KeyboardEvent::BindSelect(id)) => {
                self.selected_bind_key = id;
                self.sync_bind_editor();
                Task::none()
            }

            // Lighting controls
            Message::SelectEffect(kind) => {
                self.effect_kind = kind;
                if kind.uses_speed() {
                    self.speed = kind.default_speed();
                }
                self.push_effect()
            }
            Message::BrightnessChanged(pct) => {
                self.brightness_pct = pct;
                Task::none()
            }
            Message::BrightnessCommit => Task::perform(
                dbus::set_brightness_percent(self.brightness_pct),
                Message::BrightnessApplied,
            ),
            Message::SpeedChanged(sp) => {
                self.speed = sp;
                Task::none()
            }
            Message::SetColor1(c) => {
                self.color1 = c;
                self.color1_hex = format_hex(c);
                Task::none()
            }
            Message::SetColor1Hex(s) => {
                self.color1_hex = s.clone();
                if let Some(rgb) = parse_hex(&s) {
                    self.color1 = rgb;
                }
                Task::none()
            }
            Message::SetColor2(c) => {
                self.color2 = c;
                self.color2_hex = format_hex(c);
                Task::none()
            }
            Message::SetColor2Hex(s) => {
                self.color2_hex = s.clone();
                if let Some(rgb) = parse_hex(&s) {
                    self.color2 = rgb;
                }
                Task::none()
            }
            Message::SelectColorSlot(slot) => {
                self.active_color_slot = slot;
                Task::none()
            }
            Message::ToggleBrush => {
                self.brush_enabled = !self.brush_enabled;
                if self.brush_enabled {
                    self.effect_kind = EffectKind::PerKey;
                }
                Task::none()
            }
            Message::PaintSelectedKeys => {
                self.effect_kind = EffectKind::PerKey;
                for k in self.selected_keys.iter() {
                    self.per_key.insert(k.clone(), self.color1);
                }
                self.push_effect()
            }
            Message::PaintZone(tok) => {
                self.effect_kind = EffectKind::PerKey;
                let leds = self.keymap.resolve_mask(&[tok.to_string()]);
                for k in &self.keymap.keys {
                    if leds.contains(&usize::from(k.led)) {
                        self.per_key.insert(k.id.clone(), self.color1);
                    }
                }
                self.push_effect()
            }
            Message::ClearPerKey => {
                self.per_key.clear();
                self.push_effect()
            }
            Message::ApplyCurrentEffect => self.push_effect(),
            Message::ToggleLayers => {
                self.show_layers = !self.show_layers;
                Task::none()
            }
            Message::AddLayer => {
                self.show_layers = true;
                let kind = if self.layers.is_empty() {
                    EffectKind::Rainbow
                } else {
                    EffectKind::Solid
                };
                self.layers.push(LayerDraft::new(kind, self.color1));
                Task::none()
            }
            Message::RemoveLayer(i) => {
                if i < self.layers.len() {
                    self.layers.remove(i);
                }
                Task::none()
            }
            Message::LayerEffect(i, k) => {
                if let Some(l) = self.layers.get_mut(i) {
                    l.kind = k;
                }
                Task::none()
            }
            Message::LayerBlend(i, b) => {
                if let Some(l) = self.layers.get_mut(i) {
                    l.blend = b;
                }
                Task::none()
            }
            Message::LayerOpacity(i, o) => {
                if let Some(l) = self.layers.get_mut(i) {
                    l.opacity = o;
                }
                Task::none()
            }
            Message::LayerMask(i, m) => {
                if let Some(l) = self.layers.get_mut(i) {
                    l.mask = m;
                }
                Task::none()
            }
            Message::ApplyLayers => {
                let spec = self
                    .layers
                    .iter()
                    .map(LayerDraft::to_spec)
                    .collect::<Vec<_>>()
                    .join(",");
                if spec.is_empty() {
                    return Task::none();
                }
                Task::perform(dbus::set_effect(spec), Message::EffectApplied)
            }
            Message::ClearLayers => {
                self.layers.clear();
                Task::none()
            }

            // Keys
            Message::BindKindChanged(k) => {
                self.bind_kind = k;
                self.capturing_key = false;
                Task::none()
            }
            Message::BindSystemChanged(a) => {
                self.bind_system = a;
                Task::none()
            }
            Message::BindMouseChanged(m) => {
                self.bind_mouse = m;
                Task::none()
            }
            Message::BindScrollChanged(d) => {
                self.bind_scroll = d;
                Task::none()
            }
            Message::BindTextChanged(s) => {
                self.bind_text = s;
                Task::none()
            }
            Message::BindCommandChanged(s) => {
                self.bind_command = s;
                Task::none()
            }
            Message::BindProfileChanged(s) => {
                self.bind_profile = Some(s);
                Task::none()
            }
            Message::BindBrightnessDeltaChanged(s) => {
                self.bind_brightness_delta = s;
                Task::none()
            }
            Message::ToggleKeyCapture => {
                self.capturing_key = !self.capturing_key;
                Task::none()
            }
            Message::KeyCaptured(key) => {
                if self.capturing_key {
                    self.capturing_key = false;
                    if let Some(code) = iced_key_to_evdev(&key) {
                        self.bind_keycode = Some(code);
                    } else {
                        self.show_toast("Key not supported for capture", true);
                    }
                }
                Task::none()
            }
            Message::SaveBinding => match self.build_current_action() {
                Ok(action) => Task::perform(
                    dbus::set_binding(self.selected_bind_key.clone(), action),
                    Message::BindingSaved,
                ),
                Err(e) => {
                    self.show_toast(e, true);
                    Task::none()
                }
            },
            Message::ResetBinding => Task::perform(
                dbus::set_binding(self.selected_bind_key.clone(), Action::Default),
                Message::BindingSaved,
            ),

            // Wheel
            Message::WheelSelectEdit(idx) => {
                self.editing_wheel_idx = idx;
                if let Some(p) = self.bindings.wheel_profiles.get(idx) {
                    self.wheel_color_hex = format_hex(p.color);
                }
                Task::none()
            }
            Message::WheelToggleEnabled(idx, v) => {
                if let Some(p) = self.bindings.wheel_profiles.get_mut(idx) {
                    p.enabled = v;
                }
                Task::none()
            }
            Message::WheelActivate(id) => {
                Task::perform(dbus::set_wheel_mode(id), Message::WheelModeApplied)
            }
            Message::WheelAddProfile => {
                let n = self.bindings.wheel_profiles.len() + 1;
                let id = format!("custom_{n}");
                self.bindings.wheel_profiles.push(model::WheelProfile {
                    id,
                    name: format!("Custom {n}"),
                    color: [0x4f, 0x8c, 0xff],
                    enabled: true,
                    cw: Action::System {
                        action: SystemAction::VolumeUp,
                    },
                    ccw: Action::System {
                        action: SystemAction::VolumeDown,
                    },
                });
                self.editing_wheel_idx = self.bindings.wheel_profiles.len() - 1;
                Task::none()
            }
            Message::WheelResetProfiles => {
                self.bindings.wheel_profiles = default_wheel_profiles();
                self.bindings.active_wheel = "volume".into();
                self.editing_wheel_idx = 0;
                Task::perform(
                    dbus::save_wheel_profiles(
                        self.bindings.wheel_profiles.clone(),
                        self.bindings.active_wheel.clone(),
                    ),
                    Message::WheelProfilesSaved,
                )
            }
            Message::WheelEditName(idx, s) => {
                if let Some(p) = self.bindings.wheel_profiles.get_mut(idx) {
                    p.name = s;
                }
                Task::none()
            }
            Message::WheelEditColor(idx, c) => {
                if let Some(p) = self.bindings.wheel_profiles.get_mut(idx) {
                    p.color = c;
                    self.wheel_color_hex = format_hex(c);
                }
                Task::none()
            }
            Message::WheelEditColorHex(idx, s) => {
                if let Some(rgb) = parse_hex(&s) {
                    if let Some(p) = self.bindings.wheel_profiles.get_mut(idx) {
                        p.color = rgb;
                    }
                }
                self.wheel_color_hex = s;
                Task::none()
            }
            Message::WheelEditCw(idx, a) => {
                if let Some(p) = self.bindings.wheel_profiles.get_mut(idx) {
                    p.cw = a;
                }
                Task::none()
            }
            Message::WheelEditCcw(idx, a) => {
                if let Some(p) = self.bindings.wheel_profiles.get_mut(idx) {
                    p.ccw = a;
                }
                Task::none()
            }
            Message::WheelSaveProfiles => Task::perform(
                dbus::save_wheel_profiles(
                    self.bindings.wheel_profiles.clone(),
                    self.bindings.active_wheel.clone(),
                ),
                Message::WheelProfilesSaved,
            ),
            Message::WheelDeleteProfile(idx) => {
                if self.bindings.wheel_profiles.len() <= 1 {
                    self.show_toast("Keep at least one wheel profile", true);
                    return Task::none();
                }
                if idx < self.bindings.wheel_profiles.len() {
                    self.bindings.wheel_profiles.remove(idx);
                    self.editing_wheel_idx = idx.saturating_sub(1);
                    if !self
                        .bindings
                        .wheel_profiles
                        .iter()
                        .any(|p| p.id == self.bindings.active_wheel)
                    {
                        self.bindings.active_wheel = self.bindings.wheel_profiles[0].id.clone();
                    }
                    return Task::perform(
                        dbus::save_wheel_profiles(
                            self.bindings.wheel_profiles.clone(),
                            self.bindings.active_wheel.clone(),
                        ),
                        Message::WheelProfilesSaved,
                    );
                }
                Task::none()
            }

            // Profiles
            Message::ProfileNameChanged(s) => {
                self.profile_name_input = s;
                Task::none()
            }
            Message::SaveProfile => {
                let name = self.profile_name_input.trim().to_string();
                if name.is_empty() {
                    self.show_toast("Enter a profile name", true);
                    return Task::none();
                }
                let lvl = match self.brightness_pct {
                    0 => 0,
                    1..=49 => 1,
                    50..=83 => 2,
                    _ => 3,
                };
                Task::perform(
                    dbus::save_profile(name, self.current_effect_raw.clone(), lvl),
                    Message::ProfilesUpdated,
                )
            }
            Message::ImportCkb => {
                Task::perform(dbus::import_ckb_dialog(), Message::ImportFilePicked)
            }
            Message::ApplyProfile(name) => {
                Task::perform(dbus::apply_profile(name), Message::ProfileApplied)
            }
            Message::DeleteProfile(name) => {
                Task::perform(dbus::delete_profile(name), Message::ProfilesUpdated)
            }

            // Device
            Message::SetWinLock(locked) => {
                Task::perform(dbus::set_win_lock(locked), Message::WinLockApplied)
            }
            Message::SetPollRate(hz) => {
                Task::perform(dbus::set_poll_rate(hz), Message::PollRateApplied)
            }
            Message::SelectDevice(id) => {
                Task::perform(dbus::set_active_device(id), Message::DeviceSwitched)
            }
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let rail = container(
            column![
                container(icons::icon(icons::LOGO, 22.0, theme::ACCENT))
                    .padding([12, 0]),
                Space::with_height(10),
                rail_btn(icons::SUN, "Light", Tab::Lighting, self.tab),
                rail_btn(icons::KEYBOARD, "Keys", Tab::Keys, self.tab),
                rail_btn(icons::DISC, "Wheel", Tab::Wheel, self.tab),
                rail_btn(icons::LAYERS, "Saved", Tab::Profiles, self.tab),
                rail_btn(icons::CPU, "Device", Tab::Device, self.tab),
                Space::with_height(Length::Fill),
                button(
                    column![
                        icons::icon(
                            if self.win_lock {
                                icons::LOCK
                            } else {
                                icons::UNLOCK
                            },
                            17.0,
                            if self.win_lock {
                                theme::DANGER
                            } else {
                                theme::TEXT_DIM
                            },
                        ),
                        text("Lock")
                            .size(10)
                            .font(theme::FONT_MEDIUM)
                            .color(if self.win_lock {
                                theme::DANGER
                            } else {
                                theme::TEXT_DIM
                            }),
                    ]
                    .spacing(3)
                    .align_x(Alignment::Center),
                )
                .width(56)
                .padding([8, 4])
                .style(if self.win_lock {
                    theme::danger_btn
                } else {
                    theme::ghost_btn
                })
                .on_press(Message::SetWinLock(!self.win_lock)),
                row![
                    container(Space::new(7, 7)).style(theme::color_dot(if self.connected {
                        [0x10, 0xb9, 0x81]
                    } else {
                        [0xef, 0x44, 0x44]
                    })),
                    text(if self.connected { "Live" } else { "Off" })
                        .size(10)
                        .font(theme::FONT_MEDIUM)
                        .color(if self.connected {
                            theme::EMERALD
                        } else {
                            theme::DANGER
                        }),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            ]
            .spacing(6)
            .padding([10, 8])
            .align_x(Alignment::Center),
        )
        .width(Length::Fixed(72.0))
        .height(Length::Fill)
        .style(theme::rail_bar);

        let body: Element<'_, Message> = match self.tab {
            Tab::Lighting => views::lighting::view(self),
            Tab::Keys => views::keys::view(self),
            Tab::Wheel => views::wheel::view(self),
            Tab::Profiles => views::profiles::view(self),
            Tab::Device => views::device::view(self),
        };

        let shell = row![
            rail,
            container(Space::new(1, Length::Fill))
                .height(Length::Fill)
                .style(theme::divider),
            body,
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        if let Some((msg, is_err)) = &self.toast {
            let toast = container(
                container(
                    row![
                        text(msg).size(12).color(theme::TEXT_PRIMARY),
                        button(text("×").size(13))
                            .style(theme::ghost_btn)
                            .padding([1, 7])
                            .on_press(Message::DismissToast),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .padding([9, 14])
                .style(theme::toast_style(*is_err)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(18)
            .align_x(Alignment::Center)
            .align_y(Alignment::End);
            stack![shell, toast].into()
        } else {
            shell.into()
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![dbus::state_changed_subscription().map(Message::StateChanged)];

        // Only tick the 30 FPS animation clock while viewing an animated effect on Lighting.
        if self.tab == Tab::Lighting && self.effect_kind.uses_speed() {
            subs.push(iced::time::every(Duration::from_millis(33)).map(|_| Message::Tick));
        }

        if self.capturing_key {
            subs.push(iced::keyboard::on_key_press(|key, _mods| {
                Some(Message::KeyCaptured(key))
            }));
        }

        Subscription::batch(subs)
    }

    pub fn theme(&self) -> Theme {
        theme::app_theme()
    }
}

fn rail_btn(
    icon_data: &'static [u8],
    label: &'static str,
    tab: Tab,
    active_tab: Tab,
) -> Element<'static, Message> {
    let active = tab == active_tab;
    let color = if active {
        theme::ACCENT
    } else {
        theme::TEXT_DIM
    };
    button(
        column![
            icons::icon(icon_data, 18.0, color),
            text(label)
                .size(10)
                .font(if active {
                    theme::FONT_SEMIBOLD
                } else {
                    theme::FONT_MEDIUM
                })
                .color(if active {
                    theme::TEXT_PRIMARY
                } else {
                    theme::TEXT_DIM
                }),
        ]
        .spacing(4)
        .align_x(Alignment::Center),
    )
    .width(56)
    .padding([9, 4])
    .style(theme::rail_btn(active))
    .on_press(Message::SwitchTab(tab))
    .into()
}

fn main() -> iced::Result {
    iced::application("ckb-rust", App::update, App::view)
        .subscription(App::subscription)
        .theme(App::theme)
        .default_font(theme::FONT_REGULAR)
        .window_size(Size::new(1240.0, 760.0))
        .run_with(App::new)
}
