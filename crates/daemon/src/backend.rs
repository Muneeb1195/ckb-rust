//! Protocol backends for non-Bragi Corsair devices (NXP v2 and Legacy).
//!
//! Built on the pure packet codecs in `ckb_devices::protocol::{nxp, legacy}`
//! and verified over [`FakeTransport`](crate::transport::FakeTransport).

use ckb_devices::protocol::{legacy, nxp};

use crate::transport::{Transport, TransportError};

/// NXP v2 wired keyboard/mouse driver over any [`Transport`].
pub struct NxpDevice<T: Transport> {
    transport: T,
}

impl<T: Transport> NxpDevice<T> {
    pub fn new(transport: T) -> Self {
        Self { transport }
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    /// Switch NXP device between software (`true`) and hardware (`false`) lighting mode.
    pub fn set_lighting_mode(&mut self, software: bool) -> Result<(), TransportError> {
        let pkt = nxp::set(nxp::field::LIGHTING, &[if software { 0x02 } else { 0x01 }]);
        self.transport.send(&pkt)?;
        let _ = self.transport.recv(nxp::PACKET_SIZE)?;
        Ok(())
    }

    /// Read `(app_ver, bld_ver, poll_rate_index)` from an NXP device.
    pub fn read_identity(&mut self) -> Result<(u32, u32, u8), TransportError> {
        let pkt = nxp::get(nxp::field::IDENT, &[]);
        self.transport.send(&pkt)?;
        let resp = self.transport.recv(nxp::PACKET_SIZE)?;
        if resp.len() >= 14 {
            let app = u32::from(u16::from_le_bytes([resp[8], resp[9]]));
            let bld = u32::from(u16::from_le_bytes([resp[10], resp[11]]));
            let poll = resp[13];
            Ok((app, bld, poll))
        } else {
            Ok((0, 0, 0))
        }
    }

    /// Stream an RGB frame across the three NXP color channels and commit each
    /// channel with `FIELD_KB_COLOR`.
    pub fn write_rgb(&mut self, colors: &[[u8; 3]]) -> Result<(), TransportError> {
        let channels = [nxp::color::RED, nxp::color::GREEN, nxp::color::BLUE];
        for (ch_idx, &channel) in channels.iter().enumerate() {
            let values: Vec<u8> = colors.iter().map(|c| c[ch_idx]).collect();
            let mut packet_count = 0u8;
            for chunk in values.chunks(nxp::PACKET_SIZE - 4) {
                packet_count = packet_count.saturating_add(1);
                let pkt = nxp::bulk(channel, chunk.len() as u8, chunk);
                self.transport.send(&pkt)?;
                let _ = self.transport.recv(nxp::PACKET_SIZE)?;
            }
            let finished = ch_idx == 2;
            let commit = nxp::kb_color_commit(channel, packet_count, finished);
            self.transport.send(&commit)?;
            let _ = self.transport.recv(nxp::PACKET_SIZE)?;
        }
        Ok(())
    }

    /// Set NXP polling rate index.
    pub fn set_poll_rate(&mut self, index: u8) -> Result<(), TransportError> {
        let pkt = nxp::set(nxp::field::POLLRATE, &[index]);
        self.transport.send(&pkt)?;
        let _ = self.transport.recv(nxp::PACKET_SIZE)?;
        Ok(())
    }
}

/// Control-transfer helpers for legacy (Vengeance K95 era) keyboards.
pub fn legacy_brightness_transfer(level: u8) -> legacy::ControlTransfer {
    let word = match level {
        0 => legacy::NK95_BRIGHTNESS_0,
        1 => legacy::NK95_BRIGHTNESS_33,
        2 => legacy::NK95_BRIGHTNESS_66,
        _ => legacy::NK95_BRIGHTNESS_100,
    };
    legacy::command(word)
}

pub fn legacy_hardware_mode_transfer(enabled: bool) -> legacy::ControlTransfer {
    legacy::command(if enabled {
        legacy::NK95_HWON
    } else {
        legacy::NK95_HWOFF
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::FakeTransport;

    #[test]
    fn nxp_write_rgb_chunks_and_commits_three_channels() {
        let fake = FakeTransport::default();
        let mut dev = NxpDevice::new(fake);
        // 120 LEDs -> 2 bulk packets per channel + 1 commit per channel = 9 packets.
        let colors = vec![[10u8, 20, 30]; 120];
        dev.write_rgb(&colors).unwrap();
        let sent = &dev.transport().sent;
        assert_eq!(sent.len(), 9);
        assert_eq!(sent[0][0], nxp::command::WRITE_BULK);
        assert_eq!(sent[0][1], nxp::color::RED);
        assert_eq!(sent[2][0], nxp::command::SET);
        assert_eq!(sent[2][1], nxp::field::KB_COLOR);
        assert_eq!(sent[2][4], 0x01); // not finished yet
        assert_eq!(sent[8][1], nxp::field::KB_COLOR);
        assert_eq!(sent[8][4], 0x02); // final blue channel commit
    }

    #[test]
    fn legacy_helpers_encode_expected_transfers() {
        assert_eq!(legacy_brightness_transfer(0).value, 0x0000);
        assert_eq!(legacy_brightness_transfer(3).value, 0x0003);
        assert_eq!(
            legacy_hardware_mode_transfer(true),
            legacy::command(legacy::NK95_HWON)
        );
        assert_eq!(
            legacy_hardware_mode_transfer(false),
            legacy::command(legacy::NK95_HWOFF)
        );
    }
}
