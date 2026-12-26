//! Physical keymap layouts and LED index mappings.
//!
//! Each device entry can reference a named keymap (e.g. `"k100"`), loaded from
//! `crates/devices/keymaps/<name>.toml`. Keymaps drive 2D spatial effects,
//! per-key reactive lighting, scoped layer masks, and the GUI keyboard canvas.

use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// A single key or addressable LED zone on a device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyDef {
    /// Canonical key name matching ckb-next (`"esc"`, `"w"`, `"g1"`, `"topbar1"`, ...).
    pub id: String,
    /// Short display label for the UI (`"Esc"`, `"W"`, `"G1"`, `""` for lightbars).
    pub label: String,
    /// 0-indexed LED position in the device's lighting frame.
    pub led: u16,
    /// Position and size in standard 1u key units.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Logical zone (`"main"`, `"wasd"`, `"modifiers"`, `"function"`, `"nav"`,
    /// `"arrows"`, `"numpad"`, `"macro"`, `"media"`, `"wheel"`, `"edge"`, `"logo"`).
    pub zone: String,
    /// Optional Linux `input-event-codes.h` `KEY_*` code for per-key reactive effects.
    #[serde(default)]
    pub evdev: Option<u16>,
}

fn default_evdev_table() -> [Option<u16>; 256] {
    [None; 256]
}

/// Complete physical layout and LED map for a device family.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Keymap {
    pub name: String,
    pub width: f32,
    pub height: f32,
    pub leds: usize,
    pub keys: Vec<KeyDef>,
    #[serde(skip, default = "default_evdev_table")]
    evdev_to_led: [Option<u16>; 256],
    #[serde(skip)]
    id_to_led: HashMap<String, usize>,
}

const K100_TOML: &str = include_str!("../keymaps/k100.toml");
const MOUSE_TOML: &str = include_str!("../keymaps/mouse_standard.toml");

fn derive_keymap(name: &str, leds: usize, keep: impl Fn(&KeyDef) -> bool) -> Keymap {
    let base = Keymap::by_name("k100").expect("k100 keymap exists");
    let mut keys: Vec<KeyDef> = base
        .keys
        .iter()
        .filter(|k| usize::from(k.led) < leds && keep(k))
        .cloned()
        .collect();
    let min_x = keys.iter().map(|k| k.x).fold(f32::INFINITY, f32::min);
    let min_y = keys.iter().map(|k| k.y).fold(f32::INFINITY, f32::min);
    let (mut max_x, mut max_y) = (0.0f32, 0.0f32);
    for k in &mut keys {
        k.x -= min_x;
        k.y -= min_y;
        max_x = max_x.max(k.x + k.w);
        max_y = max_y.max(k.y + k.h);
    }
    let mut km = Keymap {
        name: name.to_string(),
        width: max_x.max(1.0),
        height: max_y.max(1.0),
        leds,
        keys,
        evdev_to_led: default_evdev_table(),
        id_to_led: HashMap::new(),
    };
    km.build_index();
    km
}

impl Keymap {
    /// Populate O(1) lookup tables for key IDs and Linux evdev codes.
    pub fn build_index(&mut self) {
        self.evdev_to_led = default_evdev_table();
        self.id_to_led.clear();
        self.id_to_led.reserve(self.keys.len());
        for key in &self.keys {
            let led = usize::from(key.led);
            if led >= self.leds {
                continue;
            }
            self.id_to_led.entry(key.id.to_ascii_lowercase()).or_insert(led);
            if let Some(code) = key.evdev {
                let idx = usize::from(code);
                if idx < self.evdev_to_led.len() && self.evdev_to_led[idx].is_none() {
                    self.evdev_to_led[idx] = Some(key.led);
                }
            }
        }
    }

