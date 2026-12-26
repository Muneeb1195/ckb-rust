//! Bragi - the handle-based protocol used by the K100 family and many newer
//! Corsair wired/wireless devices and Slipstream receivers.
//!
//! Ported from ckb-next `src/daemon/bragi_proto.h` and `bragi_common.c`
//! (GPL-2.0). Every packet is `packet_size` bytes (1024 for jumbo devices):
//!
//! Request:
//!   [0] magic 0x08
//!   [1] command
//!   [2] property or handle
//!   [3..] arguments
//!
//! `WRITE_DATA` carries a little-endian u32 length at [3..7] and the payload
//! from [7]; continuation packets repeat a 3-byte header before each chunk.
//!
//! Response:
//!   [0] unused
//!   [1] echoed command
//!   [2] error code (0 = success)
//!   [3..] payload

pub const MAGIC: u8 = 0x08;

/// Largest Bragi packet (jumbo devices).
pub const JUMBO_PACKET_SIZE: usize = 1024;

/// Commands, from `bragi_proto.h`.
pub mod command {
    pub const SET: u8 = 0x01;
    pub const GET: u8 = 0x02;
    pub const CLOSE_HANDLE: u8 = 0x05;
    pub const WRITE_DATA: u8 = 0x06;
    pub const CONTINUE_WRITE: u8 = 0x07;
    pub const READ_DATA: u8 = 0x08;
    pub const PROBE_HANDLE: u8 = 0x09;
    pub const OPEN_HANDLE: u8 = 0x0d;
}

/// Properties, from `bragi_proto.h`.
pub mod property {
    pub const POLLRATE: u8 = 0x01;
    pub const BRIGHTNESS: u8 = 0x02;
    pub const MODE: u8 = 0x03;
    pub const ANGLE_SNAP: u8 = 0x07;
    pub const BATTERY_LEVEL: u8 = 0x0f;
    pub const BATTERY_STATUS: u8 = 0x10;
    pub const VID: u8 = 0x11;
    pub const PID: u8 = 0x12;
    pub const APP_VER: u8 = 0x13;
    pub const BLD_VER: u8 = 0x14;
    pub const DPI_INDEX: u8 = 0x1e;
    pub const DPI_MASK: u8 = 0x1f;
    pub const DPI_X: u8 = 0x20;
    pub const DPI_Y: u8 = 0x21;
    pub const LIFT_HEIGHT: u8 = 0x2c;
    pub const HARDWARE_LAYOUT: u8 = 0x41;
    pub const BRIGHTNESS_COARSE: u8 = 0x44;
}

/// Property IDs `(x_prop, y_prop)` for Bragi mouse DPI stage `0..=4`.
pub fn dpi_stage_props(stage: u8) -> Option<(u8, u8)> {
    if stage <= 4 {
        Some((0x2f + stage * 2, 0x30 + stage * 2))
    } else {
        None
    }
}

/// Resources used to open handles.
pub mod resource {
    pub const LIGHTING: u16 = 0x01;
    pub const PAIRING_ID: u16 = 0x05;
    pub const ENCRYPTION_KEY: u16 = 0x06;
    pub const LIGHTING_MONOCHROME: u16 = 0x10;
    pub const ALT_LIGHTING: u16 = 0x22;
    pub const LIGHTING_EXTRA: u16 = 0x2e;
}

/// Well-known handle numbers used by ckb-next.
pub mod handle {
    pub const LIGHTING: u8 = 0x00;
    /// Used for quick read/writes; never leave it open.
    pub const GENERIC: u8 = 0x01;
    pub const SECOND_LIGHTING: u8 = 0x02;
}

/// Device mode values for [`property::MODE`].
pub mod mode {
    pub const HARDWARE: u16 = 0x01;
    pub const SOFTWARE: u16 = 0x02;
}

/// Auxiliary HID input packet types, from `bragi_proto.h`.
pub mod input {
    pub const NOTIFY: u8 = 0x01;
    pub const HID: u8 = 0x02;
    pub const DIAL: u8 = 0x05;
    pub const MEDIA_MASK: u8 = 0x60;
}

/// Decoded unsolicited report from the auxiliary Bragi HID endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputReport {
    /// Raw Corsair key-state bitfield (bytes `[2..]` of a `BRAGI_INPUT_HID` packet).
    KeyBits(Vec<u8>),
    /// Control dial rotation delta (`> 0` clockwise, `< 0` counter-clockwise).
    Dial(i32),
}

/// Parse an auxiliary Bragi HID input packet into a key bitfield or dial event.
pub fn parse_input_report(buf: &[u8]) -> Option<InputReport> {
    if buf.len() >= 26 && buf[1] == input::HID {
        return Some(InputReport::KeyBits(buf[2..].to_vec()));
    }
    if buf.len() >= 8 && buf[1] == input::DIAL && buf[2] == input::MEDIA_MASK {
        let delta = i32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
        if delta != 0 {
            return Some(InputReport::Dial(delta));
        }
    }
    None
}

