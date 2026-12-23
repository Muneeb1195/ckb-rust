//! Async D-Bus client for `org.ckb.Rust.Daemon1` and live signal subscription.

use std::future::poll_fn;
use std::pin::Pin;

use zbus::proxy;

use crate::model::{
    Action, BindingsConfig, DaemonSnapshot, DeviceDto, ProfileDto, StateChangedEvent, WheelProfile,
};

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
    async fn set_brightness_percent(&self, pct: u8) -> zbus::Result<()>;
    async fn current_brightness_percent(&self) -> zbus::Result<u8>;
    async fn device_details(&self) -> zbus::Result<(u32, u32, u8)>;
    async fn set_poll_rate(&self, hz: u32) -> zbus::Result<()>;
    async fn battery_status(&self) -> zbus::Result<(u8, u8)>;
    async fn get_win_lock(&self) -> zbus::Result<bool>;
    async fn set_win_lock(&self, locked: bool) -> zbus::Result<()>;
    async fn get_bindings(&self) -> zbus::Result<String>;
    async fn set_binding(&self, key_id: &str, action_json: &str) -> zbus::Result<()>;
    async fn clear_binding(&self, key_id: &str) -> zbus::Result<()>;
    async fn set_wheel_mode(&self, mode: &str) -> zbus::Result<()>;
    async fn save_wheel_profiles(&self, profiles_json: &str, active_id: &str) -> zbus::Result<()>;
    async fn list_profiles(&self) -> zbus::Result<Vec<(String, String, u8)>>;
    async fn save_profile(&self, name: &str, spec: &str, brightness: u8) -> zbus::Result<String>;
    async fn delete_profile(&self, name: &str) -> zbus::Result<()>;
    async fn apply_profile(&self, name: &str) -> zbus::Result<String>;
    async fn import_ckb_profile(&self, name: &str, contents: &str) -> zbus::Result<String>;
}

async fn connect() -> Result<(zbus::Connection, DaemonProxy<'static>), String> {
    let conn = zbus::Connection::session()
        .await
        .map_err(|e| format!("D-Bus session error: {e}"))?;
    let proxy = DaemonProxy::builder(&conn)
        .build()
        .await
        .map_err(|e| format!("Daemon proxy error: {e}"))?;
    Ok((conn, proxy))
}

pub async fn load_snapshot() -> Result<DaemonSnapshot, String> {
    let (_conn, p) = connect().await?;
    let devices = p
        .list_devices()
        .await
        .map_err(|e| format!("daemon unavailable: {e}"))?
        .into_iter()
        .map(|(id, name, protocol, capabilities)| DeviceDto {
            id,
            name,
            protocol,
            capabilities,
        })
        .collect();
    let active_device = p.active_device().await.unwrap_or_default();
    let effect = p.current_effect().await.unwrap_or_else(|_| "off".into());
    let brightness_pct = p.current_brightness_percent().await.unwrap_or(100);
    let (app_ver, bld_ver, poll_idx) = p.device_details().await.unwrap_or((0, 0, 0));
    let battery = p.battery_status().await.unwrap_or((0, 0));
    let win_lock = p.get_win_lock().await.unwrap_or(false);
    let bindings = p
        .get_bindings()
        .await
        .ok()
        .and_then(|s| serde_json::from_str::<BindingsConfig>(&s).ok())
        .unwrap_or_default();
    let profiles = p
        .list_profiles()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|(name, effect, brightness)| ProfileDto {
            name,
            effect,
            brightness,
        })
        .collect();

    Ok(DaemonSnapshot {
        devices,
        active_device,
        effect,
        brightness_pct,
        app_ver,
        bld_ver,
        poll_idx,
        battery,
        win_lock,
        bindings,
        profiles,
    })
}

pub async fn set_effect(spec: String) -> Result<String, String> {
    let (_conn, p) = connect().await?;
    p.set_effect(&spec).await.map_err(|e| e.to_string())
}

pub async fn set_brightness_percent(pct: u8) -> Result<u8, String> {
    let (_conn, p) = connect().await?;
    p.set_brightness_percent(pct)
        .await
        .map_err(|e| e.to_string())?;
    Ok(pct)
}

pub async fn set_win_lock(locked: bool) -> Result<bool, String> {
    let (_conn, p) = connect().await?;
    p.set_win_lock(locked).await.map_err(|e| e.to_string())?;
    Ok(locked)
}

pub async fn set_poll_rate(hz: u32) -> Result<u32, String> {
    let (_conn, p) = connect().await?;
    p.set_poll_rate(hz).await.map_err(|e| e.to_string())?;
    Ok(hz)
}

