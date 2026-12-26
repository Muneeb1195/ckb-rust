//! Real USB transport over libusb (rusb).
//!
//! Finds the Corsair vendor interface (the one with an interrupt OUT
//! endpoint), detaches the kernel driver for it, and exchanges Bragi packets
//! via interrupt transfers. Requires udev access to the device node - see
//! `packaging/udev/70-ckb-rust.rules`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use rusb::{Context, DeviceHandle, Direction, TransferType, UsbContext};

use crate::transport::{Transport, TransportError};

/// Callback invoked with raw packets read from the auxiliary HID endpoint.
pub type InputCallback = Arc<dyn Fn(&[u8]) + Send + Sync>;

fn io(e: impl std::fmt::Display) -> TransportError {
    TransportError(e.to_string())
}

/// Background reader for the keyboard's auxiliary vendor input interface.
///
/// In software mode the K100 reports key events on interface 2 as well as
/// interface 0. If that endpoint is not drained, its buffer fills while
/// typing and the firmware wedges. Upstream ckb-next continuously reads all
/// of the keyboard's interrupt-IN endpoints for the same reason.
struct Drainer {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    dispatch: Option<JoinHandle<()>>,
}

impl Drainer {
    fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if let Some(dispatch) = self.dispatch.take() {
            let _ = dispatch.join();
        }
    }
}

/// An open Corsair USB interface.
pub struct UsbTransport {
    handle: DeviceHandle<Context>,
    interface: u8,
    ep_out: u8,
    ep_in: u8,
    timeout: Duration,
    drainer: Option<Drainer>,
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

/// Find the auxiliary vendor HID input interface (interface 2 on the K100)
/// and its interrupt-IN endpoint.
///
/// It is a HID interface with no boot subclass/protocol and a single
/// interrupt-IN endpoint of at most 64 bytes. Interface 0 is the boot
/// keyboard and interface 3 the boot mouse, so neither matches; interface 1
/// is the lighting interface we already claimed.
fn find_aux_input(device: &rusb::Device<Context>, vendor_iface: u8) -> Option<(u8, u8)> {
    let config = device.active_config_descriptor().ok()?;
    for interface in config.interfaces() {
        for desc in interface.descriptors() {
            let num = desc.interface_number();
            if num == vendor_iface
                || desc.class_code() != 0x03
                || desc.sub_class_code() != 0
                || desc.protocol_code() != 0
            {
                continue;
            }
            let mut endpoints = desc.endpoint_descriptors();
            let (Some(ep), None) = (endpoints.next(), endpoints.next()) else {
                continue;
            };
            if ep.transfer_type() == TransferType::Interrupt
                && ep.direction() == Direction::In
                && ep.max_packet_size() <= 64
            {
                return Some((num, ep.address()));
            }
        }
    }
    None
}

/// Claim the auxiliary input interface on its own handle and drain it in the
/// background. If the interface exists but cannot be claimed, fail the open:
/// leaving it undrained would wedge the keyboard as soon as the user types
/// while a software effect is running.
fn start_drainer(
    device: &rusb::Device<Context>,
    vendor_iface: u8,
    on_input: Option<InputCallback>,
) -> Result<Option<Drainer>, TransportError> {
    let Some((aux_iface, aux_ep)) = find_aux_input(device, vendor_iface) else {
        return Ok(None);
    };
    let aux = device.open().map_err(io)?;
    aux.set_auto_detach_kernel_driver(true).map_err(io)?;
    aux.claim_interface(aux_iface).map_err(|e| {
        TransportError(format!(
            "cannot claim auxiliary input interface {aux_iface}: {e}"
        ))
    })?;

    let (tx, dispatch) = if let Some(cb) = on_input {
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        let dispatch = std::thread::spawn(move || {
            while let Ok(pkt) = rx.recv() {
                cb(&pkt);
            }
        });
        (Some(tx), Some(dispatch))
    } else {
        (None, None)
    };

    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = stop.clone();
    let thread = std::thread::spawn(move || {
        let mut buf = [0u8; 64];
        while !stop_thread.load(Ordering::Relaxed) {
            match aux.read_interrupt(aux_ep, &mut buf, Duration::from_millis(200)) {
                Ok(n) => {
                    if n > 0 {
                        if let Some(tx) = &tx {
                            let _ = tx.send(buf[..n].to_vec());
                        }
                    }
                }
                Err(rusb::Error::Timeout) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        let _ = aux.release_interface(aux_iface);
    });
    Ok(Some(Drainer {
        stop,
        thread: Some(thread),
        dispatch,
    }))
}

impl UsbTransport {
    /// Open a device by VID/PID and claim its vendor interface.
    pub fn open(vid: u16, pid: u16) -> Result<Self, TransportError> {
        Self::open_with_input(vid, pid, None)
    }

    /// Open a device by VID/PID, forwarding auxiliary HID input packets to
    /// `on_input` while draining the endpoint.
    pub fn open_with_input(
        vid: u16,
        pid: u16,
        on_input: Option<InputCallback>,
    ) -> Result<Self, TransportError> {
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

        // Keep the auxiliary input endpoint drained while we drive lighting.
        let drainer = start_drainer(&device, eps.interface, on_input)?;

        Ok(Self {
            handle,
            interface: eps.interface,
            ep_out: eps.out,
            ep_in: eps.in_,
            // Match ckb-next's response timeout (2 s).
            timeout: Duration::from_millis(2000),
            drainer,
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

    /// Issue a USB port reset via libusb. The caller must drop this transport
    /// and reopen the device afterwards; a reset re-enumerates the keyboard.
    fn reset(&mut self) -> Result<(), TransportError> {
        if let Some(drainer) = self.drainer.take() {
            drainer.stop();
        }
        self.handle.reset().map_err(io)
    }
}

impl Drop for UsbTransport {
    fn drop(&mut self) {
        if let Some(drainer) = self.drainer.take() {
            drainer.stop();
        }
        let _ = self.handle.release_interface(self.interface);
        // auto-detach restores the kernel driver on release
    }
}

/// Send a single vendor control transfer to a legacy Corsair USB device.
pub fn send_control_transfer(
    vid: u16,
    pid: u16,
    xfer: ckb_devices::protocol::legacy::ControlTransfer,
) -> Result<(), TransportError> {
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
    let handle = device.open().map_err(io)?;
    handle
        .write_control(
            xfer.request_type,
            xfer.request,
            xfer.value,
            xfer.index,
            &[],
            Duration::from_secs(2),
        )
        .map_err(io)?;
    Ok(())
}
