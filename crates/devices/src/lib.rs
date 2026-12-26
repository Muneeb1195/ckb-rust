//! Device tables and protocol encodings.
//!
//! Device support is data: one entry per USB interface keyed by VID/PID,
//! declaring the protocol variant, LED count and capability flags. Protocol
//! modules translate high-level requests into wire packets.
//!
//! The table lives in `devices.toml` and is compiled into the binary.

use std::sync::OnceLock;

use serde::Deserialize;

pub mod keymap;
pub mod protocol;

/// Wire protocol family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    /// NXP protocol v2 - several wired keyboards and mice.
    Nxp,
    /// Legacy protocol - older keyboards.
    Legacy,
    /// Bragi - handle-based protocol used by the K100 and many newer
    /// wired/wireless devices and Slipstream receivers.
    Bragi,
}

impl Protocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Protocol::Nxp => "nxp",
            Protocol::Legacy => "legacy",
            Protocol::Bragi => "bragi",
        }
    }
}

/// What a device can do. Frontends only offer what is listed here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    PerKeyRgb,
    ZoneRgb,
    HardwareProfiles,
    PollingRate,
    Dpi,
    MediaKeys,
    Wheel,
    OnboardMacros,
    Battery,
}

impl Capability {
    pub fn as_str(self) -> &'static str {
        match self {
            Capability::PerKeyRgb => "per_key_rgb",
            Capability::ZoneRgb => "zone_rgb",
            Capability::HardwareProfiles => "hardware_profiles",
            Capability::PollingRate => "polling_rate",
            Capability::Dpi => "dpi",
            Capability::MediaKeys => "media_keys",
            Capability::Wheel => "wheel",
            Capability::OnboardMacros => "onboard_macros",
            Capability::Battery => "battery",
        }
    }
}

/// A single supported device interface.
#[derive(Debug, Clone, Deserialize)]
pub struct DeviceEntry {
    pub name: String,
    pub vid: u16,
    pub pid: u16,
    pub protocol: Protocol,
    /// Number of addressable LEDs (0 when unknown or not applicable).
    #[serde(default)]
    pub leds: u32,
    /// Optional compiled-in keymap name (e.g. `"k100"`).
    #[serde(default)]
    pub keymap: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<Capability>,
}

impl DeviceEntry {
    pub fn has(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }
}

#[derive(Deserialize)]
struct DeviceTable {
    device: Vec<DeviceEntry>,
}

/// Hand-curated entries (override generated ones by vid/pid).
const HAND_TABLE: &str = include_str!("../devices.toml");
/// Full device list ported from ckb-next by tools/port_devices.py.
const GENERATED_TABLE: &str = include_str!("../devices_generated.toml");

fn parse_table(src: &str) -> Vec<DeviceEntry> {
    let parsed: DeviceTable = toml::from_str(src).expect("device table is valid TOML");
    parsed.device
}

fn table() -> &'static [DeviceEntry] {
    static PARSED: OnceLock<Vec<DeviceEntry>> = OnceLock::new();
    PARSED
        .get_or_init(|| {
            let mut entries = parse_table(GENERATED_TABLE);
            for hand in parse_table(HAND_TABLE) {
                if let Some(existing) = entries
                    .iter_mut()
                    .find(|e| e.vid == hand.vid && e.pid == hand.pid)
                {
                    *existing = hand;
                } else {
                    entries.push(hand);
                }
            }
            entries
        })
        .as_slice()
}

/// All known device interfaces.
pub fn devices() -> &'static [DeviceEntry] {
    table()
}

/// Look up a device interface by USB vendor/product id.
pub fn find(vid: u16, pid: u16) -> Option<&'static DeviceEntry> {
    table().iter().find(|d| d.vid == vid && d.pid == pid)
}

/// Look up the compiled-in keymap for a device by USB vendor/product id.
pub fn keymap_for(vid: u16, pid: u16) -> Option<&'static keymap::Keymap> {
    let entry = find(vid, pid)?;
    if let Some(name) = entry.keymap.as_deref() {
        return keymap::Keymap::by_name(name);
    }
    if entry.has(Capability::Dpi) {
        return keymap::Keymap::by_name("mouse");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn k100_variant_is_bragi() {
        let d = find(0x1b1c, 0x1bc5).expect("K100 variant is in the table");
        assert_eq!(d.protocol, Protocol::Bragi);
        assert_eq!(d.leds, 193);
        assert!(d.has(Capability::PerKeyRgb));
    }

    #[test]
    fn table_parses_and_has_no_duplicate_ids() {
        let mut seen = std::collections::HashSet::new();
        for d in devices() {
            assert!(
                seen.insert((d.vid, d.pid)),
                "duplicate {:04x}:{:04x}",
                d.vid,
                d.pid
            );
        }
    }
}
