//! ckb-rust daemon library: device I/O, effects and the D-Bus service.
//!
//! The binary in `main.rs` wires these together; frontends talk to the
//! daemon through `org.ckb.Rust.Daemon1`.

pub mod audio;
pub mod backend;
pub mod config;
pub mod device;
pub mod effects;
pub mod engine;
pub mod input;
pub mod lighting;
pub mod profiles;
pub mod reactive;
pub mod screen;
pub mod service;
pub mod spec;
pub mod transport;
pub mod tray;
pub mod uinput;
pub mod usb;
