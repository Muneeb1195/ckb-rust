//! PipeWire / PulseAudio desktop monitor spectrum analyzer for the `audio` effect.
//!
//! Spawns `pw-cat` (falling back to `parec`) only while an `audio` effect is
//! active, reads 256-sample mono f32 frames at 16 kHz, and computes 16
//! log-spaced frequency bands using a Hann-windowed Goertzel DFT bank.

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub const BANDS: usize = 16;
const SAMPLE_RATE: f32 = 16_000.0;
const FRAME_SAMPLES: usize = 256;

/// Log-spaced center frequencies from ~60 Hz to ~6 kHz.
const BAND_FREQS: [f32; BANDS] = [
    60.0, 82.0, 112.0, 152.0, 207.0, 282.0, 384.0, 523.0, 712.0, 970.0, 1322.0, 1800.0, 2452.0,
    3340.0, 4550.0, 6200.0,
];

/// Precomputed Hann window and Goertzel coefficients for zero-allocation DSP.
struct GoertzelBank {
    hann: [f32; FRAME_SAMPLES],
    coeffs: [f32; BANDS],
    windowed: [f32; FRAME_SAMPLES],
}

impl GoertzelBank {
    fn new(sample_rate: f32) -> Self {
        let nf = FRAME_SAMPLES as f32;
        let hann = std::array::from_fn(|i| {
            0.5 * (1.0 - (std::f32::consts::TAU * i as f32 / (nf - 1.0)).cos())
        });
        let coeffs = std::array::from_fn(|b| {
            let k = (BAND_FREQS[b] * nf / sample_rate).clamp(1.0, nf * 0.49);
            let omega = std::f32::consts::TAU * k / nf;
            2.0 * omega.cos()
        });
        Self {
            hann,
            coeffs,
            windowed: [0.0; FRAME_SAMPLES],
        }
    }

    fn process(&mut self, samples: &[f32; FRAME_SAMPLES]) -> [f32; BANDS] {
        for i in 0..FRAME_SAMPLES {
            self.windowed[i] = samples[i] * self.hann[i];
        }
        let inv_norm = 1.0 / (FRAME_SAMPLES as f32 * 0.25);
        let mut out = [0.0f32; BANDS];
        for (b, &coeff) in self.coeffs.iter().enumerate() {
            let mut s_prev = 0.0f32;
            let mut s_prev2 = 0.0f32;
            for &x in &self.windowed {
                let s = x + coeff * s_prev - s_prev2;
                s_prev2 = s_prev;
                s_prev = s;
            }
            let power = (s_prev2 * s_prev2 + s_prev * s_prev - coeff * s_prev * s_prev2).max(0.0);
            out[b] = power.sqrt() * inv_norm;
        }
        out
    }
}

/// Compute normalized magnitude (`0.0..=1.0`) for each of [`BANDS`] frequencies.
pub fn compute_bands(samples: &[f32], sample_rate: f32) -> [f32; BANDS] {
    let mut out = [0.0f32; BANDS];
    let n = samples.len();
    if n < 8 || sample_rate <= 0.0 {
        return out;
    }
    if n == FRAME_SAMPLES {
        let mut bank = GoertzelBank::new(sample_rate);
        let mut fixed = [0.0f32; FRAME_SAMPLES];
        fixed.copy_from_slice(samples);
        return bank.process(&fixed);
    }
    let nf = n as f32;
    let windowed: Vec<f32> = samples
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            let w = 0.5 * (1.0 - (std::f32::consts::TAU * i as f32 / (nf - 1.0)).cos());
            s * w
        })
        .collect();

    for (b, &freq) in BAND_FREQS.iter().enumerate() {
        let k = (freq * nf / sample_rate).clamp(1.0, nf * 0.49);
        let omega = std::f32::consts::TAU * k / nf;
        let coeff = 2.0 * omega.cos();
        let mut s_prev = 0.0f32;
        let mut s_prev2 = 0.0f32;
        for &x in &windowed {
            let s = x + coeff * s_prev - s_prev2;
            s_prev2 = s_prev;
            s_prev = s;
        }
        let power = (s_prev2 * s_prev2 + s_prev * s_prev - coeff * s_prev * s_prev2).max(0.0);
        out[b] = power.sqrt() / (nf * 0.25);
    }
    out
}

/// Find an active desktop user's UID owning a PipeWire or PulseAudio socket.
fn find_pipewire_runtime_uid() -> Option<u32> {
    let entries = std::fs::read_dir("/run/user").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Ok(uid) = name.to_string_lossy().parse::<u32>() else {
            continue;
        };
        if uid == 0 {
            continue;
        }
        let path = entry.path();
        if path.join("pipewire-0").exists() || path.join("pulse/native").exists() {
            return Some(uid);
        }
    }
    None
}

