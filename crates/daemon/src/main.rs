//! ckb-rust daemon: enumerate supported Corsair devices and expose them over D-Bus.
//!
//! The daemon never links a GUI toolkit. Frontends talk to it through
//! `org.ckb.Rust.Daemon1` on `/org/ckb/Rust/Daemon`.
//!
//! `ckb-rust-daemon --probe` talks to the device directly (read-only) and prints
//! its identity - useful for bring-up without the D-Bus service.

use std::sync::{Arc, OnceLock};

use ckb_devices::protocol::bragi::property;
use ckb_devices::{find, DeviceEntry};
use ckb_rust_daemon::device::BragiDevice;
use ckb_rust_daemon::input::{BindingStore, InputRouter};
use ckb_rust_daemon::profiles::ProfileStore;
use ckb_rust_daemon::service::{DeviceInfo, Manager};
use ckb_rust_daemon::usb::UsbTransport;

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
        return ckb_rust_daemon::lighting::run_real(std::time::Duration::from_secs(secs));
    }
    if args.iter().any(|a| a == "--tray-only") {
        return ckb_rust_daemon::tray::run_tray_only().await;
    }

    let system_mode = args.iter().any(|a| a == "--system");
    let config_dir_arg = args.iter().enumerate().find_map(|(i, a)| {
        if let Some(val) = a.strip_prefix("--config-dir=") {
            Some(val.to_string())
        } else if a == "--config-dir" {
            args.get(i + 1).cloned()
        } else {
            None
        }
    });
    if let Some(dir) = config_dir_arg {
        ckb_rust_daemon::config::set_config_dir(std::path::PathBuf::from(dir));
    } else if system_mode {
        ckb_rust_daemon::config::set_config_dir(std::path::PathBuf::from("/var/lib/ckb-rust"));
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
    let conn = if system_mode {
        zbus::Connection::system().await?
    } else {
        zbus::Connection::session().await?
    };
    let reply = conn
        .request_name_with_flags(
            "org.ckb.Rust.Daemon",
            zbus::fdo::RequestNameFlags::DoNotQueue.into(),
        )
        .await?;
    if reply != zbus::fdo::RequestNameReply::PrimaryOwner {
        return Err(format!("another ckb-rust-daemon is already running ({reply:?})").into());
    }

    // Spawn a lazy engine for every attached Bragi device (falling back to the
    // K100 ID if none are plugged in at startup).
    let mut engines = std::collections::HashMap::new();
    let mut keymaps = std::collections::HashMap::new();
    let mut primary_engine = None;
    let mut active_id = String::new();
    let mut router: Option<Arc<InputRouter>> = None;
    let grab_guard: Arc<std::sync::Mutex<Option<ckb_rust_daemon::input::GrabGuard>>> =
        Arc::new(std::sync::Mutex::new(None));
    let shutdown_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (state_tx, mut state_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel::<String>();

    if args.iter().any(|a| a == "--engine") {
        let mut bragi_entries: Vec<&'static DeviceEntry> = attached
            .iter()
            .copied()
            .filter(|e| e.protocol == ckb_devices::Protocol::Bragi)
            .collect();
        if bragi_entries.is_empty() {
            if let Some(k100) = find(0x1b1c, 0x1bc5) {
                bragi_entries.push(k100);
            }
        }
        // Put devices with a compiled-in keymap first so they become primary.
        bragi_entries.sort_by_key(|e| if e.keymap.is_some() { 0 } else { 1 });

        for (idx, entry) in bragi_entries.into_iter().enumerate() {
            let id = format!("{:04x}:{:04x}", entry.vid, entry.pid);
            let km = ckb_devices::keymap_for(entry.vid, entry.pid);
            if let Some(json) = km.and_then(|k| serde_json::to_string(k).ok()) {
                keymaps.insert(id.clone(), json);
            }
            if idx == 0 {
                let router_slot: Arc<OnceLock<Arc<InputRouter>>> = Arc::new(OnceLock::new());
                let router_cb_slot = router_slot.clone();
                let on_input: ckb_rust_daemon::usb::InputCallback = Arc::new(move |pkt| {
                    if let Some(r) = router_cb_slot.get() {
                        r.handle_raw_packet(pkt);
                    }
                });
                let handle =
                    ckb_rust_daemon::engine::spawn_with_input(entry.vid, entry.pid, Some(on_input));
                let input_router = Arc::new(InputRouter::new(
                    handle.clone(),
                    km,
                    BindingStore::user_default(),
                    ProfileStore::user_default(),
                ));
                let tx_notify = state_tx.clone();
                input_router.set_state_notifier(Arc::new(move || {
                    let _ = tx_notify.send(());
                }));
                if system_mode {
                    let tx_cmd = cmd_tx.clone();
                    input_router.set_command_handler(Arc::new(move |cmd| {
                        let _ = tx_cmd.send(cmd.to_string());
                    }));
                }
                if !args.iter().any(|a| a == "--no-grab") {
                    if let Some(g) = input_router.start_evdev_grab() {
                        *grab_guard.lock().unwrap() = Some(g);
                    } else {
                        let router_retry = input_router.clone();
                        let guard_slot = grab_guard.clone();
                        let stop_retry = shutdown_flag.clone();
                        tokio::spawn(async move {
                            for _ in 0..10 {
                                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                                if stop_retry.load(std::sync::atomic::Ordering::Relaxed) {
                                    break;
                                }
                                if let Some(g) = router_retry.start_evdev_grab() {
                                    *guard_slot.lock().unwrap() = Some(g);
                                    break;
                                }
                            }
                        });
                    }
                }
                let _ = router_slot.set(input_router.clone());
                router = Some(input_router);
                primary_engine = Some(handle.clone());
                active_id = id.clone();
                engines.insert(id, handle);
            } else {
                engines.insert(id, ckb_rust_daemon::engine::spawn(entry.vid, entry.pid));
            }
        }
        // Restore last active effect/brightness so software mode, wheel ring,
        // G-keys, and Win-Lock work immediately at login.
        if let (Some(saved), Some(primary)) =
            (ckb_rust_daemon::engine::load_last_state(), &primary_engine)
        {
            if let Some(spec) = ckb_rust_daemon::engine::EffectSpec::parse(&saved.effect) {
                if spec != ckb_rust_daemon::engine::EffectSpec::Off {
                    let _ = primary.set(spec);
                    let _ = primary.brightness_percent(saved.brightness_pct);
                }
            }
        }
        println!(
            "effect engine ready ({} device(s), active: {active_id})",
            engines.len()
        );
    }

    let manager = Manager::with_engines(
        attached.iter().map(|e| DeviceInfo::from(*e)).collect(),
        true,
        engines.clone(),
        keymaps,
        router.clone(),
        active_id,
    );
    conn.object_server()
        .at("/org/ckb/Rust/Daemon", manager)
        .await?;
    println!("ckb-rust-daemon listening on org.ckb.Rust.Daemon");

    // Forward hardware-button state changes (light, lock, wheel, profile) to D-Bus.
    if let (Some(primary), Some(input_router)) = (primary_engine.clone(), router.clone()) {
        let conn_sig = conn.clone();
        tokio::spawn(async move {
            let Ok(iface_ref) = conn_sig
                .object_server()
                .interface::<_, Manager>("/org/ckb/Rust/Daemon")
                .await
            else {
                return;
            };
            while state_rx.recv().await.is_some() {
                let effect = primary.current();
                let pct = primary.current_brightness_percent();
                let wheel = input_router.config().active_wheel;
                let lock = input_router.win_lock();
                ckb_rust_daemon::engine::save_last_state(&effect, pct);
                let _ =
                    Manager::state_changed(iface_ref.signal_emitter(), &effect, pct, &wheel, lock)
                        .await;
            }
        });
    }

    // Forward user-bound shell commands from root system daemon to the user tray helper.
    if system_mode {
        let conn_cmd = conn.clone();
        tokio::spawn(async move {
            let Ok(iface_ref) = conn_cmd
                .object_server()
                .interface::<_, Manager>("/org/ckb/Rust/Daemon")
                .await
            else {
                return;
            };
            while let Some(cmd) = cmd_rx.recv().await {
                let _ = Manager::run_user_command(iface_ref.signal_emitter(), &cmd).await;
            }
        });
    }

    let shutdown = Arc::new(tokio::sync::Notify::new());
    if !system_mode && !args.iter().any(|a| a == "--no-tray") {
        let device_name = attached
            .first()
            .map(|e| e.name.clone())
            .unwrap_or_else(|| "No device".to_string());
        if let Err(e) = ckb_rust_daemon::tray::register(
            &conn,
            device_name,
            primary_engine,
            ProfileStore::user_default(),
            shutdown.clone(),
        )
        .await
        {
            eprintln!("tray: failed to initialize ({e})");
        }
    }

    // Graceful shutdown: always release evdev grab before restoring hardware mode.
    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {},
        _ = sigterm.recv() => {},
        _ = shutdown.notified() => {},
    }
    shutdown_flag.store(true, std::sync::atomic::Ordering::Relaxed);
    drop(grab_guard.lock().unwrap().take());
    for (_, handle) in engines {
        handle.shutdown();
    }
    Ok(())
}
