//! Linux `/dev/uinput` virtual keyboard/wheel emitter and ASCII key mapping.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;

use crate::input::SystemAction;

// Linux uinput / evdev ioctl numbers (64-bit / standard asm/uinput.h).
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_SET_RELBIT: libc::c_ulong = 0x4004_5566;
pub const EVIOCGRAB: libc::c_ulong = 0x4004_4590;

pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_REL: u16 = 0x02;
const SYN_REPORT: u16 = 0x00;
const REL_WHEEL: u16 = 0x08;
const BUS_USB: u16 = 0x03;

pub const KEY_TAB: u16 = 15;
pub const KEY_MINUS: u16 = 12;
pub const KEY_EQUAL: u16 = 13;
pub const KEY_LEFTCTRL: u16 = 29;
pub const KEY_LEFTSHIFT: u16 = 42;
pub const KEY_LEFTALT: u16 = 56;
pub const KEY_LEFTMETA: u16 = 125;
pub const KEY_RIGHTMETA: u16 = 126;

const KEY_MUTE: u16 = 113;
const KEY_VOLUMEDOWN: u16 = 114;
const KEY_VOLUMEUP: u16 = 115;
const KEY_SLEEP: u16 = 142;
const KEY_CALC: u16 = 140;
const KEY_FILE: u16 = 144;
const KEY_MAIL: u16 = 155;
const KEY_BACK: u16 = 158;
const KEY_FORWARD: u16 = 159;
const KEY_NEXTSONG: u16 = 163;
const KEY_PLAYPAUSE: u16 = 164;
const KEY_PREVIOUSSONG: u16 = 165;
const KEY_STOPCD: u16 = 166;
const KEY_HOMEPAGE: u16 = 172;
const KEY_REFRESH: u16 = 173;
const KEY_SEARCH: u16 = 217;
const KEY_BRIGHTNESSDOWN: u16 = 224;
const KEY_BRIGHTNESSUP: u16 = 225;
const KEY_MICMUTE: u16 = 248;
const KEY_SYSRQ: u16 = 99;

#[repr(C)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [u8; 80],
    ff_effects_max: u32,
}

#[repr(C)]
struct InputEvent {
    tv_sec: libc::time_t,
    tv_usec: libc::suseconds_t,
    type_: u16,
    code: u16,
    value: i32,
}

/// Map a [`SystemAction`] to its corresponding Linux evdev key code, if any.
pub fn system_action_key_code(action: SystemAction) -> Option<u16> {
    match action {
        SystemAction::VolumeUp => Some(KEY_VOLUMEUP),
        SystemAction::VolumeDown => Some(KEY_VOLUMEDOWN),
        SystemAction::Mute => Some(KEY_MUTE),
        SystemAction::MicMute => Some(KEY_MICMUTE),
        SystemAction::PlayPause => Some(KEY_PLAYPAUSE),
        SystemAction::Stop => Some(KEY_STOPCD),
        SystemAction::NextTrack => Some(KEY_NEXTSONG),
        SystemAction::PrevTrack => Some(KEY_PREVIOUSSONG),
        SystemAction::ScreenBrightnessUp => Some(KEY_BRIGHTNESSUP),
        SystemAction::ScreenBrightnessDown => Some(KEY_BRIGHTNESSDOWN),
        SystemAction::Sleep => Some(KEY_SLEEP),
        SystemAction::Screenshot => Some(KEY_SYSRQ),
        SystemAction::Calculator => Some(KEY_CALC),
        SystemAction::BrowserHome => Some(KEY_HOMEPAGE),
        SystemAction::BrowserBack => Some(KEY_BACK),
        SystemAction::BrowserForward => Some(KEY_FORWARD),
        SystemAction::BrowserRefresh => Some(KEY_REFRESH),
        SystemAction::FileManager => Some(KEY_FILE),
        SystemAction::Mail => Some(KEY_MAIL),
        SystemAction::Search => Some(KEY_SEARCH),
        SystemAction::LockScreen
        | SystemAction::ToggleWinLock
        | SystemAction::CycleWheelMode
        | SystemAction::ToggleLighting => None,
    }
}

/// Virtual keyboard/wheel emitter backed by `/dev/uinput`.
pub struct UinputEmitter {
    file: File,
}

impl UinputEmitter {
    pub fn open() -> Result<Self, String> {
        let file = OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open("/dev/uinput")
            .map_err(|e| format!("open /dev/uinput: {e}"))?;
        let fd = file.as_raw_fd();

        unsafe {
            if libc::ioctl(fd, UI_SET_EVBIT, libc::c_int::from(EV_SYN)) < 0
                || libc::ioctl(fd, UI_SET_EVBIT, libc::c_int::from(EV_KEY)) < 0
                || libc::ioctl(fd, UI_SET_EVBIT, libc::c_int::from(EV_REL)) < 0
                || libc::ioctl(fd, UI_SET_RELBIT, libc::c_int::from(REL_WHEEL)) < 0
            {
                return Err("uinput: failed to configure event bits".into());
            }
            for code in 1..=248 {
                if libc::ioctl(fd, UI_SET_KEYBIT, code) < 0 {
                    return Err(format!("uinput: failed to enable key {code}"));
                }
            }
            for btn in 272..=276 {
                let _ = libc::ioctl(fd, UI_SET_KEYBIT, btn);
            }
            let mut setup = UinputSetup {
                id: InputId {
                    bustype: BUS_USB,
                    vendor: 0x1b1c,
                    product: 0x0001,
                    version: 1,
                },
                name: [0u8; 80],
                ff_effects_max: 0,
            };
            let label = b"ckb-rust virtual input";
            setup.name[..label.len()].copy_from_slice(label);
            if libc::ioctl(fd, UI_DEV_SETUP, &setup) < 0 {
                return Err("uinput: UI_DEV_SETUP failed".into());
            }
            if libc::ioctl(fd, UI_DEV_CREATE) < 0 {
                return Err("uinput: UI_DEV_CREATE failed".into());
            }
        }
        Ok(Self { file })
    }

