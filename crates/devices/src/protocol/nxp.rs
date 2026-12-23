//! NXP protocol v2 - the classic Corsair wired protocol.
//!
//! Ported from ckb-next `src/daemon/nxp_proto.h` and the packet builders in
//! `led_keyboard.c` / `led_mouse.c` (GPL-2.0). Protocol reference:
//! <https://github.com/ckb-next/corsair-protocol>.
//!
//! Packets are fixed 64 bytes:
//!
//!   SET/GET:  [command, field, 0, args...]
//!   BULK:     [0x7f, channel, length, 0, payload...]
//!
//! Color updates stream channel data in bulk packets, then commit with
//! `SET FIELD_KB_COLOR [channel, packet_count, finish_marker]`.

/// Fixed packet size (`MSG_SIZE` upstream).
pub const PACKET_SIZE: usize = 64;

/// Commands.
pub mod command {
    pub const SET: u8 = 0x07;
    pub const GET: u8 = 0x0e;
    pub const WRITE_BULK: u8 = 0x7f;
    pub const READ_BULK: u8 = 0xff;
}

/// Fields.
pub mod field {
    pub const IDENT: u8 = 0x01;
    pub const RESET: u8 = 0x02;
    pub const SPECIAL: u8 = 0x04;
    pub const LIGHTING: u8 = 0x05;
    pub const POLLRATE: u8 = 0x0a;
    pub const MOUSE: u8 = 0x13;
    pub const KB_HWCLR: u8 = 0x14;
    pub const M_PROFID: u8 = 0x15;
    pub const M_PROFNM: u8 = 0x16;
    pub const KB_HWANM: u8 = 0x17;
    pub const M_COLOR: u8 = 0x22;
    pub const MP_COLOR: u8 = 0x22;
    pub const KB_ZNCLR: u8 = 0x25;
    pub const KB_9BCLR: u8 = 0x27;
    pub const KB_COLOR: u8 = 0x28;
    pub const KEYINPUT: u8 = 0x40;
    pub const BATTERY: u8 = 0x50;
}

/// Color channels used by [`kb_color_commit`].
pub mod color {
    pub const RED: u8 = 0x01;
    pub const GREEN: u8 = 0x02;
    pub const BLUE: u8 = 0x03;
}

fn packet() -> Vec<u8> {
    vec![0u8; PACKET_SIZE]
}

/// `SET <field>` with trailing argument bytes.
pub fn set(field: u8, args: &[u8]) -> Vec<u8> {
    let mut p = packet();
    p[0] = command::SET;
    p[1] = field;
    p[2..2 + args.len()].copy_from_slice(args);
    p
}

/// `GET <field>` with trailing argument bytes.
pub fn get(field: u8, args: &[u8]) -> Vec<u8> {
    let mut p = packet();
    p[0] = command::GET;
    p[1] = field;
    p[2..2 + args.len()].copy_from_slice(args);
    p
}

/// A bulk data packet for one color channel.
///
/// `len` is the meaningful payload length as declared by the caller; the
/// payload is copied after the 4-byte header.
pub fn bulk(channel: u8, len: u8, payload: &[u8]) -> Vec<u8> {
    assert!(payload.len() <= PACKET_SIZE - 4, "bulk payload too large");
    let mut p = packet();
    p[0] = command::WRITE_BULK;
    p[1] = channel;
    p[2] = len;
    p[4..4 + payload.len()].copy_from_slice(payload);
    p
}

/// Commit a keyboard color update.
///
/// Mirrors `{ CMD_SET, FIELD_KB_COLOR, channel, packet_count, finish }`
/// where `finish` is 0x01 while more channels follow and 0x02 on the last one.
pub fn kb_color_commit(channel: u8, packet_count: u8, finished: bool) -> Vec<u8> {
    set(
        field::KB_COLOR,
        &[channel, packet_count, if finished { 0x02 } else { 0x01 }],
    )
}

/// Response error byte for NXP replies is at index 3 (after command/field/0).
pub fn response_error(packet: &[u8]) -> u8 {
    packet[3]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_layout_matches_upstream() {
        // { CMD_SET, FIELD_KB_COLOR, COLOR_RED, 0x03, 0x01, 0 }
        let p = kb_color_commit(color::RED, 3, false);
        assert_eq!(p.len(), PACKET_SIZE);
        assert_eq!(&p[..5], &[0x07, 0x28, 0x01, 0x03, 0x01]);
        assert_eq!(p[5], 0);
    }

    #[test]
    fn final_color_commit_sets_finish_marker() {
        let p = kb_color_commit(color::BLUE, 3, true);
        assert_eq!(&p[..5], &[0x07, 0x28, 0x03, 0x03, 0x02]);
    }

    #[test]
    fn bulk_layout_matches_upstream() {
        // { CMD_WRITE_BULK, 0x01, 0x3c, 0 }
        let payload = [0xaau8; 60];
        let p = bulk(0x01, 0x3c, &payload);
        assert_eq!(&p[..4], &[0x7f, 0x01, 0x3c, 0]);
        assert_eq!(&p[4..64], &payload);
    }

    #[test]
    fn get_mouse_layout() {
        // 0e 13 02 00 - mouse DPI indicator mode
        let p = get(field::MOUSE, &[0x02, 0x00]);
        assert_eq!(&p[..4], &[0x0e, 0x13, 0x02, 0x00]);
        assert!(p[4..].iter().all(|&b| b == 0));
    }
}
