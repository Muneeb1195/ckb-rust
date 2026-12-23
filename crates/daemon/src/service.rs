//! D-Bus service exposing attached devices and the effect engine.
//!
//! Interface `org.ckb.Daemon1` on `/org/ckb/Daemon`, owned as `org.ckb.Daemon`.

use zbus::interface;

use crate::engine::{EffectSpec, EngineHandle};

/// A device as seen over D-Bus.
#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub protocol: String,
    pub capabilities: String,
}

impl From<&ckb_devices::DeviceEntry> for DeviceInfo {
    fn from(e: &ckb_devices::DeviceEntry) -> Self {
        Self {
            id: format!("{:04x}:{:04x}", e.vid, e.pid),
            name: e.name.clone(),
            protocol: e.protocol.as_str().to_string(),
            capabilities: e
                .capabilities
                .iter()
                .map(|c| c.as_str())
                .collect::<Vec<_>>()
                .join(","),
        }
    }
}

/// Service state.
pub struct Manager {
    devices: Vec<DeviceInfo>,
    engine: Option<EngineHandle>,
}

impl Manager {
    pub fn new(devices: Vec<DeviceInfo>, engine: Option<EngineHandle>) -> Self {
        Self { devices, engine }
    }

    fn engine(&self) -> Result<&EngineHandle, zbus::fdo::Error> {
        self.engine.as_ref().ok_or_else(|| {
            zbus::fdo::Error::Failed("engine not running (start ckb-daemon with --engine)".into())
        })
    }
}

#[interface(name = "org.ckb.Daemon1")]
impl Manager {
    /// Attached supported devices, as (id, name, protocol, capabilities).
    async fn list_devices(&self) -> Vec<(String, String, String, String)> {
        self.devices
            .iter()
            .map(|d| {
                (
                    d.id.clone(),
                    d.name.clone(),
                    d.protocol.clone(),
                    d.capabilities.clone(),
                )
            })
            .collect()
    }

    /// Number of supported devices currently attached.
    async fn device_count(&self) -> u32 {
        self.devices.len() as u32
    }

    /// Set the running effect: off, rainbow, static:#rrggbb, breathing:#rrggbb.
    /// Returns the canonical effect name.
    async fn set_effect(&self, spec: String) -> Result<String, zbus::fdo::Error> {
        let parsed = EffectSpec::parse(&spec).ok_or_else(|| {
            zbus::fdo::Error::InvalidArgs(format!(
                "unknown effect spec '{spec}' (use off, rainbow, static:#rrggbb, breathing:#rrggbb)"
            ))
        })?;
        self.engine()?
            .set(parsed.clone())
            .map_err(zbus::fdo::Error::Failed)?;
        Ok(parsed.name())
    }

    /// Name of the effect currently applied.
    async fn current_effect(&self) -> String {
        self.engine
            .as_ref()
            .map(EngineHandle::current)
            .unwrap_or_default()
    }

    /// Set the hardware brightness level (0-3).
    async fn set_brightness(&self, level: u8) -> Result<(), zbus::fdo::Error> {
        if level > 3 {
            return Err(zbus::fdo::Error::InvalidArgs(format!(
                "brightness {level} out of range (0-3)"
            )));
        }
        self.engine()?
            .brightness(level)
            .map_err(zbus::fdo::Error::Failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_converts_to_dbus_info() {
        let entry = ckb_devices::find(0x1b1c, 0x1bc5).expect("K100 in table");
        let info = DeviceInfo::from(entry);
        assert_eq!(info.id, "1b1c:1bc5");
        assert_eq!(info.protocol, "bragi");
        assert!(info.capabilities.contains("per_key_rgb"));
    }

    #[test]
    fn manager_without_engine_reports_error() {
        let m = Manager::new(Vec::new(), None);
        assert!(m.engine().is_err());
    }
}