pub async fn set_active_device(id: String) -> Result<String, String> {
    let (_conn, p) = connect().await?;
    p.set_active_device(&id).await.map_err(|e| e.to_string())
}

pub async fn set_binding(key_id: String, action: Action) -> Result<(String, Action), String> {
    let (_conn, p) = connect().await?;
    if action == Action::Default {
        p.clear_binding(&key_id).await.map_err(|e| e.to_string())?;
    } else {
        let json = serde_json::to_string(&action).map_err(|e| e.to_string())?;
        p.set_binding(&key_id, &json)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok((key_id, action))
}

pub async fn set_wheel_mode(id: String) -> Result<String, String> {
    let (_conn, p) = connect().await?;
    p.set_wheel_mode(&id).await.map_err(|e| e.to_string())?;
    Ok(id)
}

pub async fn save_wheel_profiles(
    profiles: Vec<WheelProfile>,
    active_id: String,
) -> Result<(Vec<WheelProfile>, String), String> {
    let (_conn, p) = connect().await?;
    let json = serde_json::to_string(&profiles).map_err(|e| e.to_string())?;
    p.save_wheel_profiles(&json, &active_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok((profiles, active_id))
}

pub async fn save_profile(name: String, spec: String, brightness: u8) -> Result<Vec<ProfileDto>, String> {
    let (_conn, p) = connect().await?;
    p.save_profile(&name, &spec, brightness)
        .await
        .map_err(|e| e.to_string())?;
    p.list_profiles()
        .await
        .map(|list| {
            list.into_iter()
                .map(|(name, effect, brightness)| ProfileDto {
                    name,
                    effect,
                    brightness,
                })
                .collect()
        })
        .map_err(|e| e.to_string())
}

pub async fn delete_profile(name: String) -> Result<Vec<ProfileDto>, String> {
    let (_conn, p) = connect().await?;
    p.delete_profile(&name).await.map_err(|e| e.to_string())?;
    p.list_profiles()
        .await
        .map(|list| {
            list.into_iter()
                .map(|(name, effect, brightness)| ProfileDto {
                    name,
                    effect,
                    brightness,
                })
                .collect()
        })
        .map_err(|e| e.to_string())
}

pub async fn apply_profile(name: String) -> Result<DaemonSnapshot, String> {
    let (_conn, p) = connect().await?;
    p.apply_profile(&name).await.map_err(|e| e.to_string())?;
    load_snapshot().await
}

pub async fn import_ckb_dialog() -> Result<Option<(String, String)>, String> {
    let file = rfd::AsyncFileDialog::new()
        .add_filter("ckb-next profile", &["ckb", "txt", "ini"])
        .pick_file()
        .await;
    let Some(handle) = file else {
        return Ok(None);
    };
    let name = handle
        .path()
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported")
        .to_string();
    let contents = std::fs::read_to_string(handle.path())
        .map_err(|e| format!("cannot read file: {e}"))?;
    Ok(Some((name, contents)))
}

pub async fn import_ckb_profile(name: String, contents: String) -> Result<Vec<ProfileDto>, String> {
    let (_conn, p) = connect().await?;
    p.import_ckb_profile(&name, &contents)
        .await
        .map_err(|e| e.to_string())?;
    p.list_profiles()
        .await
        .map(|list| {
            list.into_iter()
                .map(|(name, effect, brightness)| ProfileDto {
                    name,
                    effect,
                    brightness,
                })
                .collect()
        })
        .map_err(|e| e.to_string())
}

/// Live `StateChanged` signal subscription using `iced::Subscription::run`.
pub fn state_changed_subscription() -> iced::Subscription<StateChangedEvent> {
    iced::Subscription::run(|| {
        iced::stream::channel(16, |mut output: iced::futures::channel::mpsc::Sender<StateChangedEvent>| async move {
            use iced::futures::SinkExt;
            loop {
                let Ok(conn) = zbus::Connection::session().await else {
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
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
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    continue;
                };
                let Ok(mut stream) = proxy.receive_signal("StateChanged").await else {
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    continue;
                };
                while let Some(msg) = poll_fn(|cx| {
                    zbus::export::futures_core::Stream::poll_next(Pin::new(&mut stream), cx)
                })
                .await
                {
                    if let Ok((effect, brightness_pct, wheel_mode, win_lock)) =
                        msg.body().deserialize::<(String, u8, String, bool)>()
                    {
                        let _ = output
                            .send(StateChangedEvent {
                                effect,
                                brightness_pct,
                                wheel_mode,
                                win_lock,
                            })
                            .await;
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
        })
    })
}
