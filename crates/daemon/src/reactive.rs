//! Reactive lighting sources: key presses (evdev), CPU temperature (hwmon)
//! and CPU load (`/proc/stat`).
//!
//! The key watcher is started lazily the first time a reactive effect is
//! created and only reads the keyboard's evdev node (it never grabs it), so
//! typing keeps reaching the kernel normally.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

struct Watcher {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

/// Shared key-press state for reactive effects.
pub struct ReactiveState {
    last_key: Mutex<Option<Instant>>,
    key_times: Mutex<HashMap<u16, Instant>>,
    watcher: Mutex<Option<Watcher>>,
}

impl Default for ReactiveState {
    fn default() -> Self {
        Self::new()
    }
}

impl ReactiveState {
    pub fn new() -> Self {
        Self {
            last_key: Mutex::new(None),
            key_times: Mutex::new(HashMap::new()),
            watcher: Mutex::new(None),
        }
    }

    /// Record a key press now (without a specific key code).
    pub fn note_key(&self) {
        if let Ok(mut last) = self.last_key.lock() {
            *last = Some(Instant::now());
        }
    }

    /// Record a specific evdev key press now.
    pub fn note_key_code(&self, code: u16) {
        let now = Instant::now();
        if let Ok(mut last) = self.last_key.lock() {
            *last = Some(now);
        }
        if let Ok(mut keys) = self.key_times.lock() {
            keys.insert(code, now);
        }
    }

    /// All evdev key codes pressed within `max_age` and their elapsed time.
    /// Expired entries are pruned so the map stays small.
    pub fn active_keys(&self, max_age: Duration) -> Vec<(u16, Duration)> {
        let Ok(mut keys) = self.key_times.lock() else {
            return Vec::new();
        };
        let now = Instant::now();
        keys.retain(|_, at| now.saturating_duration_since(*at) < max_age);
        keys.iter()
            .map(|(&code, &at)| (code, now.saturating_duration_since(at)))
            .collect()
    }

    /// Time since the last key press, if one was seen.
    pub fn since_last_key(&self) -> Option<Duration> {
        self.last_key
            .lock()
            .ok()
            .and_then(|last| *last)
            .map(|t| t.elapsed())
    }

    /// Start the evdev reader if it is not running yet.
    pub fn ensure_key_watcher(self: &Arc<Self>) {
        let Ok(mut slot) = self.watcher.lock() else {
            return;
        };
        if slot.is_some() {
            return;
        }
        let Some(path) = find_keyboard_event() else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let weak = Arc::downgrade(self);
        let handle = thread::spawn(move || {
            let Ok(mut file) = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&path)
            else {
                return;
            };
            let mut buf = [0u8; 24];
            while !stop_thread.load(Ordering::Relaxed) {
                match file.read(&mut buf) {
                    Ok(0) => thread::sleep(Duration::from_millis(20)),
                    Ok(n) if n >= 24 => {
                        if let Some(code) = is_key_press(&buf) {
                            if let Some(state) = weak.upgrade() {
                                state.note_key_code(code);
                            }
                        }
                    }
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(4));
                    }
                    Err(_) => thread::sleep(Duration::from_millis(50)),
                }
            }
        });
        *slot = Some(Watcher {
            stop,
            handle: Some(handle),
        });
    }
}

impl Drop for ReactiveState {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.watcher.lock() {
            if let Some(mut watcher) = slot.take() {
                watcher.stop.store(true, Ordering::Relaxed);
                if let Some(handle) = watcher.handle.take() {
                    let _ = handle.join();
                }
            }
        }
    }
}

/// Find the keyboard's evdev event node. Prefers Corsair devices, then any
/// non-virtual device whose name mentions a keyboard.
pub fn find_keyboard_event() -> Option<std::path::PathBuf> {
    find_keyboard_event_inner(false)
}

/// Find a physical Corsair keyboard's evdev event node, never falling back to
/// non-Corsair or virtual keyboards (such as our own uinput device).
pub fn find_corsair_keyboard_event() -> Option<std::path::PathBuf> {
    find_keyboard_event_inner(true)
}

fn find_keyboard_event_inner(corsair_only: bool) -> Option<std::path::PathBuf> {
    let mut entries: Vec<(u32, std::path::PathBuf)> = Vec::new();
    for entry in fs::read_dir("/sys/class/input").ok()?.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Some(num) = name.strip_prefix("event") else {
            continue;
        };
        if let Ok(num) = num.parse::<u32>() {
            entries.push((num, entry.path()));
        }
    }
    entries.sort_by_key(|(n, _)| *n);
    let mut fallback = None;
    for (_, sys) in entries {
        let device_name = fs::read_to_string(sys.join("device/name"))
            .unwrap_or_default()
            .to_lowercase();
        if device_name.contains("ckb-rust") || device_name.contains("virtual") {
            continue;
        }
        let node = std::path::PathBuf::from(format!(
            "/dev/input/{}",
            sys.file_name().unwrap_or_default().to_string_lossy()
        ));
        if device_name.contains("corsair") && device_name.contains("keyboard") {
            return Some(node);
        }
        if !corsair_only && fallback.is_none() && device_name.contains("keyboard") {
            fallback = Some(node);
        }
    }
    fallback
}

/// Decode one `struct input_event` (24 bytes on 64-bit Linux) and return
/// the evdev key code when it is a key press (not release or repeat).
pub fn is_key_press(buf: &[u8]) -> Option<u16> {
    if buf.len() < 24 {
        return None;
    }
    let kind = u16::from_ne_bytes([buf[16], buf[17]]);
    let code = u16::from_ne_bytes([buf[18], buf[19]]);
    let value = i32::from_ne_bytes([buf[20], buf[21], buf[22], buf[23]]);
    if kind == 1 && value == 1 {
        Some(code)
    } else {
        None
    }
}

