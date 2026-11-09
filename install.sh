#!/bin/bash
# Installs the tablet-mode switch for the current user, and its Plasma widget if Plasma is
# installed. Safe to run again.
set -euo pipefail

here=$(dirname "$(realpath "$0")")
units=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user

if [[ ! -w /dev/uinput ]]; then
    echo "warning: /dev/uinput isn't writable; add yourself to the input group" >&2
fi

cargo build --release --manifest-path "$here/Cargo.toml"
install -Dm755 "$here/target/release/yoga-book-modes" "$HOME/.local/bin/yoga-book-modes"

mkdir -p "$units"
install -m644 "$here/systemd/yoga-book-modes-tablet-switch.service" "$units/"
systemctl --user daemon-reload
systemctl --user enable yoga-book-modes-tablet-switch.service
systemctl --user restart yoga-book-modes-tablet-switch.service

if command -v kpackagetool6 >/dev/null; then
    kpackagetool6 --type Plasma/Applet --upgrade "$here/plasma/applet" &>/dev/null ||
        kpackagetool6 --type Plasma/Applet --install "$here/plasma/applet"
    echo "widget installed: add it with the system tray's \"Configure System Tray…\" > Entries"
    echo "(restart plasmashell if it was already shown: systemctl --user restart plasma-plasmashell)"
fi
echo "done; logs: journalctl --user -u yoga-book-modes-tablet-switch"
