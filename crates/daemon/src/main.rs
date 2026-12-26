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
    let engines: Arc<std::sync::Mutex<std::collections::HashMap<String, ckb_rust_daemon::engine::EngineHandle>>> =
        Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
    let keymaps: Arc<std::sync::Mutex<std::collections::HashMap<String, String>>> =
        Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
    let mut primary_engine = None;
    let mut active_id = String::new();
    let mut router: Option<Arc<InputRouter>> = None;
    let grab_guard: Arc<std::sync::Mutex<Option<ckb_rust_daemon::input::GrabGuard>>> =
        Arc::new(std::sync::Mutex::new(None));
    let shutdown_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let engine_enabled = args.iter().any(|a| a == "--engine");
    let no_grab = args.iter().any(|a| a == "--no-grab");
    let (state_tx, mut state_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel::<String>();

    if engine_enabled {
        let mut device_entries: Vec<&'static DeviceEntry> = attached.clone();
        if device_entries.is_empty() {
            if let Some(k100) = find(0x1b1c, 0x1bc5) {
                device_entries.push(k100);
            }
        }
        // Prefer Bragi devices with a compiled-in keymap as primary.
        device_entries.sort_by_key(|e| {
            (
                if e.protocol == ckb_devices::Protocol::Bragi {
                    0
                } else {
                    1
                },
                if e.keymap.is_some() { 0 } else { 1 },
            )
        });

        for (idx, entry) in device_entries.into_iter().enumerate() {
            let id = format!("{:04x}:{:04x}", entry.vid, entry.pid);
            let km = ckb_devices::keymap_for(entry.vid, entry.pid);
            if let Some(json) = km.and_then(|k| serde_json::to_string(k).ok()) {
                keymaps.lock().unwrap().insert(id.clone(), json);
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
                    ckb_rust_daemon::engine::spawn_for_entry(entry, Some(on_input));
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
                if !no_grab {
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
                engines.lock().unwrap().insert(id, handle);
            } else {
                engines
                    .lock()
                    .unwrap()
                    .insert(id, ckb_rust_daemon::engine::spawn_for_entry(entry, None));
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
            engines.lock().unwrap().len()
        );
    }

    let manager = Manager::with_shared_engines(
        attached.iter().map(|e| DeviceInfo::from(*e)).collect(),
        true,
        engines.clone(),
        keymaps.clone(),
        router.clone(),
        active_id.clone(),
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

    // App-aware auto-profile switching: polls /proc/<pid>/comm every 2s only
    // when at least one saved profile defines an `app_match` rule.
    if engine_enabled {
        if let Some(primary) = primary_engine.clone() {
            let router_auto = router.clone();
            let tx_auto = state_tx.clone();
            let stop_auto = shutdown_flag.clone();
            tokio::spawn(async move {
                let store = ProfileStore::user_default();
                let mut active_auto: Option<String> = None;
                let mut saved_before_auto: Option<(String, u8)> = None;
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    if stop_auto.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    let Ok(profiles) = store.load() else {
                        continue;
                    };
                    let has_rules = profiles
                        .iter()
                        .any(|p| p.app_match.as_deref().is_some_and(|s| !s.trim().is_empty()));
                    if !has_rules {
                        if let Some((prev_eff, prev_pct)) = saved_before_auto.take() {
                            active_auto = None;
                            let p_restore = primary.clone();
                            let _ = tokio::task::spawn_blocking(move || {
                                if let Some(spec) =
                                    ckb_rust_daemon::engine::EffectSpec::parse(&prev_eff)
                                {
                                    let _ = p_restore.set(spec);
                                    let _ = p_restore.brightness_percent(prev_pct);
                                }
                            })
                            .await;
                            let _ = tx_auto.send(());
                        }
                        continue;
                    }
                    let procs = tokio::task::spawn_blocking(
                        ckb_rust_daemon::profiles::list_running_process_names,
                    )
                    .await
                    .unwrap_or_default();
                    let matched = profiles.into_iter().find(|p| {
                        p.app_match.as_deref().is_some_and(|pat| {
                            ckb_rust_daemon::profiles::matches_running_processes(pat, &procs)
                        })
                    });
                    match matched {
                        Some(profile) => {
                            if active_auto.as_deref() != Some(&profile.name) {
                                if active_auto.is_none() {
                                    saved_before_auto = Some((
                                        primary.current(),
                                        primary.current_brightness_percent(),
                                    ));
                                }
                                if let Some(spec) =
                                    ckb_rust_daemon::engine::EffectSpec::parse(&profile.effect)
                                {
                                    let p_apply = primary.clone();
                                    let bright = profile.brightness;
                                    let _ = tokio::task::spawn_blocking(move || {
                                        let _ = p_apply.brightness(bright);
                                        let _ = p_apply.set(spec);
                                    })
                                    .await;
                                    if let (Some(r), Some(cfg)) = (&router_auto, profile.bindings) {
                                        let _ = r.apply_config(cfg);
                                    }
                                    active_auto = Some(profile.name);
                                    let _ = tx_auto.send(());
                                }
                            }
                        }
                        None => {
                            if active_auto.take().is_some() {
                                if let Some((prev_eff, prev_pct)) = saved_before_auto.take() {
                                    let p_restore = primary.clone();
                                    let _ = tokio::task::spawn_blocking(move || {
                                        if let Some(spec) =
                                            ckb_rust_daemon::engine::EffectSpec::parse(&prev_eff)
                                        {
                                            let _ = p_restore.set(spec);
                                            let _ = p_restore.brightness_percent(prev_pct);
                                        }
                                    })
                                    .await;
                                    let _ = tx_auto.send(());
                                }
                            }
                        }
                    }
                }
            });
        }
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

    // Dynamic USB hotplug watcher: attach/detach engines and notify frontends.
    if engine_enabled {
        let conn_hp = conn.clone();
        let engines_hp = engines.clone();
        let keymaps_hp = keymaps.clone();
        let stop_hp = shutdown_flag.clone();
        let primary_id = active_id.clone();
        let initial_ids: std::collections::HashSet<String> = attached
            .iter()
            .map(|e| format!("{:04x}:{:04x}", e.vid, e.pid))
            .collect();
        tokio::spawn(async move {
            let mut prev_ids = initial_ids;
            let Ok(iface_ref) = conn_hp
                .object_server()
                .interface::<_, Manager>("/org/ckb/Rust/Daemon")
                .await
            else {
                return;
            };
            while !stop_hp.load(std::sync::atomic::Ordering::Relaxed) {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                if stop_hp.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                let Ok(current) = tokio::task::spawn_blocking(enumerate).await else {
                    continue;
                };
                let current_ids: std::collections::HashSet<String> = current
                    .iter()
                    .map(|e| format!("{:04x}:{:04x}", e.vid, e.pid))
                    .collect();

                // Attach newly plugged-in supported devices (Bragi, NXP, Legacy).
                for entry in &current {
                    let id = format!("{:04x}:{:04x}", entry.vid, entry.pid);
                    let already_present = engines_hp.lock().is_ok_and(|m| m.contains_key(&id));
                    if !already_present {
                        let km_json = ckb_devices::keymap_for(entry.vid, entry.pid)
                            .and_then(|k| serde_json::to_string(k).ok());
                        let handle = ckb_rust_daemon::engine::spawn_for_entry(entry, None);
                        if let Ok(mut map) = engines_hp.lock() {
                            map.insert(id.clone(), handle);
                        }
                        if let Some(json) = km_json {
                            if let Ok(mut km) = keymaps_hp.lock() {
                                km.insert(id.clone(), json);
                            }
                        }
                        println!("hotplug: attached {id} ({}) [{:?}]", entry.name, entry.protocol);
                    }
                }

                // Detach unplugged non-primary devices.
                let removed_ids: Vec<String> = engines_hp
                    .lock()
                    .map(|m| {
                        m.keys()
                            .filter(|id| **id != primary_id && !current_ids.contains(*id))
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                for id in removed_ids {
                    let handle = engines_hp.lock().ok().and_then(|mut m| m.remove(&id));
                    if let Ok(mut km) = keymaps_hp.lock() {
                        km.remove(&id);
                    }
                    if let Some(h) = handle {
                        println!("hotplug: detached {id}");
                        let _ = tokio::task::spawn_blocking(move || h.shutdown()).await;
                    }
                }

                if current_ids != prev_ids {
                    prev_ids = current_ids;
                    let _ = Manager::devices_changed(iface_ref.signal_emitter()).await;
                }
            }
        });
    }

    // Suspend/resume hook: release evdev grab & restore hardware mode before
    // sleep, then re-attach lighting & grab after wake.
    if engine_enabled {
        let engines_pw = engines.clone();
        let router_pw = router.clone();
        let grab_pw = grab_guard.clone();
        let stop_pw = shutdown_flag.clone();
        let tx_pw = state_tx.clone();
        tokio::spawn(async move {
            let Ok(sys) = zbus::Connection::system().await else {
                return;
            };
            let Ok(proxy) = zbus::Proxy::new(
                &sys,
                "org.freedesktop.login1",
                "/org/freedesktop/login1",
                "org.freedesktop.login1.Manager",
            )
            .await
            else {
                return;
            };
            let Ok(mut stream) = proxy.receive_signal("PrepareForSleep").await else {
                return;
            };
            let acquire_sleep_lock = || async {
                proxy
                    .call::<_, _, zbus::zvariant::OwnedFd>(
                        "Inhibit",
                        &(
                            "sleep",
                            "ckb-rust-daemon",
                            "Restore Corsair hardware mode before sleep",
                            "delay",
                        ),
                    )
                    .await
                    .ok()
            };
            let mut sleep_lock: Option<zbus::zvariant::OwnedFd> = acquire_sleep_lock().await;
            if sleep_lock.is_some() {
                println!("power: acquired systemd-logind sleep delay inhibitor");
            }
            let mut saved_states: Vec<(ckb_rust_daemon::engine::EngineHandle, String, u8)> =
                Vec::new();
            while let Some(msg) = ckb_rust_daemon::config::next_stream_item(&mut stream).await {
                if stop_pw.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                let Ok(sleeping) = msg.body().deserialize::<bool>() else {
                    continue;
                };
                if sleeping {
                    let snapshot: Vec<(ckb_rust_daemon::engine::EngineHandle, String, u8)> =
                        engines_pw
                            .lock()
                            .map(|m| {
                                m.values()
                                    .map(|h| (h.clone(), h.current(), h.current_brightness_percent()))
                                    .collect()
                            })
                            .unwrap_or_default();
                    saved_states = snapshot.clone();
                    if let Ok(mut g) = grab_pw.lock() {
                        drop(g.take());
                    }
                    let _ = tokio::task::spawn_blocking(move || {
                        for (h, _, _) in snapshot {
                            let _ = h.set(ckb_rust_daemon::engine::EffectSpec::Off);
                        }
                    })
                    .await;
                    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                    // Release the delay lock last so logind only enters S3 after
                    // the keyboard is safely back in hardware mode.
                    drop(sleep_lock.take());
                    println!("power: prepared for sleep (released grab, restored hardware mode)");
                } else {
                    sleep_lock = acquire_sleep_lock().await;
                    let reset_count = tokio::task::spawn_blocking(reset_corsair_usb_devices)
                        .await
                        .unwrap_or(0);
                    if reset_count > 0 {
                        for _ in 0..25 {
                            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                            if ckb_rust_daemon::reactive::find_corsair_keyboard_event().is_some() {
                                break;
                            }
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                    } else {
                        tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
                    }
                    if !no_grab {
                        if let Some(ref r) = router_pw {
                            if let Some(g) = r.start_evdev_grab() {
                                if let Ok(mut slot) = grab_pw.lock() {
                                    *slot = Some(g);
                                }
                            }
                        }
                    }
                    let to_restore = std::mem::take(&mut saved_states);
                    let _ = tokio::task::spawn_blocking(move || {
                        for (h, eff, pct) in to_restore {
                            if let Some(spec) = ckb_rust_daemon::engine::EffectSpec::parse(&eff) {
                                if spec != ckb_rust_daemon::engine::EffectSpec::Off {
                                    let _ = h.set(spec);
                                    let _ = h.brightness_percent(pct);
                                }
                            }
                        }
                    })
                    .await;
                    let _ = tx_pw.send(());
                    println!("power: resumed from sleep (restored lighting & grab)");
                }
            }
        });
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
    let handles: Vec<ckb_rust_daemon::engine::EngineHandle> = engines
        .lock()
        .map(|mut m| m.drain().map(|(_, h)| h).collect())
        .unwrap_or_default();
    for handle in handles {
        handle.shutdown();
    }
    Ok(())
}

/// Toggle sysfs `authorized` `0 -> 1` on attached Corsair USB devices (`1b1c:*`)
/// after S3 wake to clear firmware `-EOVERFLOW` (`-75`) IRQ storms without a
/// physical replug.
fn reset_corsair_usb_devices() -> usize {
    let Ok(entries) = std::fs::read_dir("/sys/bus/usb/devices") else {
        return 0;
    };
    let mut targets = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(vid) = std::fs::read_to_string(path.join("idVendor")) else {
            continue;
        };
        if !vid.trim().eq_ignore_ascii_case("1b1c") {
            continue;
        }
        let auth = path.join("authorized");
        if !auth.exists() {
            continue;
        }
        let pid = std::fs::read_to_string(path.join("idProduct"))
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        targets.push((path, auth, pid));
    }
    if targets.is_empty() {
        return 0;
    }
    let mut reset = 0usize;
    let mut deauthorized = Vec::new();
    for (path, auth, pid) in targets {
        if std::fs::write(&auth, "0").is_ok() {
            deauthorized.push((path, auth, pid));
        }
    }
    if deauthorized.is_empty() {
        return 0;
    }
    std::thread::sleep(std::time::Duration::from_millis(350));
    for (path, auth, pid) in deauthorized {
        if std::fs::write(&auth, "1").is_ok() {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            println!("power: reset Corsair USB device {name} (1b1c:{pid})");
            reset += 1;
        }
    }
    reset
}