/// Read the CPU package temperature in degrees Celsius from hwmon.
pub fn cpu_temp_c() -> Option<f32> {
    let entries = fs::read_dir("/sys/class/hwmon").ok()?;
    let mut best: Option<(u8, f32)> = None;
    for entry in entries.flatten() {
        let dir = entry.path();
        let name = fs::read_to_string(dir.join("name"))
            .unwrap_or_default()
            .to_lowercase();
        let score = if ["k10temp", "coretemp", "zenpower", "cpu_thermal"]
            .iter()
            .any(|m| name.contains(m))
        {
            3
        } else if name.contains("acpitz") {
            1
        } else {
            0
        };
        if score == 0 {
            continue;
        }
        let mut temp: Option<f32> = None;
        if let Ok(files) = fs::read_dir(&dir) {
            for file in files.flatten() {
                let fname = file.file_name();
                let fname = fname.to_string_lossy();
                if !fname.starts_with("temp") || !fname.ends_with("_input") {
                    continue;
                }
                let Ok(raw) = fs::read_to_string(file.path()) else {
                    continue;
                };
                let Ok(milli) = raw.trim().parse::<i32>() else {
                    continue;
                };
                let c = milli as f32 / 1000.0;
                if (5.0..=125.0).contains(&c) && temp.is_none_or(|t| c > t) {
                    temp = Some(c);
                }
            }
        }
        if let Some(t) = temp {
            if best.is_none_or(|(s, _)| score > s) {
                best = Some((score, t));
            }
        }
    }
    best.map(|(_, t)| t)
}

/// Parse the aggregate `cpu` line of `/proc/stat` into `(idle, total)` jiffies.
pub fn parse_proc_stat(line: &str) -> Option<(u64, u64)> {
    let mut fields = line.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    let values: Vec<u64> = fields.filter_map(|v| v.parse().ok()).collect();
    if values.len() < 4 {
        return None;
    }
    let total: u64 = values.iter().sum();
    let idle = values[3] + values.get(4).copied().unwrap_or(0);
    Some((idle, total))
}

fn read_proc_stat() -> Option<(u64, u64)> {
    let text = fs::read_to_string("/proc/stat").ok()?;
    parse_proc_stat(text.lines().next()?)
}

/// Tracks CPU utilisation between samples.
pub struct LoadSampler {
    prev: Option<(u64, u64)>,
}

impl Default for LoadSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl LoadSampler {
    pub fn new() -> Self {
        Self { prev: None }
    }

    /// CPU usage in 0.0..=1.0. The first call returns 0.0 and takes a sample.
    pub fn sample(&mut self) -> f32 {
        let Some((idle, total)) = read_proc_stat() else {
            return 0.0;
        };
        let usage = match self.prev {
            Some((prev_idle, prev_total)) if total > prev_total => {
                let d_idle = idle.saturating_sub(prev_idle) as f32;
                let d_total = (total - prev_total) as f32;
                ((d_total - d_idle) / d_total).clamp(0.0, 1.0)
            }
            _ => 0.0,
        };
        self.prev = Some((idle, total));
        usage
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_key_tracks_elapsed_time() {
        let state = ReactiveState::new();
        assert!(state.since_last_key().is_none());
        state.note_key();
        assert!(state.since_last_key().unwrap() < Duration::from_secs(1));
    }

    #[test]
    fn key_press_decoding() {
        let mut ev = [0u8; 24];
        ev[16..18].copy_from_slice(&1u16.to_ne_bytes());
        ev[18..20].copy_from_slice(&17u16.to_ne_bytes()); // KEY_W
        ev[20..24].copy_from_slice(&1i32.to_ne_bytes());
        assert_eq!(is_key_press(&ev), Some(17));
        ev[20..24].copy_from_slice(&0i32.to_ne_bytes());
        assert_eq!(is_key_press(&ev), None);
        ev[20..24].copy_from_slice(&2i32.to_ne_bytes());
        assert_eq!(is_key_press(&ev), None);
        ev[16..18].copy_from_slice(&0u16.to_ne_bytes());
        ev[20..24].copy_from_slice(&1i32.to_ne_bytes());
        assert_eq!(is_key_press(&ev), None);
    }

    #[test]
    fn active_keys_tracks_and_prunes() {
        let state = ReactiveState::new();
        state.note_key_code(17);
        state.note_key_code(30);
        let active = state.active_keys(Duration::from_secs(1));
        assert_eq!(active.len(), 2);
        assert!(active.iter().any(|(c, _)| *c == 17));
        assert!(active.iter().any(|(c, _)| *c == 30));
        // Zero max_age prunes everything.
        assert!(state.active_keys(Duration::ZERO).is_empty());
        assert!(state.active_keys(Duration::from_secs(1)).is_empty());
    }

    #[test]
    fn parse_proc_stat_line() {
        let (idle, total) = parse_proc_stat("cpu  10 2 3 100 5 1 2 0 0 0").unwrap();
        assert_eq!(idle, 105);
        assert_eq!(total, 123);
        assert!(parse_proc_stat("cpu0 1 2 3 4").is_none());
        assert!(parse_proc_stat("garbage").is_none());
    }

    #[test]
    fn cpu_temp_is_plausible_when_available() {
        if let Some(t) = cpu_temp_c() {
            assert!((5.0..=125.0).contains(&t), "unexpected temperature {t}");
        }
    }
}
