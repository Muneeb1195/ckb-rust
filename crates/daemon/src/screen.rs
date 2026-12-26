//! Screen ambilight sampler (`16x6` RGB grid at ~15 fps).
//!
//! Captures the desktop via XDG Desktop Portal ScreenCast + `gst-launch-1.0`
//! when available on Wayland, falling back to `ffmpeg` `x11grab` on X11.
//! Only spawns a capture process while the `screen` effect is active.

use std::collections::HashMap;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use crate::effects::Rgb;

pub const GRID_W: usize = 16;
pub const GRID_H: usize = 6;
const FRAME_BYTES: usize = GRID_W * GRID_H * 3;

/// Bilinearly sample an RGB color at normalized `(x, y)` in `0.0..=1.0`.
pub fn sample_grid(grid: &[Rgb], x: f32, y: f32) -> Rgb {
    if grid.len() < GRID_W * GRID_H {
        return [0, 0, 0];
    }
    let gx = x.clamp(0.0, 1.0) * (GRID_W - 1) as f32;
    let gy = y.clamp(0.0, 1.0) * (GRID_H - 1) as f32;
    let x0 = gx.floor() as usize;
    let y0 = gy.floor() as usize;
    let x1 = (x0 + 1).min(GRID_W - 1);
    let y1 = (y0 + 1).min(GRID_H - 1);
    let fx = gx - x0 as f32;
    let fy = gy - y0 as f32;

    let c00 = grid[y0 * GRID_W + x0];
    let c10 = grid[y0 * GRID_W + x1];
    let c01 = grid[y1 * GRID_W + x0];
    let c11 = grid[y1 * GRID_W + x1];

    let mut out = [0u8; 3];
    for ch in 0..3 {
        let top = f32::from(c00[ch]) * (1.0 - fx) + f32::from(c10[ch]) * fx;
        let bot = f32::from(c01[ch]) * (1.0 - fx) + f32::from(c11[ch]) * fx;
        out[ch] = (top * (1.0 - fy) + bot * fy).clamp(0.0, 255.0).round() as u8;
    }
    out
}

fn boost_saturation(rgb: Rgb) -> Rgb {
    let r = f32::from(rgb[0]);
    let g = f32::from(rgb[1]);
    let b = f32::from(rgb[2]);
    let avg = (r + g + b) / 3.0;
    let factor = 1.35f32;
    [
        (avg + (r - avg) * factor).clamp(0.0, 255.0).round() as u8,
        (avg + (g - avg) * factor).clamp(0.0, 255.0).round() as u8,
        (avg + (b - avg) * factor).clamp(0.0, 255.0).round() as u8,
    ]
}

fn request_path(sender: &str, token: &str) -> String {
    let clean = sender.trim_start_matches(':').replace('.', "_");
    format!("/org/freedesktop/portal/desktop/request/{clean}/{token}")
}

async fn await_portal_response(
    conn: &zbus::Connection,
    path: &str,
) -> Option<HashMap<String, OwnedValue>> {
    let proxy = zbus::Proxy::new(
        conn,
        "org.freedesktop.portal.Desktop",
        path,
        "org.freedesktop.portal.Request",
    )
    .await
    .ok()?;
    let mut stream = proxy.receive_signal("Response").await.ok()?;
    let msg = tokio::time::timeout(
        Duration::from_secs(15),
        crate::config::next_stream_item(&mut stream),
    )
    .await
    .ok()??;
    let (code, results): (u32, HashMap<String, OwnedValue>) = msg.body().deserialize().ok()?;
    if code == 0 {
        Some(results)
    } else {
        None
    }
}

fn negotiate_wayland_screencast() -> Option<u32> {
    std::env::var_os("WAYLAND_DISPLAY")?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    rt.block_on(async {
        let conn = zbus::Connection::session().await.ok()?;
        let sender = conn.unique_name()?.as_str().to_string();
        let pid = std::process::id();

        let portal = zbus::Proxy::new(
            &conn,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.ScreenCast",
        )
        .await
        .ok()?;

        // 1. CreateSession
        let t1 = format!("ckb_sess_{pid}");
        let st = format!("ckb_s_{pid}");
        let mut opts1: HashMap<&str, Value<'_>> = HashMap::new();
        opts1.insert("handle_token", Value::from(t1.as_str()));
        opts1.insert("session_handle_token", Value::from(st.as_str()));
        let r1_path = request_path(&sender, &t1);
        let r1_fut = await_portal_response(&conn, &r1_path);
        portal.call_noreply("CreateSession", &(opts1,)).await.ok()?;
        let r1 = r1_fut.await?;
        let session_str: String = r1.get("session_handle")?.try_clone().ok()?.try_into().ok()?;
        let session_path = OwnedObjectPath::try_from(session_str).ok()?;

        // 2. SelectSources (monitor, single source)
        let t2 = format!("ckb_sel_{pid}");
        let mut opts2: HashMap<&str, Value<'_>> = HashMap::new();
        opts2.insert("handle_token", Value::from(t2.as_str()));
        opts2.insert("types", Value::from(1u32));
        opts2.insert("multiple", Value::from(false));
        let r2_path = request_path(&sender, &t2);
        let r2_fut = await_portal_response(&conn, &r2_path);
        portal
            .call_noreply("SelectSources", &(&session_path, opts2))
            .await
            .ok()?;
        let _r2 = r2_fut.await?;

        // 3. Start
        let t3 = format!("ckb_start_{pid}");
        let mut opts3: HashMap<&str, Value<'_>> = HashMap::new();
        opts3.insert("handle_token", Value::from(t3.as_str()));
        let r3_path = request_path(&sender, &t3);
        let r3_fut = await_portal_response(&conn, &r3_path);
        portal
            .call_noreply("Start", &(&session_path, "", opts3))
            .await
            .ok()?;
        let r3 = r3_fut.await?;
        let streams: Vec<(u32, HashMap<String, OwnedValue>)> =
            r3.get("streams")?.try_clone().ok()?.try_into().ok()?;
        streams.first().map(|(node_id, _)| *node_id)
    })
}