    fn emit_raw(&mut self, type_: u16, code: u16, value: i32) {
        let ev = InputEvent {
            tv_sec: 0,
            tv_usec: 0,
            type_,
            code,
            value,
        };
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&ev as *const InputEvent).cast::<u8>(),
                std::mem::size_of::<InputEvent>(),
            )
        };
        let _ = self.file.write_all(bytes);
    }

    fn syn(&mut self) {
        self.emit_raw(EV_SYN, SYN_REPORT, 0);
    }

    pub fn emit_key_raw(&mut self, code: u16, value: i32) {
        self.emit_raw(EV_KEY, code, value);
        self.syn();
    }

    pub fn send_key(&mut self, code: u16, down: bool) {
        self.emit_key_raw(code, if down { 1 } else { 0 });
    }

    pub fn tap_key(&mut self, code: u16) {
        self.send_key(code, true);
        self.send_key(code, false);
    }

    pub fn tap_mouse(&mut self, button: u16) {
        self.tap_key(button);
    }

    pub fn type_text(&mut self, text: &str) {
        for ch in text.chars().take(512) {
            if let Some((code, shift)) = ascii_to_evdev(ch) {
                if shift {
                    self.send_combo(&[KEY_LEFTSHIFT, code]);
                } else {
                    self.tap_key(code);
                }
            }
        }
    }

    pub fn send_combo(&mut self, codes: &[u16]) {
        for &c in codes {
            self.emit_raw(EV_KEY, c, 1);
        }
        self.syn();
        for &c in codes.iter().rev() {
            self.emit_raw(EV_KEY, c, 0);
        }
        self.syn();
    }

    pub fn scroll(&mut self, delta: i32) {
        self.emit_raw(EV_REL, REL_WHEEL, delta);
        self.syn();
    }
}

impl Drop for UinputEmitter {
    fn drop(&mut self) {
        unsafe {
            let _ = libc::ioctl(self.file.as_raw_fd(), UI_DEV_DESTROY);
        }
    }
}

/// Convert a printable ASCII character to `(evdev_key_code, needs_shift)`.
pub fn ascii_to_evdev(ch: char) -> Option<(u16, bool)> {
    let pair = match ch {
        'a' => (30, false), 'b' => (48, false), 'c' => (46, false), 'd' => (32, false),
        'e' => (18, false), 'f' => (33, false), 'g' => (34, false), 'h' => (35, false),
        'i' => (23, false), 'j' => (36, false), 'k' => (37, false), 'l' => (38, false),
        'm' => (50, false), 'n' => (49, false), 'o' => (24, false), 'p' => (25, false),
        'q' => (16, false), 'r' => (19, false), 's' => (31, false), 't' => (20, false),
        'u' => (22, false), 'v' => (47, false), 'w' => (17, false), 'x' => (45, false),
        'y' => (21, false), 'z' => (44, false),
        'A'..='Z' => {
            let (c, _) = ascii_to_evdev(ch.to_ascii_lowercase())?;
            (c, true)
        }
        '1' => (2, false), '2' => (3, false), '3' => (4, false), '4' => (5, false),
        '5' => (6, false), '6' => (7, false), '7' => (8, false), '8' => (9, false),
        '9' => (10, false), '0' => (11, false),
        '!' => (2, true), '@' => (3, true), '#' => (4, true), '$' => (5, true),
        '%' => (6, true), '^' => (7, true), '&' => (8, true), '*' => (9, true),
        '(' => (10, true), ')' => (11, true),
        ' ' => (57, false), '\n' => (28, false), '\t' => (15, false),
        '-' => (12, false), '_' => (12, true), '=' => (13, false), '+' => (13, true),
        '[' => (26, false), '{' => (26, true), ']' => (27, false), '}' => (27, true),
        '\\' => (43, false), '|' => (43, true), ';' => (39, false), ':' => (39, true),
        '\'' => (40, false), '"' => (40, true), '`' => (41, false), '~' => (41, true),
        ',' => (51, false), '<' => (51, true), '.' => (52, false), '>' => (52, true),
        '/' => (53, false), '?' => (53, true),
        _ => return None,
    };
    Some(pair)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_mapping_covers_case_and_symbols() {
        assert_eq!(ascii_to_evdev('A'), Some((30, true)));
        assert_eq!(ascii_to_evdev('a'), Some((30, false)));
        assert_eq!(ascii_to_evdev('!'), Some((2, true)));
        assert_eq!(ascii_to_evdev(' '), Some((57, false)));
        assert_eq!(system_action_key_code(SystemAction::VolumeUp), Some(KEY_VOLUMEUP));
        assert_eq!(system_action_key_code(SystemAction::LockScreen), None);
    }
}
