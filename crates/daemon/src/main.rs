//! ckb daemon: enumerate supported Corsair devices and expose them over D-Bus.
//!
//! The daemon never links a GUI toolkit. Frontends talk to it through
//! `org.ckb.Daemon1` on `/org/ckb/Daemon`.

use ckb_daemon::service::{DeviceInfo, Manager};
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

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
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

    let manager = Manager::new(attached.iter().map(|e| DeviceInfo::from(*e)).collect());
    let _conn = zbus::connection::Builder::session()?
        .name("org.ckb.Daemon")?
        .serve_at("/org/ckb/Daemon", manager)?
        .build()
        .await?;
    println!("ckb-daemon listening on org.ckb.Daemon");

    std::future::pending::<()>().await;
    Ok(())
}
