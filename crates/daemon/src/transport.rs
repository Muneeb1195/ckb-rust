//! Transport abstraction for device I/O.
//!
//! The real implementation wraps libusb; tests use [`FakeTransport`] so
//! protocol logic can be verified without hardware.
//!
//! Send and receive are separate because the device's IN endpoint carries
//! both command responses and unsolicited input events (key presses). The
//! device layer waits for the response that matches its request and skips
//! input events in between.

use std::collections::VecDeque;

pub trait Transport {
    fn send(&mut self, packet: &[u8]) -> Result<(), TransportError>;
    fn recv(&mut self, len: usize) -> Result<Vec<u8>, TransportError>;

    /// Reset the underlying USB device. Used to recover a device whose
    /// firmware has wedged and stopped answering packets.
    fn reset(&mut self) -> Result<(), TransportError> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportError(pub String);

impl std::fmt::Display for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TransportError {}

/// Scripted transport: returns queued responses in order and records what was
/// sent. When no response is queued it acknowledges the last request.
#[derive(Default)]
pub struct FakeTransport {
    pub sent: Vec<Vec<u8>>,
    responses: VecDeque<Vec<u8>>,
}

impl FakeTransport {
    pub fn new(responses: Vec<Vec<u8>>) -> Self {
        Self {
            sent: Vec::new(),
            responses: responses.into(),
        }
    }

    /// Queued responses still waiting to be consumed.
    pub fn remaining(&self) -> usize {
        self.responses.len()
    }
}

impl Transport for FakeTransport {
    fn send(&mut self, packet: &[u8]) -> Result<(), TransportError> {
        self.sent.push(packet.to_vec());
        Ok(())
    }

    fn recv(&mut self, len: usize) -> Result<Vec<u8>, TransportError> {
        if let Some(response) = self.responses.pop_front() {
            return Ok(response);
        }
        // Default: acknowledge the last request with an empty response.
        let last = self.sent.last().cloned().unwrap_or_default();
        let mut response = vec![0u8; len];
        if last.len() > 1 {
            response[1] = last[1];
        }
        Ok(response)
    }
}

/// Build a response packet with an optional error code and payload at [3..].
pub fn response(request: &[u8], error: u8, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![0u8; request.len()];
    p[1] = request[1];
    p[2] = error;
    p[3..3 + payload.len()].copy_from_slice(payload);
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_acknowledges_by_default() {
        let mut t = FakeTransport::default();
        t.send(&[0x08, 0x02, 0x01, 0]).unwrap();
        let resp = t.recv(4).unwrap();
        assert_eq!(resp[1], 0x02);
        assert_eq!(t.sent.len(), 1);
    }

    #[test]
    fn fake_returns_queued_responses_in_order() {
        let mut t = FakeTransport::new(vec![vec![1], vec![2]]);
        t.send(&[0]).unwrap();
        assert_eq!(t.recv(1).unwrap(), vec![1]);
        t.send(&[0]).unwrap();
        assert_eq!(t.recv(1).unwrap(), vec![2]);
        assert_eq!(t.remaining(), 0);
    }
}