    /// Look up a compiled-in keymap by name.
    pub fn by_name(name: &str) -> Option<&'static Keymap> {
        match name {
            "k100" => {
                static K100: OnceLock<Keymap> = OnceLock::new();
                Some(K100.get_or_init(|| {
                    let mut km: Keymap =
                        toml::from_str(K100_TOML).expect("k100.toml is a valid keymap");
                    km.build_index();
                    km
                }))
            }
            "k100_iso" => {
                static K100_ISO: OnceLock<Keymap> = OnceLock::new();
                Some(K100_ISO.get_or_init(|| {
                    let mut km = Keymap::by_name("k100")
                        .expect("k100 keymap exists")
                        .clone();
                    km.name = "k100_iso".to_string();
                    if let Some(lshift) = km.keys.iter_mut().find(|k| k.id == "lshift") {
                        let iso_x = lshift.x + 1.3;
                        let iso_y = lshift.y;
                        let iso_h = lshift.h;
                        lshift.w = 1.25;
                        km.keys.push(KeyDef {
                            id: "bslash_iso".into(),
                            label: "\\".into(),
                            led: 100,
                            x: iso_x,
                            y: iso_y,
                            w: 1.0,
                            h: iso_h,
                            zone: "main".into(),
                            evdev: Some(86),
                        });
                    }
                    km.build_index();
                    km
                }))
            }
            "mouse" => {
                static MOUSE: OnceLock<Keymap> = OnceLock::new();
                Some(MOUSE.get_or_init(|| {
                    let mut km: Keymap =
                        toml::from_str(MOUSE_TOML).expect("mouse_standard.toml is valid");
                    km.build_index();
                    km
                }))
            }
            "k70_pro" => {
                static K70_PRO: OnceLock<Keymap> = OnceLock::new();
                Some(K70_PRO.get_or_init(|| {
                    derive_keymap("k70_pro", 193, |k| {
                        !matches!(k.zone.as_str(), "macro" | "wheel" | "edge")
                    })
                }))
            }
            "k70_tkl" => {
                static K70_TKL: OnceLock<Keymap> = OnceLock::new();
                Some(K70_TKL.get_or_init(|| {
                    derive_keymap("k70_tkl", 193, |k| {
                        !matches!(k.zone.as_str(), "macro" | "wheel" | "edge" | "numpad")
                    })
                }))
            }
            "k65_mini" => {
                static K65_MINI: OnceLock<Keymap> = OnceLock::new();
                Some(K65_MINI.get_or_init(|| {
                    derive_keymap("k65_mini", 123, |k| {
                        matches!(k.zone.as_str(), "main" | "wasd" | "modifiers") || k.id == "esc"
                    })
                }))
            }
            _ => None,
        }
    }

    /// Normalized `(x, y)` center positions in `0.0..=1.0`, indexed by LED.
    pub fn led_positions(&self) -> Vec<Option<(f32, f32)>> {
        let mut out = vec![None; self.leds];
        let w = self.width.max(1.0);
        let h = self.height.max(1.0);
        for key in &self.keys {
            let idx = usize::from(key.led);
            if idx < self.leds {
                let cx = ((key.x + key.w * 0.5) / w).clamp(0.0, 1.0);
                let cy = ((key.y + key.h * 0.5) / h).clamp(0.0, 1.0);
                out[idx] = Some((cx, cy));
            }
        }
        out
    }

    /// Case-insensitive lookup of LED index by canonical key ID.
    pub fn led_for_key(&self, id: &str) -> Option<usize> {
        if !self.id_to_led.is_empty() {
            if let Some(&led) = self.id_to_led.get(id) {
                return Some(led);
            }
            if id.bytes().any(|b| b.is_ascii_uppercase()) {
                return self.id_to_led.get(&id.to_ascii_lowercase()).copied();
            }
            return None;
        }
        self.keys
            .iter()
            .find(|k| k.id.eq_ignore_ascii_case(id))
            .map(|k| usize::from(k.led))
            .filter(|&i| i < self.leds)
    }

    /// Lookup of LED index by Linux evdev `KEY_*` code.
    pub fn led_for_evdev(&self, code: u16) -> Option<usize> {
        if !self.id_to_led.is_empty() {
            let idx = usize::from(code);
            if idx < self.evdev_to_led.len() {
                return self.evdev_to_led[idx].map(usize::from);
            }
        }
        self.keys
            .iter()
            .find(|k| k.evdev == Some(code))
            .map(|k| usize::from(k.led))
            .filter(|&i| i < self.leds)
    }

    /// Resolve a list of tokens (`"w"`, `"@wasd"`, `"@edge"`, `"all"`) into
    /// sorted, deduplicated LED indices within `0..self.leds`.
    pub fn resolve_mask(&self, tokens: &[String]) -> Vec<usize> {
        let mut indices = BTreeSet::new();
        for raw in tokens {
            let tok = raw.trim().to_ascii_lowercase();
            if tok.is_empty() {
                continue;
            }
            if tok == "all" || tok == "@all" {
                indices.extend(self.keys.iter().map(|k| usize::from(k.led)));
            } else if let Some(zone) = tok.strip_prefix('@') {
                for key in &self.keys {
                    if key.zone.eq_ignore_ascii_case(zone) {
                        indices.insert(usize::from(key.led));
                    }
                }
            } else if let Some(led) = self.led_for_key(&tok) {
                indices.insert(led);
            }
        }
        indices.into_iter().filter(|&i| i < self.leds).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn k100_keymap_is_valid_and_unique() {
        let km = Keymap::by_name("k100").expect("k100 keymap exists");
        assert_eq!(km.leds, 193);
        let mut ids = HashSet::new();
        let mut leds = HashSet::new();
        for k in &km.keys {
            assert!(
                ids.insert(k.id.as_str()),
                "duplicate key id '{}'",
                k.id
            );
            assert!(
                usize::from(k.led) < km.leds,
                "key '{}' led {} out of bounds ({})",
                k.id,
                k.led,
                km.leds
            );
            assert!(
                leds.insert(k.led),
                "duplicate led {} on key '{}'",
                k.led,
                k.id
            );
            assert!(k.x >= 0.0 && k.y >= 0.0 && k.w > 0.0 && k.h > 0.0);
            assert!(
                k.x + k.w <= km.width + 0.01 && k.y + k.h <= km.height + 0.01,
                "key '{}' ({}, {}, {}, {}) exceeds bounds ({} x {})",
                k.id,
                k.x,
                k.y,
                k.w,
                k.h,
                km.width,
                km.height
            );
        }
    }

    #[test]
    fn k100_lookup_and_zone_masks() {
        let km = Keymap::by_name("k100").unwrap();
        assert_eq!(km.led_for_key("W"), Some(26));
        assert_eq!(km.led_for_key("lock"), Some(114));
        assert_eq!(km.led_for_evdev(17), Some(26)); // KEY_W
        assert_eq!(
            km.resolve_mask(&["@wasd".to_string()]),
            vec![4, 7, 22, 26]
        );
        assert_eq!(
            km.resolve_mask(&["w".into(), "W".into(), "a".into()]),
            vec![4, 26]
        );
        let pos = km.led_positions();
        assert_eq!(pos.len(), 193);
        let (wx, _) = pos[26].expect("W has position");
        let (ex, _) = pos[88].expect("numenter has position");
        assert!(wx < ex, "W must sit left of numpad enter");
    }

    #[test]
    fn indexed_lookup_matches_linear_scan() {
        let km = Keymap::by_name("k100").unwrap();
        assert!(!km.id_to_led.is_empty());
        for k in &km.keys {
            assert_eq!(km.led_for_key(&k.id), Some(usize::from(k.led)));
            assert_eq!(
                km.led_for_key(&k.id.to_ascii_uppercase()),
                Some(usize::from(k.led))
            );
            if let Some(code) = k.evdev {
                assert_eq!(km.led_for_evdev(code), Some(usize::from(k.led)));
            }
        }
        assert_eq!(km.led_for_key("does-not-exist"), None);
        assert_eq!(km.led_for_evdev(255), None);
    }

    #[test]
    fn device_table_links_k100_keymap() {
        let km = crate::keymap_for(0x1b1c, 0x1bc5).expect("K100 has keymap");
        assert_eq!(km.name, "k100");
        assert!(crate::keymap_for(0x1b1c, 0x1b7c).is_some());
        assert!(crate::keymap_for(0x1b1c, 0x1b7d).is_some());
    }

    #[test]
    fn derived_bragi_keymaps_are_valid() {
        for (name, expected_leds) in [("k70_pro", 193), ("k70_tkl", 193), ("k65_mini", 123)] {
            let km = Keymap::by_name(name).expect("derived keymap exists");
            assert_eq!(km.leds, expected_leds);
            assert!(!km.keys.is_empty());
            for k in &km.keys {
                assert!(usize::from(k.led) < expected_leds);
                assert!(k.x >= -0.01 && k.y >= -0.01);
                assert!(k.x + k.w <= km.width + 0.01);
                assert!(k.y + k.h <= km.height + 0.01);
            }
        }
    }

    #[test]
    fn mouse_and_iso_keymaps_are_valid() {
        let mouse = Keymap::by_name("mouse").expect("mouse keymap exists");
        assert!(mouse.keys.len() >= 10);
        for k in &mouse.keys {
            assert!(usize::from(k.led) < mouse.leds);
        }
        let iso = Keymap::by_name("k100_iso").expect("k100_iso keymap exists");
        assert!(iso.keys.iter().any(|k| k.id == "bslash_iso"));
    }
}
