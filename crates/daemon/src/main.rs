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

/// Read-only bring-up: open the device and read identity properties.
fn probe() -> Result<(), Box<dyn std::error::Error>> {
    let entry = find(0x1b1c, 0x1bc5).ok_or("K100 not in device table")?;
    let transport = UsbTransport::open(entry.vid, entry.pid)?;
    println!(
        "opened {} on interface {}",
        entry.name,
        transport.interface()
    );
    let mut dev = BragiDevice::new(transport);
    let app = dev.get(property::APP_VER)?;
    let bld = dev.get(property::BLD_VER)?;
    let vid = dev.get(property::VID)?;
    let pid = dev.get(property::PID)?;
    println!("app version: 0x{app:04x}");
    println!("bootloader:  0x{bld:04x}");
    println!("reported id: {vid:04x}:{pid:04x}");
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--probe") {
        return probe();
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

    // Optional effect engine: owns the device on a worker thread.
    let mut engine = None;
    if args.iter().any(|a| a == "--engine") {
        let entry = find(0x1b1c, 0x1bc5).ok_or("K100 not in device table")?;
        let transport = UsbTransport::open(entry.vid, entry.pid)?;
        let dev = BragiDevice::new(transport);
        engine = Some(ckb_daemon::engine::spawn(dev));
        println!("effect engine running (org.ckb.Daemon1 SetEffect)");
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
        engine.shutdown();
        // Give the worker a frame or two to restore hardware mode.
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    Ok(())
}