pub(crate) fn configure_user_audio_env(cmd: &mut Command) {
    if std::env::var_os("XDG_RUNTIME_DIR").is_some() {
        return;
    }
    if unsafe { libc::geteuid() } != 0 {
        return;
    }
    if let Some(uid) = find_pipewire_runtime_uid() {
        let runtime = format!("/run/user/{uid}");
        let (gid, home, user) = unsafe {
            let pw = libc::getpwuid(uid);
            if pw.is_null() {
                (uid, None, None)
            } else {
                let dir = if (*pw).pw_dir.is_null() {
                    None
                } else {
                    std::ffi::CStr::from_ptr((*pw).pw_dir)
                        .to_str()
                        .ok()
                        .map(str::to_owned)
                };
                let name = if (*pw).pw_name.is_null() {
                    None
                } else {
                    std::ffi::CStr::from_ptr((*pw).pw_name)
                        .to_str()
                        .ok()
                        .map(str::to_owned)
                };
                ((*pw).pw_gid, dir, name)
            }
        };
        cmd.uid(uid)
            .gid(gid)
            .env("XDG_RUNTIME_DIR", &runtime)
            .env("PIPEWIRE_RUNTIME_DIR", &runtime)
            .env("PULSE_SERVER", format!("unix:{runtime}/pulse/native"));
        if let Some(h) = home {
            cmd.env("HOME", h);
        }
        if let Some(u) = user {
            cmd.env("USER", u);
        }
    }
}

/// Configure audio + desktop session env (`DBUS_SESSION_BUS_ADDRESS`,
/// `WAYLAND_DISPLAY`, `DISPLAY`) when running as root in `--system` mode.
pub(crate) fn configure_user_session_env(cmd: &mut Command) {
    configure_user_audio_env(cmd);
    if unsafe { libc::geteuid() } != 0 {
        return;
    }
    if let Some(uid) = find_pipewire_runtime_uid() {
        let runtime = format!("/run/user/{uid}");
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none()
            && std::path::Path::new(&runtime).join("bus").exists()
        {
            cmd.env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={runtime}/bus"));
        }
        if std::env::var_os("WAYLAND_DISPLAY").is_none() {
            if let Ok(entries) = std::fs::read_dir(&runtime) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if name.starts_with("wayland-") && !name.ends_with(".lock") {
                        cmd.env("WAYLAND_DISPLAY", name);
                        break;
                    }
                }
            }
        }
    }
    if std::env::var_os("DISPLAY").is_none() {
        if let Some(display) = find_x11_display() {
            cmd.env("DISPLAY", display);
        }
    }
}

/// Return the first active X11 display string (e.g. `":0"`) if present.
pub(crate) fn find_x11_display() -> Option<String> {
    if std::path::Path::new("/tmp/.X11-unix/X0").exists() {
        return Some(":0".to_string());
    }
    let entries = std::fs::read_dir("/tmp/.X11-unix").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(num) = name.strip_prefix('X') {
            if !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()) {
                return Some(format!(":{num}"));
            }
        }
    }
    None
}

