//! ckb GUI: an on-demand Tauri frontend for the ckb daemon.
//!
//! It talks to `org.ckb.Daemon` over D-Bus, exactly like the CLI. The window
//! only exists while the user has it open.

use serde::Serialize;
use zbus::proxy;

#[proxy(
    interface = "org.ckb.Daemon1",
    default_service = "org.ckb.Daemon",
    default_path = "/org/ckb/Daemon"
)]
trait Daemon {
    async fn list_devices(&self) -> zbus::Result<Vec<(String, String, String, String)>>;
    async fn set_effect(&self, spec: &str) -> zbus::Result<String>;
    async fn current_effect(&self) -> zbus::Result<String>;
    async fn set_brightness(&self, level: u8) -> zbus::Result<()>;
}

async fn connect() -> Result<zbus::Connection, String> {
    zbus::Connection::session()
        .await
        .map_err(|e| format!("session bus: {e}"))
}

#[derive(Serialize)]
struct Device {
    id: String,
    name: String,
    protocol: String,
    capabilities: Vec<String>,
}

#[tauri::command]
async fn devices() -> Result<Vec<Device>, String> {
    let conn = connect().await?;
    let proxy = DaemonProxy::new(&conn).await.map_err(|e| e.to_string())?;
    let listed = proxy.list_devices().await.map_err(|e| e.to_string())?;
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
async fn set_effect(spec: String) -> Result<String, String> {
    let conn = connect().await?;
    let proxy = DaemonProxy::new(&conn).await.map_err(|e| e.to_string())?;
    proxy.set_effect(&spec).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn current_effect() -> Result<String, String> {
    let conn = connect().await?;
    let proxy = DaemonProxy::new(&conn).await.map_err(|e| e.to_string())?;
    proxy.current_effect().await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_brightness(level: u8) -> Result<(), String> {
    let conn = connect().await?;
    let proxy = DaemonProxy::new(&conn).await.map_err(|e| e.to_string())?;
    proxy.set_brightness(level).await.map_err(|e| e.to_string())
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            devices,
            set_effect,
            current_effect,
            set_brightness
        ])
        .run(tauri::generate_context!())
        .expect("error while running ckb GUI");
}
