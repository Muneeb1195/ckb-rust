# ckb-rust

**Goal:** a Linux driver for the full ckb-next device list with iCUE-grade
device features, a lean always-on daemon and an on-demand modern GUI.

A Rust daemon + device tables ported from [ckb-next] (GPL-2.0), a D-Bus API,
and a Tauri GUI that only runs while you are configuring.

## Status

Working bring-up on the K100 RGB: device tables for all 89 ckb-next devices,
all three protocol codecs (Bragi, NXP, legacy), real USB transport, live
lighting effects controlled over D-Bus. See [docs/DESIGN.md](docs/DESIGN.md).

## Layout

```
crates/
  devices/   # device tables, protocol codecs (bragi, nxp, legacy)
  daemon/    # always-on driver: USB IO, effect engine, D-Bus API
  cli/       # 'ckb-rust' command line
gui/         # Tauri app (on demand) + static UI
tools/       # port_devices.py: regenerate tables from a ckb-next checkout
packaging/   # udev rules, systemd user unit
docs/        # design notes
```

## Build

Requires a Rust toolchain and, for the GUI, webkit2gtk-4.1 + GTK3 headers.

```sh
cargo build
cargo test

# GUI
cd gui/src-tauri && cargo build
```

## Usage

The daemon serves `org.ckb.Rust.Daemon1` on the session bus (a user unit is
provided in `packaging/systemd`):

```sh
ckb-rust-daemon --engine &     # take the device and run the effect engine
ckb-rust list                  # attached devices
ckb-rust effect rainbow        # off | rainbow | static:#rrggbb | breathing:#rrggbb | wave:#rrggbb | gradient:#a-#b
ckb-rust effect 'rainbow@60,breathing:#ff0000@40'   # composited layers
ckb-rust brightness 3
ckb-rust effect off
```

`ckb-rust-daemon --probe` reads the device identity without starting the service;
`ckb-rust-daemon --lighting-test 8` applies a rainbow for 8 seconds and restores;
`ckb-rust-daemon --hardware` returns the keyboard to its hardware lighting mode
(for example after the daemon was killed while an effect was running).

**K100 firmware note:** in software lighting mode the K100 sends key-state
reports on its auxiliary vendor input interface (interface 2, endpoint
`0x83`) in addition to the normal keyboard interface. If that endpoint is not
read, its buffer fills as you type and the firmware wedges: lights and all
input freeze until the keyboard is physically replugged. The USB transport
claims that interface and drains it in a background thread whenever a
software effect is active. Upstream ckb-next avoids the same hang by reading
all of the keyboard's interrupt-IN endpoints. Any future transport or device
backend must keep this requirement in mind.

Device access needs the udev rule in `packaging/udev` (installed as
`/etc/udev/rules.d/70-ckb-rust.rules`).

[ckb-next]: https://github.com/ckb-next/ckb-next
