//! ckb daemon: enumerate supported Corsair devices and expose them over D-Bus.
//!
//! The daemon never links a GUI toolkit. Frontends talk to it through
//! `org.ckb.Daemon1` on `/org/ckb/Daemon`.
//!
//! `ckb-daemon --probe` talks to the device directly (read-only) and prints
//! its identity - useful for bring-up without the D-Bus service.

use ckb_daemon::device::BragiDevice;
use ckb_daemon::service::{DeviceInfo, Manager};
use ckb_daemon::usb::UsbTransport;
use ckb_devices::protocol::bragi::property;
use ckb_devices::{find, DeviceEntry};

fn enumerate() -> Vec<&'static DeviceEntry> {
    let mut found = Vec::new();
    let Ok(list) = rusb::devices() else {
        return found;
    };
    for device in list.iter() {
        let Ok(desc) = device.device_descriptor() else {
            continue;
        };
        if let Some(entry) = find(desc.vendor_id(), desc.product_id()) {
            if !found.iter().any(|e: &&DeviceEntry| e.pid == entry.pid) {
                found.push(entry);
            }
        }
    }
    found
}

fn open_k100() -> Result<BragiDevice<UsbTransport>, Box<dyn std::error::Error>> {
    let entry = find(0x1b1c, 0x1bc5).ok_or("K100 not in device table")?;
    let transport = UsbTransport::open(entry.vid, entry.pid)?;
    println!(
        "opened {} on interface {}",
        entry.name,
        transport.interface()
    );
    Ok(BragiDevice::new(transport))
}

/// Read-only bring-up: open the device and read identity properties.
fn probe() -> Result<(), Box<dyn std::error::Error>> {
    let mut dev = open_k100()?;
    let app = dev.get(property::APP_VER)?;
    let bld = dev.get(property::BLD_VER)?;
    let vid = dev.get(property::VID)?;
    let pid = dev.get(property::PID)?;
    println!("app version: 0x{app:04x}");
    println!("bootloader:  0x{bld:04x}");
    println!("reported id: {vid:04x}:{pid:04x}");
    if let Ok(mode) = dev.get(property::MODE) {
        println!("mode:        {mode}");
    }
    if let Ok(rate) = dev.get(property::POLLRATE) {
        println!("pollrate:    {rate}");
    }
    if let Ok(b) = dev.get(property::BRIGHTNESS) {
        println!("brightness:  {b}");
    }
    Ok(())
}

/// Put the keyboard back into hardware lighting mode.
fn set_mode(mode: u16) -> Result<(), Box<dyn std::error::Error>> {
    let mut dev = open_k100()?;
    dev.set(property::MODE, mode)?;
    println!("mode set to {mode}");
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--probe") {
        return probe();
    }
    if args.iter().any(|a| a == "--hardware") {
        return set_mode(1);
    }
    if let Some(pos) = args.iter().position(|a| a == "--lighting-test") {
        let secs = args
            .get(pos + 1)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(10);
        return ckb_daemon::lighting::run_real(std::time::Duration::from_secs(secs));
    }

    let attached = enumerate();
    if attached.is_empty() {
        println!("no supported Corsair devices found");
    }
    for entry in &attached {
        println!(
            "{:04x}:{:04x}  {}  [{:?}]",
            entry.vid, entry.pid, entry.name, entry.protocol
        );
    }

    // Claim the D-Bus name first: a second daemon must fail here instead of
    // silently losing the device race later. No REPLACE_EXISTING: never steal
    // the name from a running instance.
    let conn = zbus::Connection::session().await?;
    let reply = conn
        .request_name_with_flags(
            "org.ckb.Daemon",
            zbus::fdo::RequestNameFlags::DoNotQueue.into(),
        )
        .await?;
    if reply != zbus::fdo::RequestNameReply::PrimaryOwner {
        return Err(format!("another ckb-daemon is already running ({reply:?})").into());
    }

    // Optional effect engine: opens the device only when an effect is applied.
    let mut engine = None;
    if args.iter().any(|a| a == "--engine") {
        let entry = find(0x1b1c, 0x1bc5).ok_or("K100 not in device table")?;
        engine = Some(ckb_daemon::engine::spawn(entry.vid, entry.pid));
        println!("effect engine ready (org.ckb.Daemon1 SetEffect)");
    }

    let manager = Manager::new(
        attached.iter().map(|e| DeviceInfo::from(*e)).collect(),
        engine.clone(),
    );
    conn.object_server().at("/org/ckb/Daemon", manager).await?;
    println!("ckb-daemon listening on org.ckb.Daemon");

    // Graceful shutdown so the engine can restore the keyboard's mode.
    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {},
        _ = sigterm.recv() => {},
    }
    if let Some(engine) = engine {
        // Blocks until the worker has restored hardware mode and released
        // the device.
        engine.shutdown();
    }
    Ok(())
}
