//! D-Bus service exposing attached devices.
//!
//! Interface `org.ckb.Daemon1` on `/org/ckb/Daemon`, owned as `org.ckb.Daemon`.

use zbus::interface;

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
}

impl Manager {
    pub fn new(devices: Vec<DeviceInfo>) -> Self {
        Self { devices }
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
}
