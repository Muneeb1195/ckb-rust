#!/usr/bin/env bash
set -euo pipefail

if [[ "$EUID" -ne 0 ]]; then
  echo "Please run with sudo: sudo $0 [--purge]" >&2
  exit 1
fi

PURGE=false
if [[ "${1:-}" == "--purge" ]]; then
  PURGE=true
fi

echo "Stopping and disabling ckb-rust-daemon.service..."
systemctl disable --now ckb-rust-daemon.service 2>/dev/null || true

TARGET_USER="${SUDO_USER:-}"
if [[ -n "$TARGET_USER" && "$TARGET_USER" != "root" ]]; then
  USER_HOME="$(getent passwd "$TARGET_USER" | cut -d: -f6)"
  USER_UID="$(id -u "$TARGET_USER")"
  USER_RUNTIME="/run/user/$USER_UID"

  echo "Stopping and disabling ckb-rust-tray.service for $TARGET_USER..."
  if [[ -d "$USER_RUNTIME" ]]; then
    su - "$TARGET_USER" -c "XDG_RUNTIME_DIR='$USER_RUNTIME' DBUS_SESSION_BUS_ADDRESS='unix:path=$USER_RUNTIME/bus' systemctl --user disable --now ckb-rust-tray.service" 2>/dev/null || true
  fi
  rm -f "$USER_HOME/.config/systemd/user/ckb-rust-tray.service"
  if [[ -d "$USER_RUNTIME" ]]; then
    su - "$TARGET_USER" -c "XDG_RUNTIME_DIR='$USER_RUNTIME' DBUS_SESSION_BUS_ADDRESS='unix:path=$USER_RUNTIME/bus' systemctl --user daemon-reload" 2>/dev/null || true
  fi
fi

echo "Removing installed binaries, units, D-Bus policy, and desktop entry..."
rm -f /usr/local/bin/ckb-rust-daemon
rm -f /usr/local/bin/ckb-rust
rm -f /usr/local/bin/ckb-rust-gui
rm -f /usr/local/share/applications/ckb-rust.desktop
rm -f /etc/dbus-1/system.d/org.ckb.Rust.Daemon.conf
rm -f /etc/systemd/system/ckb-rust-daemon.service

echo "Reloading D-Bus and systemd..."
systemctl reload dbus || true
systemctl daemon-reload

if [[ "$PURGE" == true ]]; then
  echo "Purging /var/lib/ckb-rust/..."
  rm -rf /var/lib/ckb-rust
  echo "Uninstall complete (state and profiles purged)."
else
  echo "Uninstall complete. Saved profiles and state were kept in /var/lib/ckb-rust/."
  echo "Run with --purge to remove /var/lib/ckb-rust/ as well."
fi
