//! ckb daemon library: device I/O, effects and the D-Bus service.
//!
//! The binary in `main.rs` wires these together; frontends talk to the
//! daemon through `org.ckb.Daemon1`.

pub mod device;
pub mod effects;
pub mod engine;
pub mod lighting;
pub mod service;
pub mod transport;
pub mod usb;
