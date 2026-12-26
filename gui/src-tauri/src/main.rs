//! ckb-rust GUI: an on-demand Tauri frontend for the ckb-rust daemon.
//!
//! It talks to `org.ckb.Rust.Daemon` over D-Bus, exactly like the CLI. The window
//! only exists while the user has it open.

use serde::Serialize;
use tauri::async_runtime::Mutex;
use tauri::{Emitter, Manager};
use zbus::proxy;

const GUI_BUS_NAME: &str = "org.ckb.Rust.Gui";
const GUI_BUS_PATH: &str = "/org/ckb/Rust/Gui";
const GUI_BUS_IFACE: &str = "org.ckb.Rust.Gui1";

struct GuiBusGuard(#[allow(dead_code)] Option<zbus::Connection>);

struct GuiController {
    app: tauri::AppHandle,
}

#[zbus::interface(name = "org.ckb.Rust.Gui1")]
impl GuiController {
    fn show(&self) {
        if let Some(win) = self.app.get_webview_window("main") {
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
        }
    }

    fn toggle(&self) {
        if let Some(win) = self.app.get_webview_window("main") {
            let visible = win.is_visible().unwrap_or(false);
            let minimized = win.is_minimized().unwrap_or(false);
            if visible && !minimized {
                let _ = win.hide();
            } else {
                let _ = win.unminimize();
                let _ = win.show();
                let _ = win.set_focus();
            }
        }
    }
}

#[proxy(
    interface = "org.ckb.Rust.Daemon1",
    default_service = "org.ckb.Rust.Daemon",
    default_path = "/org/ckb/Rust/Daemon"
)]
trait Daemon {
    async fn list_devices(&self) -> zbus::Result<Vec<(String, String, String, String)>>;
    async fn active_device(&self) -> zbus::Result<String>;
    async fn set_active_device(&self, id: &str) -> zbus::Result<String>;
    async fn set_effect(&self, spec: &str) -> zbus::Result<String>;
    async fn current_effect(&self) -> zbus::Result<String>;
    async fn set_brightness(&self, level: u8) -> zbus::Result<()>;
    async fn current_brightness(&self) -> zbus::Result<u8>;
    async fn set_brightness_percent(&self, pct: u8) -> zbus::Result<()>;
    async fn current_brightness_percent(&self) -> zbus::Result<u8>;
    async fn device_details(&self) -> zbus::Result<(u32, u32, u8)>;
    async fn set_poll_rate(&self, hz: u32) -> zbus::Result<()>;
    async fn battery_status(&self) -> zbus::Result<(u8, u8)>;
    async fn get_win_lock(&self) -> zbus::Result<bool>;
    async fn set_win_lock(&self, locked: bool) -> zbus::Result<()>;
    async fn get_sync_all(&self) -> zbus::Result<bool>;
    async fn set_sync_all(&self, enabled: bool) -> zbus::Result<()>;
    async fn get_dpi(&self) -> zbus::Result<(u8, u16, u16)>;
    async fn set_dpi(&self, stage: u8, x: u16, y: u16) -> zbus::Result<()>;
    async fn get_angle_snap(&self) -> zbus::Result<bool>;
    async fn set_angle_snap(&self, enabled: bool) -> zbus::Result<()>;
    async fn get_keymap(&self) -> zbus::Result<String>;
    async fn get_bindings(&self) -> zbus::Result<String>;
    async fn set_binding(&self, key_id: &str, action_json: &str) -> zbus::Result<()>;
    async fn clear_binding(&self, key_id: &str) -> zbus::Result<()>;
    async fn set_wheel_mode(&self, mode: &str) -> zbus::Result<()>;
    async fn save_wheel_profiles(&self, profiles_json: &str, active_id: &str) -> zbus::Result<()>;
    async fn list_profiles(&self) -> zbus::Result<Vec<(String, String, u8)>>;
    async fn save_profile(
        &self,
        name: &str,
        spec: &str,
        brightness: u8,
    ) -> zbus::Result<String>;
    async fn delete_profile(&self, name: &str) -> zbus::Result<()>;
    async fn apply_profile(&self, name: &str) -> zbus::Result<String>;
    async fn import_ckb_profile(&self, name: &str, contents: &str) -> zbus::Result<String>;
    async fn list_profile_rules(&self) -> zbus::Result<Vec<(String, String)>>;
    async fn set_profile_app_match(&self, name: &str, pattern: &str) -> zbus::Result<()>;
}

