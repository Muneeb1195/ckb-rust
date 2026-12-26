# ckb-rust - design

## 1. Goals

- Support **every device ckb-next supports**, driven by data tables rather than
  per-device code.
- Match **iCUE's device-level features** per device, limited only by hardware
  capability: lighting (layers, effects, hardware lighting), onboard profiles,
  key remapping, macros, media/wheel keys, polling rate, DPI and mouse settings.
- Keep the always-on footprint small: a Rust daemon without any GUI toolkit
  loaded, plus a GUI that starts on demand and exits when closed.
- Reactive lighting done properly: audio (PipeWire), temperature (hwmon) and
  screen sampling (xdg-desktop-portal) with a strict frame budget.

## 2. Non-goals

- Corsair ecosystem integrations (Hue, Nanoleaf, Govee, Stream Deck), Murals,
  game SDK integrations, audio DSP (EQ/surround/SoundID), NVIDIA Broadcast.
- Firmware flashing. We only *read* firmware versions. Bricked devices are not
  recoverable.
- macOS and Windows support. Linux only.

## 3. Architecture

```
ckb-rust-daemon --system --engine (root systemd service, Before=display-manager.service)
  ├─ device layer      tables (devices crate) + protocol modules (bragi, nxp, legacy)
  ├─ effect engine     layer stack, reactive sources, multi-device sync
  ├─ macro engine      evdev input + uinput output (user commands delegated over D-Bus)
  ├─ app watcher       /proc/<pid>/comm auto-profile switching
  └─ D-Bus API         org.ckb.Rust.Daemon (system bus)
ckb-rust-daemon --tray-only (systemd user service, graphical-session.target)
  ├─ StatusNotifier    tray icon, live tooltip, quick menu
  └─ session bridge    runs user shell commands and reports volume/mute state
ckb-rust (CLI)         talks to the daemon over D-Bus
ckb-rust-gui (Tauri)   single-instance, launches on demand, hides/exits when closed
```

- The daemon never links a GUI toolkit.
- The GUI and CLI are clients of the system D-Bus API (with session-bus fallback
  for local development).
- Running the engine as a root system service initializes keyboards before the
  login screen (no `usbhid` lockscreen freeze or `/dev/uinput` permission races).
  User-configured shell commands are emitted over D-Bus and executed only by the
  logged-in user's `--tray-only` helper, never as `root`.
- Optional user-mode udev rules remain in `packaging/udev/70-ckb-rust.rules` for
  non-system setups.

## 4. Reused from ckb-next (GPL-2.0)

Pinned upstream: commit `e22eaf2f` of ckb-next master (the same build family as
the installed 0.6.2.r164 package; v0.6.2 stable is over a year old).

| ckb-next | What we take | How |
|---|---|---|
| `src/daemon/device.c`, `devnode.c` | VID/PID table, capability flags, quirks | Declarative device tables |
| `src/daemon/nxp_proto.h` | NXP Protocol v2 (modern wired keyboards/mice) | Rust protocol module |
| `src/daemon/legacykb_proto.h` | Legacy protocol (older keyboards) | Rust protocol module |
| `src/daemon/bragi_proto.h` | Bragi handle-based protocol - used by the K100 family, many newer wired/wireless devices and Slipstream receivers | Rust protocol module |
| `src/daemon/keymap*.c` | Key matrices | Data files |
| `src/daemon/profile*.c` | `.ckb` profile container | Rust importer for existing profiles |
| `src/animations/*/main.c` | Effect plugin ideas (13 effects) | Reimplemented Rust effects |
| `linux/udev/*.rules`, systemd units | Access model | Adapted templates |

## 5. Rewritten in Rust

- USB/HID transport (`rusb`/hidraw), async, hotplug.
- Device state machines (traits per capability: lighting, profile, DPI, input).
- Command engine and packet codecs (from the documented protocol, not the C code).
- Effect engine, layer stack, reactive sources, plugin API.
- Macro engine (evdev in, uinput out).
- Profile storage and D-Bus API (`zbus`).
- Entire GUI (Tauri), replaced with a modern minimal design.

## 6. Device model

One table entry per USB interface, keyed by VID/PID:

```toml
[[device]]
name = "K100 RGB"
vid = 0x1b1c
pid = 0x1bc5
protocol = "bragi"          # nxp | legacy | bragi (K100 is Bragi)
leds = 193
capabilities = [
  "per_key_rgb", "hardware_profiles", "polling_rate",
  "media_keys", "wheel", "onboard_macros",
]
```

Wireless receivers declare `slots = N` and match child devices by interface
number and pairing slot.

## 7. D-Bus API (sketch)

```
org.ckb.Rust.Daemon
  /org/ckb/Rust/Daemon
    ListDevices() -> a(...)
    GetDevice(serial) -> (...)
    SetLighting(serial, a(ay))
    SetProfile(serial, s)
    SaveProfile(serial, u8 slot)
    GetCapabilities(serial) -> as
  /org/ckb/Rust/Daemon/Devices/<serial>
    properties: name, firmware, battery, polling_rate
    signals: DeviceChanged, BatteryChanged
```

## 8. Effect engine

- Layers: each effect renders into a frame buffer; layers composite with
  opacity/blend modes.
- Reactive sources: PipeWire FFT (audio), hwmon (temperature), portal screencast
  (screen colors), evdev (key presses).
- Plugin API: native Rust trait + an external process option (the old `pipe`
  animation concept).
- Budget: render at device frame rate, never busy-loop, idle when static.

## 9. What ckb-next's issue tracker teaches us

From the 100 most recently updated open issues (Dec 2026): 40 are new-device
requests, 28 touch wireless/battery, 18 crashes/hangs, 13 memory, 11 profile
saving, 7 GUI, plus Wayland and macro complaints.

Design answers:

- Device contributions must be a data change: auto-detect by VID/PID, a report
  generator, a template entry.
- Slipstream receivers: multi-device per receiver from day one.
- Rust safety plus fuzzed packet parsers for the crash class of bugs.
- No resident Qt GUI; daemon memory is budgeted and leak-tested.
- Profile parser tested against a corpus of real `.ckb` files.
- Wayland-first (portal APIs, libinput), X11 only where unavoidable.

## 10. Bragi / K100 protocol notes

- The K100's lighting interface is interface 1 (EP `0x04`/`0x84`); lighting
  handle `0` is unsupported, so software lighting uses the alt-lighting
  resource (`0x22`) with a 2-byte header followed by interleaved RGB.
- In software mode the keyboard streams key-state reports on the auxiliary
  vendor input interface 2 (EP `0x83`). The endpoint must be drained
  continuously while a software effect is active, or typing fills its buffer
  and wedges the firmware until replug. The transport claims interface 2
  alongside interface 1 and drains it on a background thread; interface 0
  (keyboard) and 3 (mouse) stay with the kernel so typing keeps working.
- The engine only writes changed frames, preserves the user's brightness,
  and retries a lost device with backoff. Best-effort USB reset is attempted
  on loss, but a fully wedged K100 firmware normally needs a physical replug
  if it ever hangs.

## 11. Milestones

- **M0** - workspace, device tables for K100, Bragi protocol, lighting + polling.
- **M1** - effect engine (layers, static effects), profile save/load, D-Bus API.
- **M2** - hardware profiles, profile key, media/wheel, key remap, macros.
- **M3** - reactive sources (audio, temperature, screen).
- **M4** - legacy + bragi protocols: older keyboards, wireless mice/receivers.
- **M5** - Tauri GUI.

## 12. Licensing

Porting ckb-next data and protocol encodings makes this project GPL-2.0. The
GUI and daemon are distributed under the same license.
