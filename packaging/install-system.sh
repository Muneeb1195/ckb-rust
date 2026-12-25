#!/usr/bin/env bash
set -euo pipefail

if [[ "$EUID" -ne 0 ]]; then
  echo "Please run with sudo: sudo $0" >&2
  exit 1
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
BIN_DIR="$REPO_ROOT/target/release"

for bin in ckb-rust-daemon ckb-rust; do
  if [[ ! -x "$BIN_DIR/$bin" ]]; then
    echo "Missing release binary: $BIN_DIR/$bin" >&2
    echo "Build first with: cargo build --release --workspace" >&2
    exit 1
  fi
done

GUI_BIN="$REPO_ROOT/gui/src-tauri/target/release/ckb-rust-gui"
if [[ ! -x "$GUI_BIN" ]]; then
  echo "Missing release GUI binary: $GUI_BIN" >&2
  echo "Build first with: cargo build --release --manifest-path gui/src-tauri/Cargo.toml" >&2
  exit 1
fi

echo "Installing binaries to /usr/local/bin/..."
install -m 755 "$BIN_DIR/ckb-rust-daemon" /usr/local/bin/ckb-rust-daemon
install -m 755 "$BIN_DIR/ckb-rust" /usr/local/bin/ckb-rust
install -m 755 "$GUI_BIN" /usr/local/bin/ckb-rust-gui

if [[ -f "$SCRIPT_DIR/ckb-rust.desktop" ]]; then
  install -d /usr/local/share/applications
  install -m 644 "$SCRIPT_DIR/ckb-rust.desktop" /usr/local/share/applications/ckb-rust.desktop
fi

echo "Installing D-Bus policy and systemd system unit..."
install -d /etc/dbus-1/system.d
install -m 644 "$SCRIPT_DIR/dbus/org.ckb.Rust.Daemon.conf" /etc/dbus-1/system.d/org.ckb.Rust.Daemon.conf
install -m 644 "$SCRIPT_DIR/systemd/ckb-rust-daemon-system.service" /etc/systemd/system/ckb-rust-daemon.service

install -d -m 755 /var/lib/ckb-rust

TARGET_USER="${SUDO_USER:-}"
if [[ -n "$TARGET_USER" && "$TARGET_USER" != "root" ]]; then
  USER_HOME="$(getent passwd "$TARGET_USER" | cut -d: -f6)"
  USER_UID="$(id -u "$TARGET_USER")"
  USER_RUNTIME="/run/user/$USER_UID"

  # Migrate existing user config once (never overwrite existing system state).
  for file in state.json bindings.json profiles.json; do
    if [[ -f "$USER_HOME/.config/ckb-rust/$file" && ! -f "/var/lib/ckb-rust/$file" ]]; then
      cp "$USER_HOME/.config/ckb-rust/$file" "/var/lib/ckb-rust/$file"
      chmod 644 "/var/lib/ckb-rust/$file"
      echo "Migrated $file to /var/lib/ckb-rust/"
    fi
  done

  # Disable the old user daemon so it doesn't compete with the system service.
  if [[ -d "$USER_RUNTIME" ]]; then
    su - "$TARGET_USER" -c "XDG_RUNTIME_DIR='$USER_RUNTIME' DBUS_SESSION_BUS_ADDRESS='unix:path=$USER_RUNTIME/bus' systemctl --user disable --now ckb-rust-daemon.service" 2>/dev/null || true
  fi

  # Install & enable the lightweight user-session tray helper.
  install -d -o "$TARGET_USER" -g "$TARGET_USER" "$USER_HOME/.config/systemd/user"
  install -o "$TARGET_USER" -g "$TARGET_USER" -m 644 "$SCRIPT_DIR/systemd/ckb-rust-tray.service" "$USER_HOME/.config/systemd/user/ckb-rust-tray.service"
  if [[ -d "$USER_RUNTIME" ]]; then
    su - "$TARGET_USER" -c "XDG_RUNTIME_DIR='$USER_RUNTIME' DBUS_SESSION_BUS_ADDRESS='unix:path=$USER_RUNTIME/bus' systemctl --user daemon-reload && XDG_RUNTIME_DIR='$USER_RUNTIME' DBUS_SESSION_BUS_ADDRESS='unix:path=$USER_RUNTIME/bus' systemctl --user enable ckb-rust-tray.service && XDG_RUNTIME_DIR='$USER_RUNTIME' DBUS_SESSION_BUS_ADDRESS='unix:path=$USER_RUNTIME/bus' systemctl --user restart ckb-rust-tray.service" || true
  fi
fi

echo "Reloading D-Bus and starting ckb-rust-daemon.service..."
systemctl reload dbus || true
systemctl daemon-reload
systemctl enable ckb-rust-daemon.service
systemctl restart ckb-rust-daemon.service

echo ""
echo "Done! Status:"
systemctl --no-pager --lines=5 status ckb-rust-daemon.service || true
