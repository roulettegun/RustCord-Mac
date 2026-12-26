#!/bin/sh
# Installs AirCord for you only (no root needed): the binary in ~/.local/bin
# (as both `rustcord` and `aircord` symlink), plus its entry and icon in the
# app menu and `discord://` handler. Run it again to update; AirCord also
# updates itself from then on (Settings > About), as it finds the binary it
# should replace in ~/.local/share/rustcord/install-path.
# `./install.sh --uninstall` removes it again.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
bin="${XDG_BIN_HOME:-$HOME/.local/bin}"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
icon="$data/icons/hicolor/256x256/apps/rustcord.png"
entry="$data/applications/rustcord.desktop"
record="$data/rustcord/install-path"

if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$bin/rustcord" "$bin/aircord" "$entry" "$icon" "$record"
    rmdir "$(dirname "$record")" 2>/dev/null || true
    echo "AirCord is uninstalled. Your settings and login stay in ~/.config/rustcord,"
    echo "~/.cache/rustcord and your keyring until you delete them."
    exit 0
fi

bus_names() {
    [ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ] || [ -S "${XDG_RUNTIME_DIR:-}/bus" ] || return 0
    for method in ListNames ListActivatableNames; do
        if command -v dbus-send >/dev/null 2>&1; then
            dbus-send --session --print-reply --dest=org.freedesktop.DBus /org/freedesktop/DBus "org.freedesktop.DBus.$method" 2>/dev/null || true
        elif command -v gdbus >/dev/null 2>&1; then
            gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus --method "org.freedesktop.DBus.$method" 2>/dev/null || true
        fi
    done
}

new_menu_folder=
[ -d "$(dirname "$entry")" ] || new_menu_folder=1

mkdir -p "$bin" "$(dirname "$icon")" "$(dirname "$entry")" "$(dirname "$record")"
install -m 755 "$here/rustcord" "$bin/.rustcord.new"
mv -f "$bin/.rustcord.new" "$bin/rustcord"
ln -sf "$bin/rustcord" "$bin/aircord"
printf '%s\n' "$bin/rustcord" > "$record"
install -m 644 "$here/rustcord.png" "$icon"
sed "s|^Exec=.*|Exec=\"$bin/rustcord\" %u|" "$here/rustcord.desktop" > "$entry"
chmod 644 "$entry"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q "$(dirname "$entry")" || true
command -v xdg-mime >/dev/null 2>&1 && xdg-mime default rustcord.desktop x-scheme-handler/discord 2>/dev/null || true

echo "AirCord is installed: find it in your app menu, or run $bin/aircord"
echo "It keeps itself up to date (turn that off in Settings > About)."
if [ -n "$new_menu_folder" ]; then
    echo "If it isn't in your app menu yet, log out and back in."
fi

names=$(bus_names)
if [ -n "$names" ] && ! printf '%s\n' "$names" | grep -q 'org\.freedesktop\.secrets'; then
    echo
    echo "No keyring is running, so AirCord can't save your login and will ask you to"
    echo "log in every time it starts. Install one, then log out and back in:"
    echo
    if command -v apt-get >/dev/null 2>&1; then
        echo "    sudo apt install gnome-keyring libpam-gnome-keyring"
    else
        echo "    GNOME Keyring (gnome-keyring) or KDE Wallet, from your package manager"
    fi
fi