/// Error returned by the device in a response packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceError(pub u8);

impl std::fmt::Display for DeviceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "device error 0x{:02x}", self.0)
    }
}

impl std::error::Error for DeviceError {}

/// A parsed response packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Response<'a> {
    pub command: u8,
    pub payload: &'a [u8],
}

impl<'a> Response<'a> {
    /// Parse a device response, checking the echoed command and error code.
    pub fn parse(packet: &'a [u8], expected_command: u8) -> Result<Self, DeviceError> {
        let command = packet[1];
        let error = packet[2];
        if error != 0 {
            return Err(DeviceError(error));
        }
        if command != expected_command {
            // Not a protocol-level device error, but the only failure mode we
            // have here; callers can distinguish by the code.
            return Err(DeviceError(0xff));
        }
        Ok(Self {
            command,
            payload: &packet[3..],
        })
    }
}

/// Value returned by a `GET` request (24-bit little-endian at bytes 3-5).
pub fn get_value(packet: &[u8]) -> Result<u32, DeviceError> {
    Response::parse(packet, command::GET)?;
    Ok(u32::from(packet[3]) | (u32::from(packet[4]) << 8) | (u32::from(packet[5]) << 16))
}

/// Payload length returned by a `PROBE_HANDLE` request (u32 LE at 5..9).
pub fn probe_len(packet: &[u8]) -> Result<u32, DeviceError> {
    Response::parse(packet, command::PROBE_HANDLE)?;
    Ok(u32::from_le_bytes([
        packet[5], packet[6], packet[7], packet[8],
    ]))
}

/// Packet builder for one device endpoint size.
#[derive(Debug, Clone, Copy)]
pub struct Codec {
    packet_size: usize,
}

impl Codec {
    pub fn new(packet_size: usize) -> Self {
        assert!(packet_size > 7, "packet size must fit the largest header");
        Self { packet_size }
    }

    pub fn jumbo() -> Self {
        Self::new(JUMBO_PACKET_SIZE)
    }

    pub fn packet_size(&self) -> usize {
        self.packet_size
    }

    fn packet(&self) -> Vec<u8> {
        vec![0u8; self.packet_size]
    }

    /// `GET` a property.
    pub fn get(&self, prop: u8) -> Vec<u8> {
        let mut p = self.packet();
        p[0] = MAGIC;
        p[1] = command::GET;
        p[2] = prop;
        p
    }

    /// `SET` a property to a 16-bit value.
    pub fn set(&self, prop: u8, value: u16) -> Vec<u8> {
        let mut p = self.packet();
        p[0] = MAGIC;
        p[1] = command::SET;
        p[2] = prop;
        p[4] = (value & 0xff) as u8;
        p[5] = (value >> 8) as u8;
        p
    }

    /// Open a handle on a resource.
    pub fn open_handle(&self, handle: u8, res: u16) -> Vec<u8> {
        let mut p = self.packet();
        p[0] = MAGIC;
        p[1] = command::OPEN_HANDLE;
        p[2] = handle;
        p[3] = (res & 0xff) as u8;
        p[4] = (res >> 8) as u8;
        p
    }

    /// Close an open handle.
    pub fn close_handle(&self, handle: u8) -> Vec<u8> {
        let mut p = self.packet();
        p[0] = MAGIC;
        p[1] = command::CLOSE_HANDLE;
        p[2] = 1;
        p[3] = handle;
        p
    }

    /// Ask how much data is available on a handle.
    pub fn probe_handle(&self, handle: u8) -> Vec<u8> {
        let mut p = self.packet();
        p[0] = MAGIC;
        p[1] = command::PROBE_HANDLE;
        p[2] = handle;
        p
    }

    /// Read the next chunk from a handle.
    pub fn read_data(&self, handle: u8) -> Vec<u8> {
        let mut p = self.packet();
        p[0] = MAGIC;
        p[1] = command::READ_DATA;
        p[2] = handle;
        p
    }