async fn connect_daemon_bus() -> Result<zbus::Connection, String> {
    if let Ok(sys) = zbus::Connection::system().await {
        if let Ok(dbus) = zbus::fdo::DBusProxy::new(&sys).await {
            if let Ok(bus_name) = zbus::names::BusName::try_from("org.ckb.Rust.Daemon") {
                if dbus.name_has_owner(bus_name).await.unwrap_or(false) {
                    return Ok(sys);
                }
            }
        }
    }
    zbus::Connection::session()
        .await
        .map_err(|e| format!("session bus: {e}"))
}

#[derive(Default)]
struct BusState {
    conn: Mutex<Option<zbus::Connection>>,
}

impl BusState {
    async fn connection(&self) -> Result<zbus::Connection, String> {
        let mut guard = self.conn.lock().await;
        if let Some(conn) = guard.as_ref() {
            return Ok(conn.clone());
        }
        let conn = connect_daemon_bus().await?;
        *guard = Some(conn.clone());
        Ok(conn)
    }

    async fn proxy(&self) -> Result<DaemonProxy<'static>, String> {
        let conn = self.connection().await?;
        match DaemonProxy::builder(&conn).build().await {
            Ok(p) => Ok(p),
            Err(_) => {
                *self.conn.lock().await = None;
                let fresh = self.connection().await?;
                DaemonProxy::builder(&fresh)
                    .build()
                    .await
                    .map_err(|e| e.to_string())
            }
        }
    }

    async fn reset(&self) {
        *self.conn.lock().await = None;
    }
}

#[derive(Serialize)]
struct Device {
    id: String,
    name: String,
    protocol: String,
    capabilities: Vec<String>,
}

