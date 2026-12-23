# ckb-parity

**Goal:** a Linux driver for the full ckb-next device list with iCUE-grade
device features, a lean always-on daemon and an on-demand modern GUI.

A Rust daemon + device tables ported from [ckb-next] (GPL-2.0), a D-Bus API,
and a Tauri GUI that only runs while you are configuring.

## Status

Pre-scaffold. See [docs/DESIGN.md](docs/DESIGN.md).

## Layout

```
crates/
  devices/   # declarative device tables + protocol encodings
  daemon/    # always-on driver: USB/HID IO, effect engine, D-Bus API
  cli/       # ckbctl-style command line
gui/         # Tauri app (on demand, added later)
docs/        # design notes
```

## Build

Requires a Rust toolchain (`rustup` or `rust` from the distro) and, for the
GUI later, bun or node plus webkit2gtk-4.1.

```sh
cargo build
cargo test
```

## Usage

Start the daemon (session bus), then talk to it with the CLI:

```sh
cargo run -p ckb-daemon    # serves org.ckb.Daemon
cargo run -p ckb-cli -- list
```

`list` prints every attached device the table knows, e.g.:

```
1b1c:1bc5  K100 RGB (Optical-Mechanical)  [bragi]  per_key_rgb,hardware_profiles,...
```


[ckb-next]: https://github.com/ckb-next/ckb-next