    /// Split `data` into `WRITE_DATA` + `CONTINUE_WRITE` packets.
    ///
    /// The first packet has a 7-byte header (magic, command, handle, u32
    /// length); continuations repeat a 3-byte header per packet.
    pub fn write_data(&self, handle: u8, data: &[u8]) -> Vec<Vec<u8>> {
        let first_capacity = self.packet_size - 7;
        let cont_capacity = self.packet_size - 3;
        let mut packets = Vec::new();
        let mut offset = 0;

        let mut first = self.packet();
        first[0] = MAGIC;
        first[1] = command::WRITE_DATA;
        first[2] = handle;
        first[3..7].copy_from_slice(&(data.len() as u32).to_le_bytes());
        let n = first_capacity.min(data.len());
        first[7..7 + n].copy_from_slice(&data[..n]);
        packets.push(first);
        offset += n;

        while offset < data.len() {
            let mut p = self.packet();
            p[0] = MAGIC;
            p[1] = command::CONTINUE_WRITE;
            p[2] = handle;
            let n = cont_capacity.min(data.len() - offset);
            p[3..3 + n].copy_from_slice(&data[offset..offset + n]);
            packets.push(p);
            offset += n;
        }
        packets
    }
}

/// Convert a Bragi `POLLRATE` register index into Hz.
pub fn poll_hz(index: u8) -> Option<u16> {
    match index {
        1 => Some(125),
        2 => Some(250),
        3 => Some(500),
        4 => Some(1000),
        5 => Some(2000),
        6 => Some(4000),
        7 => Some(8000),
        _ => None,
    }
}

/// Convert a polling rate in Hz into a Bragi `POLLRATE` register index.
pub fn poll_index(hz: u16) -> Option<u8> {
    match hz {
        125 => Some(1),
        250 => Some(2),
        500 => Some(3),
        1000 => Some(4),
        2000 => Some(5),
        4000 => Some(6),
        8000 => Some(7),
        _ => None,
    }
}

/// Encode a per-LED color frame into a caller-owned buffer (`out`) using the
/// standard lighting handle layout (`BRAGI_RES_LIGHTING`): all red bytes, then
/// all green, then all blue. Reuses `out`'s existing allocation.
pub fn lighting_payload_into(colors: &[[u8; 3]], out: &mut Vec<u8>) {
    let total = colors.len() * 3;
    out.clear();
    out.reserve(total.saturating_sub(out.capacity()));
    for channel in 0..3 {
        out.extend(colors.iter().map(|c| c[channel]));
    }
}

