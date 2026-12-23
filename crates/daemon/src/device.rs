//! High-level device operations on top of a [`Transport`].
//!
//! Implements the Bragi request/response flow from ckb-next `bragi_common.c`:
//! properties are read/written with GET/SET, and bulk data moves through
//! handles (open, probe, read, write, close).

use ckb_devices::protocol::bragi::{self, Codec, DeviceError};

use crate::transport::{Transport, TransportError};

/// Anything that can go wrong talking to a device.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Device(DeviceError),
    Transport(TransportError),
}

impl From<DeviceError> for Error {
    fn from(e: DeviceError) -> Self {
        Error::Device(e)
    }
}

impl From<TransportError> for Error {
    fn from(e: TransportError) -> Self {
        Error::Transport(e)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Device(e) => write!(f, "{e}"),
            Error::Transport(e) => write!(f, "transport: {e}"),
        }
    }
}

impl std::error::Error for Error {}

/// A Bragi-protocol device sitting on some transport.
pub struct BragiDevice<T: Transport> {
    transport: T,
    codec: Codec,
}

impl<T: Transport> BragiDevice<T> {
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            codec: Codec::jumbo(),
        }
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    fn exchange(&mut self, request: Vec<u8>) -> Result<Vec<u8>, Error> {
        self.transport.send(&request)?;
        // The IN endpoint interleaves command responses with input events
        // (key presses). Skip anything that doesn't echo our command byte.
        for _ in 0..16 {
            let response = self.transport.recv(request.len())?;
            if response.len() > 2 && response[1] == request[1] {
                return Ok(response);
            }
        }
        Err(Error::Transport(TransportError(
            "no matching response from device".into(),
        )))
    }

    /// Read a property (BRAGI_GET).
    pub fn get(&mut self, prop: u8) -> Result<u32, Error> {
        let resp = self.exchange(self.codec.get(prop))?;
        Ok(bragi::get_value(&resp)?)
    }

    /// Write a property (BRAGI_SET).
    pub fn set(&mut self, prop: u8, value: u16) -> Result<(), Error> {
        let resp = self.exchange(self.codec.set(prop, value))?;
        bragi::Response::parse(&resp, bragi::command::SET)?;
        Ok(())
    }

    /// Open a handle on a resource.
    pub fn open_handle(&mut self, handle: u8, resource: u16) -> Result<(), Error> {
        let resp = self.exchange(self.codec.open_handle(handle, resource))?;
        bragi::Response::parse(&resp, bragi::command::OPEN_HANDLE)?;
        Ok(())
    }

    /// Close a handle.
    pub fn close_handle(&mut self, handle: u8) -> Result<(), Error> {
        let resp = self.exchange(self.codec.close_handle(handle))?;
        bragi::Response::parse(&resp, bragi::command::CLOSE_HANDLE)?;
        Ok(())
    }

    /// Number of bytes available on a handle.
    pub fn probe_handle(&mut self, handle: u8) -> Result<u32, Error> {
        let resp = self.exchange(self.codec.probe_handle(handle))?;
        Ok(bragi::probe_len(&resp)?)
    }

    /// Read all data available on a handle.
    pub fn read(&mut self, handle: u8) -> Result<Vec<u8>, Error> {
        let len = self.probe_handle(handle)? as usize;
        let mut data = Vec::with_capacity(len);
        while data.len() < len {
            let resp = self.exchange(self.codec.read_data(handle))?;
            bragi::Response::parse(&resp, bragi::command::READ_DATA)?;
            let payload = &resp[3..];
            let take = payload.len().min(len - data.len());
            data.extend_from_slice(&payload[..take]);
        }
        Ok(data)
    }

    /// Write all data to a handle, chunked into Bragi packets.
    pub fn write(&mut self, handle: u8, data: &[u8]) -> Result<(), Error> {
        for packet in self.codec.write_data(handle, data) {
            let expected = packet[1];
            let resp = self.exchange(packet)?;
            bragi::Response::parse(&resp, expected)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::{response, FakeTransport};

    #[test]
    fn get_returns_property_value() {
        let req = Codec::jumbo().get(bragi::property::POLLRATE);
        let mut resp = vec![0u8; req.len()];
        resp[1] = bragi::command::GET;
        resp[3] = 0x04;
        let mut dev = BragiDevice::new(FakeTransport::new(vec![resp]));
        assert_eq!(dev.get(bragi::property::POLLRATE).unwrap(), 4);
    }

    #[test]
    fn get_surfaces_device_error() {
        let req = Codec::jumbo().get(bragi::property::ANGLE_SNAP);
        let fake = FakeTransport::new(vec![response(&req, 0x05, &[])]);
        let mut dev = BragiDevice::new(fake);
        assert_eq!(
            dev.get(bragi::property::ANGLE_SNAP),
            Err(Error::Device(DeviceError(0x05)))
        );
    }

    #[test]
    fn exchange_skips_input_events() {
        let req = Codec::jumbo().get(bragi::property::MODE);
        let mut event = vec![0u8; req.len()];
        event[1] = 0x01; // an input event, not our command
        let mut real = vec![0u8; req.len()];
        real[1] = bragi::command::GET;
        real[3] = 1;
        let fake = FakeTransport::new(vec![event, real]);
        let mut dev = BragiDevice::new(fake);
        assert_eq!(dev.get(bragi::property::MODE).unwrap(), 1);
    }

    #[test]
    fn read_assembles_chunks() {
        let codec = Codec::jumbo();
        let probe = codec.probe_handle(0);
        let read = codec.read_data(0);
        let mut probe_resp = vec![0u8; probe.len()];
        probe_resp[1] = bragi::command::PROBE_HANDLE;
        probe_resp[5..9].copy_from_slice(&1500u32.to_le_bytes());
        let first: Vec<u8> = (0..1021).map(|i| (i % 251) as u8).collect();
        let second: Vec<u8> = (1021..1500).map(|i| (i % 251) as u8).collect();
        let fake = FakeTransport::new(vec![
            probe_resp,
            response(&read, 0, &first),
            response(&read, 0, &second),
        ]);
        let mut dev = BragiDevice::new(fake);
        let data = dev.read(0).unwrap();
        assert_eq!(data.len(), 1500);
        assert_eq!(data[..1021], first[..]);
        assert_eq!(data[1021..], second[..]);
    }

    #[test]
    fn write_splits_into_packets() {
        let fake = FakeTransport::default();
        let mut dev = BragiDevice::new(fake);
        dev.write(0, &vec![7u8; 2000]).unwrap();
        assert_eq!(dev.transport().sent.len(), 2);
        assert_eq!(dev.transport().sent[0][1], bragi::command::WRITE_DATA);
        assert_eq!(dev.transport().sent[1][1], bragi::command::CONTINUE_WRITE);
    }
}