fn spawn_wayland_capture(node_id: u32) -> Option<Child> {
    let pipeline = format!(
        "pipewiresrc path={node_id} ! videorate ! video/x-raw,framerate=15/1 ! videoscale ! videoconvert ! video/x-raw,format=RGB,width={GRID_W},height={GRID_H} ! fdsink fd=1"
    );
    let args: Vec<&str> = std::iter::once("-q")
        .chain(pipeline.split_whitespace())
        .collect();
    let mut cmd = Command::new("gst-launch-1.0");
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    crate::audio::configure_user_session_env(&mut cmd);
    cmd.spawn().ok()
}

fn spawn_x11_capture() -> Option<Child> {
    let display = std::env::var("DISPLAY")
        .ok()
        .or_else(crate::audio::find_x11_display)?;
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-loglevel",
        "quiet",
        "-f",
        "x11grab",
        "-framerate",
        "15",
        "-i",
        &display,
        "-vf",
        "scale=16:6",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgb24",
        "-",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    crate::audio::configure_user_session_env(&mut cmd);
    cmd.spawn().ok()
}

/// Shared live-updating `16x6` desktop color grid.
pub struct ScreenSampler {
    grid: Arc<Mutex<Vec<Rgb>>>,
    stop: Arc<AtomicBool>,
    child_pid: Arc<AtomicU32>,
}

impl ScreenSampler {
    /// Static grid for unit tests without a display server.
    pub fn fixed(grid: Vec<Rgb>) -> Self {
        Self {
            grid: Arc::new(Mutex::new(grid)),
            stop: Arc::new(AtomicBool::new(true)),
            child_pid: Arc::new(AtomicU32::new(0)),
        }
    }

    pub fn start() -> Self {
        let grid = Arc::new(Mutex::new(vec![[0u8; 3]; GRID_W * GRID_H]));
        let stop = Arc::new(AtomicBool::new(false));
        let child_pid = Arc::new(AtomicU32::new(0));
        let grid_bg = grid.clone();
        let stop_bg = stop.clone();
        let pid_bg = child_pid.clone();

        thread::spawn(move || {
            let mut raw = [0u8; FRAME_BYTES];
            let mut smooth = vec![[0.0f32; 3]; GRID_W * GRID_H];
            let mut next = vec![[0u8; 3]; GRID_W * GRID_H];

            while !stop_bg.load(Ordering::Relaxed) {
                let captured = negotiate_wayland_screencast()
                    .and_then(spawn_wayland_capture)
                    .or_else(spawn_x11_capture);
                let Some(mut child) = captured else {
                    thread::sleep(Duration::from_secs(2));
                    continue;
                };
                pid_bg.store(child.id(), Ordering::Relaxed);
                let Some(mut stdout) = child.stdout.take() else {
                    pid_bg.store(0, Ordering::Relaxed);
                    let _ = child.kill();
                    let _ = child.wait();
                    thread::sleep(Duration::from_secs(2));
                    continue;
                };

                while !stop_bg.load(Ordering::Relaxed) {
                    if stdout.read_exact(&mut raw).is_err() {
                        break;
                    }
                    for (i, chunk) in raw.as_chunks::<3>().0.iter().enumerate() {
                        let boosted = boost_saturation(*chunk);
                        for ch in 0..3 {
                            smooth[i][ch] =
                                smooth[i][ch] * 0.65 + f32::from(boosted[ch]) * 0.35;
                        }
                        next[i] = [
                            smooth[i][0].round() as u8,
                            smooth[i][1].round() as u8,
                            smooth[i][2].round() as u8,
                        ];
                    }
                    if let Ok(mut guard) = grid_bg.lock() {
                        guard.copy_from_slice(&next);
                    }
                }

                pid_bg.store(0, Ordering::Relaxed);
                let _ = child.kill();
                let _ = child.wait();
            }
        });

        Self {
            grid,
            stop,
            child_pid,
        }
    }

    pub fn snapshot(&self) -> Vec<Rgb> {
        self.grid
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| vec![[0, 0, 0]; GRID_W * GRID_H])
    }
}

impl Drop for ScreenSampler {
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
    fn sample_grid_handles_empty_and_corners() {
        assert_eq!(sample_grid(&[], 0.5, 0.5), [0, 0, 0]);

        let mut grid = vec![[0u8; 3]; GRID_W * GRID_H];
        grid[0] = [255, 0, 0];
        grid[GRID_W - 1] = [0, 255, 0];
        grid[(GRID_H - 1) * GRID_W] = [0, 0, 255];
        grid[GRID_W * GRID_H - 1] = [255, 255, 0];

        assert_eq!(sample_grid(&grid, 0.0, 0.0), [255, 0, 0]);
        assert_eq!(sample_grid(&grid, 1.0, 0.0), [0, 255, 0]);
        assert_eq!(sample_grid(&grid, 0.0, 1.0), [0, 0, 255]);
        assert_eq!(sample_grid(&grid, 1.0, 1.0), [255, 255, 0]);
        let mid = sample_grid(&grid, 0.5, 0.5);
        assert!(mid[0] < 10 && mid[1] < 10 && mid[2] < 10);
    }
}
