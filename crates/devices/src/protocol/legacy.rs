//! Legacy protocol - old hardware-controlled keyboards (Vengeance K95 era).
//!
//! Ported from ckb-next `src/daemon/legacykb_proto.h` (GPL-2.0). These devices
//! are mostly controlled in hardware; software sends USB control transfers
//! (request type 0x40), where the command word packs:
//!
//!   bits 23..16 -> bRequest
//!   bits 15..0  -> wValue
//!
//! Example: `NK95_HWON` (0x020001) sends bRequest 0x02, wValue 0x0001.

/// A USB control transfer, as used by the legacy backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlTransfer {
    pub request_type: u8,
    pub request: u8,
    pub value: u16,
    pub index: u16,
    pub length: u16,
}

/// Host-to-device vendor request, as used by `nk95cmd()`.
pub const REQUEST_TYPE_OUT: u8 = 0x40;

/// Turn hardware playback off.
pub const NK95_HWOFF: u32 = 0x020030;
/// Turn hardware playback on.
pub const NK95_HWON: u32 = 0x020001;
/// Switch to hardware mode 1/2/3.
pub const NK95_M1: u32 = 0x140001;
pub const NK95_M2: u32 = 0x140002;
pub const NK95_M3: u32 = 0x140003;
/// Software brightness levels.
pub const NK95_BRIGHTNESS_0: u32 = 0x310000;
pub const NK95_BRIGHTNESS_33: u32 = 0x310001;
pub const NK95_BRIGHTNESS_66: u32 = 0x310002;
pub const NK95_BRIGHTNESS_100: u32 = 0x310003;

/// Decode a packed legacy command word into a control transfer.
pub fn command(word: u32) -> ControlTransfer {
    ControlTransfer {
        request_type: REQUEST_TYPE_OUT,
        request: ((word >> 16) & 0xff) as u8,
        value: (word & 0xffff) as u16,
        index: 0,
        length: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_on() {
        let t = command(NK95_HWON);
        assert_eq!(t.request_type, 0x40);
        assert_eq!(t.request, 0x02);
        assert_eq!(t.value, 0x0001);
        assert_eq!((t.index, t.length), (0, 0));
    }

    #[test]
    fn hardware_off() {
        let t = command(NK95_HWOFF);
        assert_eq!((t.request, t.value), (0x02, 0x0030));
    }

    #[test]
    fn brightness_100() {
        let t = command(NK95_BRIGHTNESS_100);
        assert_eq!((t.request, t.value), (0x31, 0x0003));
    }

    #[test]
    fn mode_3() {
        let t = command(NK95_M3);
        assert_eq!((t.request, t.value), (0x14, 0x0003));
    }
}
