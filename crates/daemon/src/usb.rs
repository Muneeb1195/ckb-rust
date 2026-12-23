//! Real USB transport over libusb (rusb).
//!
//! Finds the Corsair vendor interface (the one with an interrupt OUT
//! endpoint), detaches the kernel driver for it, and exchanges Bragi packets
//! via interrupt transfers. Requires udev access to the device node - see
//! `linux/udev/70-ckb-parity.rules`.

use std::time::Duration;

use rusb::{Context, DeviceHandle, Direction, TransferType, UsbContext};

use crate::transport::{Transport, TransportError};

fn io(e: impl std::fmt::Display) -> TransportError {
    TransportError(e.to_string())
}

/// An open Corsair USB interface.
pub struct UsbTransport {
    handle: DeviceHandle<Context>,
    interface: u8,
    ep_out: u8,
    ep_in: u8,
    timeout: Duration,
}

/// Endpoints picked for a device interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Endpoints {
    pub interface: u8,
    pub out: u8,
    pub in_: u8,
}

/// Find the interface with an interrupt OUT endpoint (the Corsair vendor
/// interface) and its matching IN endpoint.
pub fn find_vendor_interface(device: &rusb::Device<Context>) -> Result<Endpoints, TransportError> {
    let config = device.active_config_descriptor().map_err(io)?;
    for interface in config.interfaces() {
        for desc in interface.descriptors() {
            let mut out = None;
            let mut in_ = None;
            for ep in desc.endpoint_descriptors() {
                if ep.transfer_type() == TransferType::Interrupt {
                    match ep.direction() {
                        Direction::Out => out = Some(ep.address()),
                        Direction::In => in_ = Some(ep.address()),
                    }
                }
            }
            if let (Some(out), Some(in_)) = (out, in_) {
                return Ok(Endpoints {
                    interface: desc.interface_number(),
                    out,
                    in_,
                });
            }
        }
    }
    Err(TransportError(
        "no interrupt OUT/IN endpoint pair found".into(),
    ))
}

impl UsbTransport {
    /// Open a device by VID/PID and claim its vendor interface.
    pub fn open(vid: u16, pid: u16) -> Result<Self, TransportError> {
        let ctx = Context::new().map_err(io)?;
        let device = ctx
            .devices()
            .map_err(io)?
            .iter()
            .find(|d| {
                d.device_descriptor()
                    .map(|desc| desc.vendor_id() == vid && desc.product_id() == pid)
                    .unwrap_or(false)
            })
            .ok_or_else(|| TransportError(format!("device {vid:04x}:{pid:04x} not found")))?;

        let eps = find_vendor_interface(&device)?;
        let handle = device.open().map_err(io)?;
        // The kernel HID driver owns the vendor interface; take it over.
        handle.set_auto_detach_kernel_driver(true).map_err(io)?;
        handle.claim_interface(eps.interface).map_err(io)?;

        Ok(Self {
            handle,
            interface: eps.interface,
            ep_out: eps.out,
            ep_in: eps.in_,
            timeout: Duration::from_millis(250),
        })
    }

    pub fn interface(&self) -> u8 {
        self.interface
    }
}

impl Transport for UsbTransport {
    fn send(&mut self, packet: &[u8]) -> Result<(), TransportError> {
        self.handle
            .write_interrupt(self.ep_out, packet, self.timeout)
            .map_err(io)?;
        Ok(())
    }

    fn recv(&mut self, len: usize) -> Result<Vec<u8>, TransportError> {
        let mut response = vec![0u8; len];
        let n = self
            .handle
            .read_interrupt(self.ep_in, &mut response, self.timeout)
            .map_err(io)?;
        response.truncate(n);
        Ok(response)
    }
}

impl Drop for UsbTransport {
    fn drop(&mut self) {
        let _ = self.handle.release_interface(self.interface);
        // auto-detach restores the kernel driver on release
    }
}
