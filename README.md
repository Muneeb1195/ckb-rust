# ckb-rust

A lean, native Rust Linux driver for Corsair keyboards and mice — featuring a
system-level daemon (`Before=display-manager.service`), a lightweight
user-session tray companion, a CLI, and an on-demand Tauri 2 GUI.

Device tables and protocol codecs (Bragi, NXP, legacy) are ported from
[ckb-next] (GPL-2.0). Tested on the Corsair K100 RGB Optical-Mechanical
(`1b1c:1bc5`).

## Features

- **16 Lighting Effects + Layers:** Off, Solid, Rainbow, Breathing, Wave,
  Gradient, Pulse, Comet, Visor, Raindrops, Reactive, Ripple, Audio (PipeWire /
  PulseAudio spectrum), Screen Ambilight, Thermal, Load, Per-Key painting, and
  composited zone-masked layers.
- **Key Remapping & Macros:** Full remapping for physical keys (G1–G6, media,
  volume, modifiers, alphanums) to system actions, shortcuts/combos, mouse
  clicks/scroll, macros, text typing, profile switching, or shell commands
  (executed safely as the logged-in user, never `root`).
- **Control Wheel Profiles:** Customizable modes, ring colors, cycle order, and
  live 8-LED ring gauge synced to volume, keyboard brightness, or screen
  brightness.
- **Hardware Controls:** Proper Win-Lock with dedicated indicator LED, polling
  rate (`125–8000 Hz`), wireless battery status, fine brightness (`0–100%`),
  mouse DPI stages (`0–4`, `100–26000 DPI`), and angle snapping.
- **Profiles & Automation:** Saved profiles with `.ckb` and JSON
  export/import, **app-aware auto-profile switching** (`/proc/<pid>/comm` —
  works across KDE Wayland, GNOME, Hyprland, Sway, and X11), and multi-device
  **Sync All** lighting.
- **System Daemon + User Tray:** Runs as a root system service before the login
  screen so keyboards initialize cleanly with no `usbhid` lockscreen freeze or
  `/dev/uinput` permission races. Includes dynamic USB hotplug detection and
  `systemd-logind` suspend/resume recovery.

## Hardware Compatibility Matrix

Device tables (130+ Corsair VID:PIDs) and protocol codecs are ported from
[ckb-next].

| Protocol | Live Engine | Keymaps / Layouts | Verification |
| --- | --- | --- | --- |
| **Bragi** | Yes (lighting, polling rate, battery, DPI, angle snap, input grab) | `k100` (ANSI), `k100_iso` (ISO), `mouse_standard` | Verified on **Corsair K100 RGB Optical-Mechanical (`1b1c:1bc5`)** |
| **NXP v2** | Yes (`spawn_nxp` worker) | Fallback layout | Needs community hardware testing |
| **Legacy** | Yes (`spawn_legacy` worker) | Fallback layout | Needs community hardware testing |

To add a dedicated keymap for another device, add a TOML file under
`crates/devices/keymaps/` and reference it from `crates/devices/devices.toml`
(or open an issue with your `lsusb` VID:PID).

## Layout

```
crates/
  devices/   # device tables, keymaps, protocol codecs (bragi, nxp, legacy)
  daemon/    # USB IO, effect engine, evdev/uinput router, D-Bus API, --tray-only
  cli/       # 'ckb-rust' command line client
gui/         # on-demand Tauri 2 app + minimalist obsidian UI
tools/       # port_devices.py: regenerate tables from a ckb-next checkout
packaging/   # systemd units, D-Bus policy, desktop file, installer/uninstaller, Arch PKGBUILD
docs/        # design notes
```

## Install (Prebuilt Packages)

Download the latest release package for your distro from
[GitHub Releases](https://github.com/Muneeb1195/ckb-rust/releases/latest)
(optionally verify with `sha256sum -c SHA256SUMS.txt`).

### Ubuntu / Debian (`.deb`)

```sh
sudo apt install ./ckb-rust_*_amd64.deb
sudo systemctl enable --now ckb-rust-daemon.service
systemctl --user enable --now ckb-rust-tray.service
```

### Fedora / RHEL / openSUSE (`.rpm`)

```sh
# Fedora / RHEL
sudo dnf install ./ckb-rust-*.x86_64.rpm
# openSUSE
sudo zypper install ./ckb-rust-*.x86_64.rpm

sudo systemctl enable --now ckb-rust-daemon.service
systemctl --user enable --now ckb-rust-tray.service
```

### Arch / CachyOS (`.pkg.tar.zst`)

```sh
sudo pacman -U ckb-rust-*-x86_64.pkg.tar.zst
sudo systemctl enable --now ckb-rust-daemon.service
systemctl --user enable --now ckb-rust-tray.service
```

### Any Linux Distro (`.tar.gz`)

```sh
tar -xzf ckb-rust-*-x86_64-linux.tar.gz
cd ckb-rust-*-x86_64-linux
sudo install -m755 ckb-rust-daemon ckb-rust ckb-rust-gui /usr/local/bin/
sudo install -Dm644 packaging/ckb-rust.desktop /usr/local/share/applications/ckb-rust.desktop
sudo install -Dm644 packaging/dbus/org.ckb.Rust.Daemon.conf /etc/dbus-1/system.d/org.ckb.Rust.Daemon.conf
sudo install -Dm644 packaging/systemd/ckb-rust-daemon-system.service /etc/systemd/system/ckb-rust-daemon.service
install -Dm644 packaging/systemd/ckb-rust-tray.service ~/.config/systemd/user/ckb-rust-tray.service
sudo systemctl reload dbus && sudo systemctl daemon-reload
sudo systemctl enable --now ckb-rust-daemon.service
systemctl --user daemon-reload && systemctl --user enable --now ckb-rust-tray.service
```

## Build from Source

Requires a Rust toolchain and, for the GUI, `webkit2gtk-4.1` + GTK3 headers.

```sh
cargo test --workspace
cargo build --release --workspace
cargo build --release --manifest-path gui/src-tauri/Cargo.toml

# Install system daemon, D-Bus policy, user tray, binaries, and .desktop launcher
sudo ./packaging/install-system.sh
```

Or build an Arch / CachyOS package locally:

```sh
cd packaging/arch
makepkg -si
```

### Uninstall

```sh
# Keep saved profiles and state in /var/lib/ckb-rust/
sudo ./packaging/uninstall-system.sh

# Remove everything including /var/lib/ckb-rust/
sudo ./packaging/uninstall-system.sh --purge
```

## CLI Usage

```sh
ckb-rust list                       # attached devices
ckb-rust info                       # firmware, mode, brightness, polling rate
ckb-rust effect rainbow             # switch lighting effect
ckb-rust effect 'rainbow@100,static:#ff0000@100~add|@wasd'
ckb-rust brightness 75%             # 0-3 or 0%-100%
ckb-rust winlock on|off
ckb-rust wheel volume|brightness|scroll|track|zoom
ckb-rust dpi 0 1600 1600            # mouse DPI stage (0-4) X Y
ckb-rust anglesnap on|off           # mouse angle snapping
ckb-rust profile list|save|apply|delete Work
ckb-rust effect off                 # return to hardware mode
```

**K100 firmware note:** in software lighting mode the K100 sends key-state
reports on its auxiliary vendor input interface (interface 2, endpoint `0x83`)
in addition to the normal keyboard interface. The USB transport continuously
drains that endpoint on a dedicated thread so the firmware never wedges while
typing.

[ckb-next]: https://github.com/ckb-next/ckb-next
