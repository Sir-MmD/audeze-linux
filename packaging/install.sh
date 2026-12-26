#!/bin/sh
# Installs the app for everyone on this computer, or removes it with --uninstall.
# Works in an unpacked release, and in the source folder after `cargo build --release`.
set -eu
bin=/usr/local/bin/audeze-app
desktop=/usr/local/share/applications/audeze-app.desktop
icon=/usr/local/share/icons/hicolor/256x256/apps/audeze-app.png
rules=/etc/udev/rules.d/70-audeze-app.rules

if [ "$(id -u)" != 0 ]; then
    echo "Please run this with sudo." >&2
    exit 1
fi
if [ "${1:-}" = --uninstall ]; then
    rm -f "$bin" "$desktop" "$icon" "$rules"
    echo "Removed. Each user's settings are still in ~/.config/audeze-linux."
    exit
fi

here=$(dirname "$(readlink -f "$0")")
program=$here/audeze-app
picture=$here/audeze-app.png
if [ ! -f "$program" ]; then
    program=$here/../target/release/audeze-app
    picture=$here/../assets/free/icon.png
fi
install -Dm755 "$program" "$bin"
install -Dm644 "$here/audeze-app.desktop" "$desktop"
install -Dm644 "$picture" "$icon"
install -Dm644 "$here/70-audeze-app.rules" "$rules"
udevadm control --reload || true
echo "Installed. Now unplug the dongle and plug it back in."