fn spawn_pw_cat() -> Option<Child> {
    let mut pw = Command::new("pw-cat");
    pw.args([
        "--record",
        "--raw",
        "--format",
        "f32",
        "--rate",
        "16000",
        "--channels",
        "1",
        "--latency",
        "20ms",
        "-P",
        "{ stream.capture.sink = true }",
        "-",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::inherit());
    configure_user_audio_env(&mut pw);
    pw.spawn().ok().inspect(|_| {
        println!("audio: capturing via pw-cat");
    })
}

fn spawn_parec() -> Option<Child> {
    let mut pa = Command::new("parec");
    pa.args([
        "--format=float32le",
        "--rate=16000",
        "--channels=1",
        "--latency-msec=20",
        "--device=@DEFAULT_MONITOR@",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::inherit());
    configure_user_audio_env(&mut pa);
    pa.spawn().ok().inspect(|_| {
        println!("audio: capturing via parec (@DEFAULT_MONITOR@)");
    })
}

fn spawn_capture(use_parec: bool) -> Option<Child> {
    if use_parec {
        spawn_parec().or_else(spawn_pw_cat)
    } else {
        spawn_pw_cat().or_else(spawn_parec)
    }
}

/// Shared, live-updating audio spectrum snapshot.
pub struct AudioSpectrum {
    bands: Arc<Mutex<[f32; BANDS]>>,
    stop: Arc<AtomicBool>,
    child_pid: Arc<AtomicU32>,
}

impl AudioSpectrum {
    /// Create a static spectrum (useful for unit tests without audio hardware).
    pub fn fixed(values: [f32; BANDS]) -> Self {
        Self {
            bands: Arc::new(Mutex::new(values)),
            stop: Arc::new(AtomicBool::new(true)),
            child_pid: Arc::new(AtomicU32::new(0)),
        }
    }

    /// Start capturing desktop audio monitor output in a background thread.
    pub fn start() -> Self {
        let bands = Arc::new(Mutex::new([0.0f32; BANDS]));
        let stop = Arc::new(AtomicBool::new(false));
        let child_pid = Arc::new(AtomicU32::new(0));
        let bands_bg = bands.clone();
        let stop_bg = stop.clone();
        let pid_bg = child_pid.clone();

        thread::spawn(move || {
            let mut smooth = [0.0f32; BANDS];
            let mut auto_gain = 0.25f32;
            let mut raw = [0u8; FRAME_SAMPLES * 4];
            let mut samples = [0.0f32; FRAME_SAMPLES];
            let mut bank = GoertzelBank::new(SAMPLE_RATE);

            let mut use_parec = true;
            while !stop_bg.load(Ordering::Relaxed) {
                let Some(mut child) = spawn_capture(use_parec) else {
                    use_parec = !use_parec;
                    thread::sleep(Duration::from_secs(2));
                    continue;
                };
                pid_bg.store(child.id(), Ordering::Relaxed);
                let Some(mut stdout) = child.stdout.take() else {
                    pid_bg.store(0, Ordering::Relaxed);
                    let _ = child.kill();
                    let _ = child.wait();
                    use_parec = !use_parec;
                    thread::sleep(Duration::from_secs(2));
                    continue;
                };

                let mut got_frame = false;
                while !stop_bg.load(Ordering::Relaxed) {
                    if stdout.read_exact(&mut raw).is_err() {
                        break;
                    }
                    got_frame = true;
                    for (i, chunk) in raw.as_chunks::<4>().0.iter().enumerate() {
                        samples[i] = f32::from_le_bytes(*chunk);
                    }
                    let frame = bank.process(&samples);
                    let peak = frame.iter().copied().fold(0.0f32, f32::max);
                    auto_gain = (auto_gain * 0.985).max(peak).max(0.08);
                    for i in 0..BANDS {
                        let norm = (frame[i] / auto_gain).clamp(0.0, 1.0);
                        smooth[i] = if norm > smooth[i] {
                            smooth[i] * 0.35 + norm * 0.65
                        } else {
                            smooth[i] * 0.82 + norm * 0.18
                        };
                    }
                    if let Ok(mut guard) = bands_bg.lock() {
                        *guard = smooth;
                    }
                }

                pid_bg.store(0, Ordering::Relaxed);
                let _ = child.kill();
                let _ = child.wait();
                if !got_frame && !stop_bg.load(Ordering::Relaxed) {
                    use_parec = !use_parec;
                    thread::sleep(Duration::from_secs(1));
                }
            }
        });

        Self {
            bands,
            stop,
            child_pid,
        }
    }

    pub fn snapshot(&self) -> [f32; BANDS] {
        self.bands.lock().map(|g| *g).unwrap_or([0.0; BANDS])
    }
}

impl Drop for AudioSpectrum {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let pid = self.child_pid.swap(0, Ordering::Relaxed);
        if pid != 0 {
            unsafe {
                let _ = libc::kill(pid as libc::pid_t, libc::SIGKILL);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_produces_zeros() {
        let samples = vec![0.0f32; FRAME_SAMPLES];
        let bands = compute_bands(&samples, SAMPLE_RATE);
        assert!(bands.iter().all(|&b| b == 0.0));
    }

    #[test]
    fn sine_wave_peaks_near_its_band() {
        let freq = 384.0f32; // exact center of band 6
        let samples: Vec<f32> = (0..FRAME_SAMPLES)
            .map(|i| (std::f32::consts::TAU * freq * i as f32 / SAMPLE_RATE).sin())
            .collect();
        let bands = compute_bands(&samples, SAMPLE_RATE);
        let peak_idx = bands
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap();
        assert!(
            (5..=7).contains(&peak_idx),
            "expected peak near band 6 (384 Hz), got band {peak_idx}: {bands:?}"
        );
        assert!(bands[peak_idx] > bands[0] * 3.0);
        assert!(bands[peak_idx] > bands[BANDS - 1] * 3.0);
    }
}