/// Encode a per-LED color frame for the standard lighting handle
/// (`BRAGI_RES_LIGHTING`): all red bytes, then all green, then all blue.
pub fn lighting_payload(colors: &[[u8; 3]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(colors.len() * 3);
    lighting_payload_into(colors, &mut out);
    out
}

/// Encode a frame for devices using `BRAGI_RES_ALT_LIGHTING`:
/// interleaved RGBRGBRGB.
pub fn lighting_payload_alt(colors: &[[u8; 3]]) -> Vec<u8> {
    colors.iter().flatten().copied().collect()
}

/// Alt-lighting payload as ckb-next sends it: a 2-byte header (0x12, 0x00)
/// followed by interleaved RGB. See `updatergb_alt_bragi` in `led_bragi.c`.
pub fn lighting_payload_alt_headed(colors: &[[u8; 3]]) -> Vec<u8> {
    let mut out = vec![0x12, 0x00];
    out.extend(lighting_payload_alt(colors));
    out
}

#[cfg(test)]
mod lighting_tests {
    use super::*;

    #[test]
    fn standard_layout_is_rrrgggbbb() {
        let colors = [[1, 2, 3], [4, 5, 6]];
        assert_eq!(lighting_payload(&colors), vec![1, 4, 2, 5, 3, 6]);
    }

    #[test]
    fn alt_layout_is_interleaved() {
        let colors = [[1, 2, 3], [4, 5, 6]];
        assert_eq!(lighting_payload_alt(&colors), vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(
            lighting_payload_alt_headed(&colors),
            vec![0x12, 0x00, 1, 2, 3, 4, 5, 6]
        );
    }

    #[test]
    fn k100_frame_size() {
        let colors = vec![[0u8; 3]; 193];
        assert_eq!(lighting_payload(&colors).len(), 193 * 3);
    }

    #[test]
    fn lighting_payload_into_reuses_buffer() {
        let colors = [[10, 20, 30], [40, 50, 60]];
        let mut buf = Vec::with_capacity(64);
        let ptr = buf.as_ptr();
        lighting_payload_into(&colors, &mut buf);
        assert_eq!(buf, vec![10, 40, 20, 50, 30, 60]);
        assert_eq!(buf.as_ptr(), ptr);
    }

    #[test]
    fn poll_rate_round_trip() {
        for (idx, hz) in [
            (1, 125),
            (2, 250),
            (3, 500),
            (4, 1000),
            (5, 2000),
            (6, 4000),
            (7, 8000),
        ] {
            assert_eq!(poll_hz(idx), Some(hz));
            assert_eq!(poll_index(hz), Some(idx));
        }
        assert_eq!(poll_hz(0), None);
        assert_eq!(poll_index(750), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_packet_layout() {
        let p = Codec::jumbo().get(property::POLLRATE);
        assert_eq!(p.len(), JUMBO_PACKET_SIZE);
        assert_eq!(&p[..4], &[MAGIC, command::GET, property::POLLRATE, 0]);
        assert!(p[4..].iter().all(|&b| b == 0));
    }

    #[test]
    fn set_packet_layout() {
        let p = Codec::jumbo().set(property::BRIGHTNESS, 0x1234);
        assert_eq!(
            &p[..6],
            &[MAGIC, command::SET, property::BRIGHTNESS, 0, 0x34, 0x12]
        );
    }

    #[test]
    fn open_close_handle_layout() {
        let c = Codec::jumbo();
        let open = c.open_handle(handle::LIGHTING, resource::LIGHTING);
        assert_eq!(
            &open[..5],
            &[MAGIC, command::OPEN_HANDLE, handle::LIGHTING, 0x01, 0x00]
        );
        let close = c.close_handle(handle::LIGHTING);
        assert_eq!(
            &close[..4],
            &[MAGIC, command::CLOSE_HANDLE, 1, handle::LIGHTING]
        );
        let probe = c.probe_handle(handle::LIGHTING);
        assert_eq!(
            &probe[..3],
            &[MAGIC, command::PROBE_HANDLE, handle::LIGHTING]
        );
    }

    #[test]
    fn write_data_chunking() {
        let c = Codec::jumbo();
        let data = vec![0xabu8; 2000];
        let packets = c.write_data(handle::LIGHTING, &data);
        // first: 1017 bytes, second: the remaining 983
        assert_eq!(packets.len(), 2);
        assert_eq!(
            &packets[0][..3],
            &[MAGIC, command::WRITE_DATA, handle::LIGHTING]
        );
        assert_eq!(&packets[0][3..7], &2000u32.to_le_bytes());
        assert!(packets[0][7..1017].iter().all(|&b| b == 0xab));
        assert_eq!(
            &packets[1][..3],
            &[MAGIC, command::CONTINUE_WRITE, handle::LIGHTING]
        );
        assert!(packets[1][3..3 + 983].iter().all(|&b| b == 0xab));
    }

    #[test]
    fn write_data_exact_first_packet() {
        let c = Codec::jumbo();
        let packets = c.write_data(handle::LIGHTING, &vec![1u8; 1017]);
        assert_eq!(packets.len(), 1);
    }

    #[test]
    fn parse_successful_get() {
        let mut p = vec![0u8; JUMBO_PACKET_SIZE];
        p[1] = command::GET;
        p[3] = 0x34;
        p[4] = 0x12;
        assert_eq!(get_value(&p), Ok(0x1234));
    }

    #[test]
    fn parse_error() {
        let mut p = vec![0u8; JUMBO_PACKET_SIZE];
        p[1] = command::GET;
        p[2] = 0x05; // BRAGI_ERROR_NOTSUPPORTED
        assert_eq!(get_value(&p), Err(DeviceError(0x05)));
    }

    #[test]
    fn parse_probe_len() {
        let mut p = vec![0u8; JUMBO_PACKET_SIZE];
        p[1] = command::PROBE_HANDLE;
        p[5..9].copy_from_slice(&193u32.to_le_bytes());
        assert_eq!(probe_len(&p), Ok(193));
    }

    #[test]
    fn parse_aux_key_and_dial_reports() {
        let mut key_pkt = vec![0u8; 64];
        key_pkt[1] = input::HID;
        key_pkt[2 + 16] = 0b0000_1000; // bit 131 (g1)
        match parse_input_report(&key_pkt) {
            Some(InputReport::KeyBits(bits)) => {
                assert_eq!(bits.len(), 62);
                assert_eq!(bits[16], 0b0000_1000);
            }
            other => panic!("expected KeyBits, got {other:?}"),
        }

        let mut cw = vec![0u8; 64];
        cw[1] = input::DIAL;
        cw[2] = input::MEDIA_MASK;
        cw[4..8].copy_from_slice(&1i32.to_le_bytes());
        assert_eq!(parse_input_report(&cw), Some(InputReport::Dial(1)));

        let mut ccw = cw.clone();
        ccw[4..8].copy_from_slice(&(-1i32).to_le_bytes());
        assert_eq!(parse_input_report(&ccw), Some(InputReport::Dial(-1)));

        let mut zero = cw;
        zero[4..8].copy_from_slice(&0i32.to_le_bytes());
        assert_eq!(parse_input_report(&zero), None);
    }

    #[test]
    fn dpi_stage_property_ids() {
        assert_eq!(dpi_stage_props(0), Some((0x2f, 0x30)));
        assert_eq!(dpi_stage_props(4), Some((0x37, 0x38)));
        assert_eq!(dpi_stage_props(5), None);
    }
}