#[derive(Serialize)]
struct Profile {
    name: String,
    effect: String,
    brightness: u8,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeviceDetails {
    app_version: String,
    bootloader: String,
    poll_rate_index: u8,
    poll_rate_hz: u32,
}

/// Bragi firmware words pack major/minor/patch in the low three bytes.
fn format_version(v: u32) -> String {
    format!("{}.{}.{}", v & 0xff, (v >> 8) & 0xff, (v >> 16) & 0xff)
}

fn poll_hz(index: u8) -> u32 {
    match index {
        1 => 125,
        2 => 250,
        3 => 500,
        4 => 1000,
        5 => 2000,
        6 => 4000,
        7 => 8000,
        _ => 0,
    }
}

#[tauri::command]
async fn devices(state: tauri::State<'_, BusState>) -> Result<Vec<Device>, String> {
    let listed = match state.proxy().await?.list_devices().await {
        Ok(list) => list,
        Err(first_err) => {
            state.reset().await;
            state
                .proxy()
                .await?
                .list_devices()
                .await
                .map_err(|_| first_err.to_string())?
        }
    };
    Ok(listed
        .into_iter()
        .map(|(id, name, protocol, capabilities)| Device {
            id,
            name,
            protocol,
            capabilities: capabilities
                .split(',')
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect(),
        })
        .collect())
}

#[tauri::command]
async fn active_device(state: tauri::State<'_, BusState>) -> Result<String, String> {
    state
        .proxy()
        .await?
        .active_device()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_active_device(
    state: tauri::State<'_, BusState>,
    id: String,
) -> Result<String, String> {
    state
        .proxy()
        .await?
        .set_active_device(&id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_effect(state: tauri::State<'_, BusState>, spec: String) -> Result<String, String> {
    state
        .proxy()
        .await?
        .set_effect(&spec)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn current_effect(state: tauri::State<'_, BusState>) -> Result<String, String> {
    state
        .proxy()
        .await?
        .current_effect()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_brightness(state: tauri::State<'_, BusState>, level: u8) -> Result<(), String> {
    state
        .proxy()
        .await?
        .set_brightness(level)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn current_brightness(state: tauri::State<'_, BusState>) -> Result<u8, String> {
    state
        .proxy()
        .await?
        .current_brightness()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_brightness_percent(state: tauri::State<'_, BusState>, pct: u8) -> Result<(), String> {
    state
        .proxy()
        .await?
        .set_brightness_percent(pct)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn current_brightness_percent(state: tauri::State<'_, BusState>) -> Result<u8, String> {
    state
        .proxy()
        .await?
        .current_brightness_percent()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_bindings(state: tauri::State<'_, BusState>) -> Result<String, String> {
    state
        .proxy()
        .await?
        .get_bindings()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_binding(
    state: tauri::State<'_, BusState>,
    key_id: String,
    action_json: String,
) -> Result<(), String> {
    state
        .proxy()
        .await?
        .set_binding(&key_id, &action_json)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn clear_binding(state: tauri::State<'_, BusState>, key_id: String) -> Result<(), String> {
    state
        .proxy()
        .await?
        .clear_binding(&key_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_wheel_mode(state: tauri::State<'_, BusState>, mode: String) -> Result<(), String> {
    state
        .proxy()
        .await?
        .set_wheel_mode(&mode)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn save_wheel_profiles(
    state: tauri::State<'_, BusState>,
    profiles_json: String,
    active_id: String,
) -> Result<(), String> {
    state
        .proxy()
        .await?
        .save_wheel_profiles(&profiles_json, &active_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn device_details(state: tauri::State<'_, BusState>) -> Result<DeviceDetails, String> {
    let (app, bld, rate) = state
        .proxy()
        .await?
        .device_details()
        .await
        .map_err(|e| e.to_string())?;
    Ok(DeviceDetails {
        app_version: format_version(app),
        bootloader: format_version(bld),
        poll_rate_index: rate,
        poll_rate_hz: poll_hz(rate),
    })
}

#[tauri::command]
async fn set_poll_rate(state: tauri::State<'_, BusState>, hz: u32) -> Result<(), String> {
    state
        .proxy()
        .await?
        .set_poll_rate(hz)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn battery_status(state: tauri::State<'_, BusState>) -> Result<(u8, u8), String> {
    state
        .proxy()
        .await?
        .battery_status()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_win_lock(state: tauri::State<'_, BusState>) -> Result<bool, String> {
    state
        .proxy()
        .await?
        .get_win_lock()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_win_lock(state: tauri::State<'_, BusState>, locked: bool) -> Result<(), String> {
    state
        .proxy()
        .await?
        .set_win_lock(locked)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_sync_all(state: tauri::State<'_, BusState>) -> Result<bool, String> {
    state
        .proxy()
        .await?
        .get_sync_all()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_sync_all(state: tauri::State<'_, BusState>, enabled: bool) -> Result<(), String> {
    state
        .proxy()
        .await?
        .set_sync_all(enabled)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_dpi(state: tauri::State<'_, BusState>) -> Result<(u8, u16, u16), String> {
    state
        .proxy()
        .await?
        .get_dpi()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_dpi(
    state: tauri::State<'_, BusState>,
    stage: u8,
    x: u16,
    y: u16,
) -> Result<(), String> {
    state
        .proxy()
        .await?
        .set_dpi(stage, x, y)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_angle_snap(state: tauri::State<'_, BusState>) -> Result<bool, String> {
    state
        .proxy()
        .await?
        .get_angle_snap()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_angle_snap(state: tauri::State<'_, BusState>, enabled: bool) -> Result<(), String> {
    state
        .proxy()
        .await?
        .set_angle_snap(enabled)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn keymap(state: tauri::State<'_, BusState>) -> Result<String, String> {
    state
        .proxy()
        .await?
        .get_keymap()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_profiles(state: tauri::State<'_, BusState>) -> Result<Vec<Profile>, String> {
    let listed = state
        .proxy()
        .await?
        .list_profiles()
        .await
        .map_err(|e| e.to_string())?;
    Ok(listed
        .into_iter()
        .map(|(name, effect, brightness)| Profile {
            name,
            effect,
            brightness,
        })
        .collect())
}

#[tauri::command]
async fn save_profile(
    state: tauri::State<'_, BusState>,
    name: String,
    spec: String,
    brightness: u8,
) -> Result<String, String> {
    state
        .proxy()
        .await?
        .save_profile(&name, &spec, brightness)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_profile(state: tauri::State<'_, BusState>, name: String) -> Result<(), String> {
    state
        .proxy()
        .await?
        .delete_profile(&name)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn apply_profile(state: tauri::State<'_, BusState>, name: String) -> Result<String, String> {
    state
        .proxy()
        .await?
        .apply_profile(&name)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn import_ckb_profile(
    state: tauri::State<'_, BusState>,
    name: String,
    contents: String,
) -> Result<String, String> {
    state
        .proxy()
        .await?
        .import_ckb_profile(&name, &contents)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_profile_rules(state: tauri::State<'_, BusState>) -> Result<Vec<(String, String)>, String> {
    state
        .proxy()
        .await?
        .list_profile_rules()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_profile_app_match(
    state: tauri::State<'_, BusState>,
    name: String,
    pattern: String,
) -> Result<(), String> {
    state
        .proxy()
        .await?
        .set_profile_app_match(&name, &pattern)
        .await
        .map_err(|e| e.to_string())
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct StatePayload {
    effect: String,
    brightness_pct: u8,
    wheel_mode: String,
    win_lock: bool,
}

fn spawn_state_listener(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let Ok(conn) = connect_daemon_bus().await else {
                let _ = tauri::async_runtime::spawn_blocking(|| {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                })
                .await;
                continue;
            };
            let Ok(proxy) = zbus::Proxy::new(
                &conn,
                "org.ckb.Rust.Daemon",
                "/org/ckb/Rust/Daemon",
                "org.ckb.Rust.Daemon1",
            )
            .await
            else {
                let _ = tauri::async_runtime::spawn_blocking(|| {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                })
                .await;
                continue;
            };
            let Ok(mut stream) = proxy.receive_signal("StateChanged").await else {
                let _ = tauri::async_runtime::spawn_blocking(|| {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                })
                .await;
                continue;
            };
            while let Some(msg) = std::future::poll_fn(|cx| {
                zbus::export::futures_core::Stream::poll_next(std::pin::Pin::new(&mut stream), cx)
            })
            .await
            {
                if let Ok((effect, brightness_pct, wheel_mode, win_lock)) =
                    msg.body().deserialize::<(String, u8, String, bool)>()
                {
                    let _ = app.emit(
                        "daemon-state",
                        StatePayload {
                            effect,
                            brightness_pct,
                            wheel_mode,
                            win_lock,
                        },
                    );
                }
            }
            let _ = tauri::async_runtime::spawn_blocking(|| {
                std::thread::sleep(std::time::Duration::from_secs(1));
            })
            .await;
        }
    });
}

fn spawn_devices_listener(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let Ok(conn) = connect_daemon_bus().await else {
                let _ = tauri::async_runtime::spawn_blocking(|| {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                })
                .await;
                continue;
            };
            let Ok(proxy) = zbus::Proxy::new(
                &conn,
                "org.ckb.Rust.Daemon",
                "/org/ckb/Rust/Daemon",
                "org.ckb.Rust.Daemon1",
            )
            .await
            else {
                let _ = tauri::async_runtime::spawn_blocking(|| {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                })
                .await;
                continue;
            };
            let Ok(mut stream) = proxy.receive_signal("DevicesChanged").await else {
                let _ = tauri::async_runtime::spawn_blocking(|| {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                })
                .await;
                continue;
            };
            while std::future::poll_fn(|cx| {
                zbus::export::futures_core::Stream::poll_next(std::pin::Pin::new(&mut stream), cx)
            })
            .await
            .is_some()
            {
                let _ = app.emit("daemon-devices", ());
            }
            let _ = tauri::async_runtime::spawn_blocking(|| {
                std::thread::sleep(std::time::Duration::from_secs(1));
            })
            .await;
        }
    });
}

fn main() {
    let want_toggle = std::env::args().any(|a| a == "--toggle");
    let claimed_conn = tauri::async_runtime::block_on(async {
        let Ok(conn) = zbus::Connection::session().await else {
            return Some(None);
        };
        match conn
            .request_name_with_flags(
                GUI_BUS_NAME,
                zbus::fdo::RequestNameFlags::DoNotQueue.into(),
            )
            .await
        {
            Ok(zbus::fdo::RequestNameReply::PrimaryOwner) => Some(Some(conn)),
            Ok(_) | Err(zbus::Error::NameTaken) => {
                let method = if want_toggle { "Toggle" } else { "Show" };
                let _ = conn
                    .call_method(Some(GUI_BUS_NAME), GUI_BUS_PATH, Some(GUI_BUS_IFACE), method, &())
                    .await;
                None
            }
            Err(e) => {
                eprintln!("gui: D-Bus request_name failed: {e}");
                Some(None)
            }
        }
    });
    let Some(gui_conn) = claimed_conn else {
        // An existing instance was focused or toggled; exit cleanly.
        return;
    };

    tauri::Builder::default()
        .manage(BusState::default())
        .setup(move |app| {
            let handle = app.handle().clone();
            if let Some(conn) = gui_conn {
                let ctrl = GuiController {
                    app: handle.clone(),
                };
                let _ = tauri::async_runtime::block_on(
                    conn.object_server().at(GUI_BUS_PATH, ctrl),
                );
                app.manage(GuiBusGuard(Some(conn)));
            } else {
                app.manage(GuiBusGuard(None));
            }
            spawn_devices_listener(handle.clone());
            spawn_state_listener(handle);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            devices,
            active_device,
            set_active_device,
            set_effect,
            current_effect,
            set_brightness,
            current_brightness,
            set_brightness_percent,
            current_brightness_percent,
            device_details,
            set_poll_rate,
            battery_status,
            get_win_lock,
            set_win_lock,
            get_sync_all,
            set_sync_all,
            get_dpi,
            set_dpi,
            get_angle_snap,
            set_angle_snap,
            keymap,
            get_bindings,
            set_binding,
            clear_binding,
            set_wheel_mode,
            save_wheel_profiles,
            list_profiles,
            save_profile,
            delete_profile,
            apply_profile,
            import_ckb_profile,
            list_profile_rules,
            set_profile_app_match,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ckb GUI");
}
