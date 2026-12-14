#!/usr/bin/env bash
# Install the srcOS KDE integration on a running srcOS (or KDE) host.
#
#   ./install.sh              user pieces: plasmoid, KWin script, handlers,
#                             icon, MIME associations, user units
#   sudo ./install.sh --system
#                             system pieces: /opt/srcOS/bin wrappers, the D-Bus
#                             interface, the shared MIME type package
#
# The script is idempotent: run it after every upgrade.
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
MODE=user
if [ "${1:-}" = "--system" ]; then
    MODE=system
elif [ "${1:-}" = "--help" ] || [ "${1:-}" = "-h" ]; then
    sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'
    exit 0
fi

SRCOS_ROOT=${SRCOS_ROOT:-/opt/srcOS}
DATA=${XDG_DATA_HOME:-"$HOME/.local/share"}
CONFIG=${XDG_CONFIG_HOME:-"$HOME/.config"}
KPKG=${KPKG:-kpackagetool6}

say() { printf '  %s\n' "$*"; }
warn() { printf '  ! %s\n' "$*" >&2; }

install_file() {
    # install_file <mode> <src> <dst>
    install -D -m "$1" "$2" "$3"
    say "$3"
}

system_mode() {
    echo "srcOS KDE integration: system files"
    install_file 0755 "$HERE/../shared/srcos-open" "$SRCOS_ROOT/bin/srcos-open"
    install_file 0755 "$HERE/../darling/srcos-darling" "$SRCOS_ROOT/bin/srcos-darling"
    install_file 0755 "$HERE/../waydroid/srcos-waydroid" "$SRCOS_ROOT/bin/srcos-waydroid"
    install_file 0644 "$HERE/../shared/org.srcos.Session1.xml" \
        "/usr/share/dbus-1/interfaces/org.srcos.Session1.xml"
    install_file 0644 "$HERE/desktop/srcos-mime.xml" "/usr/share/mime/packages/srcos.xml"
    install_file 0644 "$HERE/icons/srcos.svg" "/usr/share/icons/hicolor/scalable/apps/srcos.svg"
    if command -v update-mime-database >/dev/null 2>&1; then
        update-mime-database /usr/share/mime || warn "update-mime-database failed"
    fi
    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -q /usr/share/icons/hicolor || true
    fi
    echo "done. Re-run without --system for the per-user desktop pieces."
}

user_mode() {
    echo "srcOS KDE integration: user files"

    install_file 0755 "$HERE/../shared/srcos-open" "$DATA/srcos/bin/srcos-open"
    install_file 0644 "$HERE/desktop/srcos-handlers.desktop" \
        "$DATA/applications/srcos-handlers.desktop"
    install_file 0644 "$HERE/desktop/srcos-mimeapps.list" \
        "$DATA/applications/mimeapps.list"
    install_file 0644 "$HERE/icons/srcos.svg" \
        "$DATA/icons/hicolor/scalable/apps/srcos.svg"
    install_file 0644 "$HERE/../shared/srcosd.service" "$CONFIG/systemd/user/srcosd.service"
    install_file 0644 "$HERE/../waydroid/srcos-waydroid.service" \
        "$CONFIG/systemd/user/srcos-waydroid.service"

    if command -v xdg-mime >/dev/null 2>&1; then
        xdg-mime default srcos-handlers.desktop \
            application/x-ms-dos-executable \
            application/vnd.microsoft.portable-executable \
            application/x-mach-binary \
            application/vnd.android.package-archive \
            application/x-srcos-app \
            x-scheme-handler/srcos || warn "xdg-mime could not set every association"
        say "MIME defaults for PE, Mach-O, APK, .srcapp and srcos://"
    else
        warn "xdg-mime missing; install desktop/srcos-mimeapps.list manually"
    fi

    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "$DATA/applications" || true
    fi

    if command -v "$KPKG" >/dev/null 2>&1; then
        for package in \
            "Plasma/Applet:$HERE/plasmoid/org.srcos.launcher" \
            "KWin/Script:$HERE/kwin/srcos-badge"
        do
            type=${package%%:*}
            path=${package#*:}
            if ! "$KPKG" --type "$type" --upgrade "$path" >/dev/null 2>&1; then
                "$KPKG" --type "$type" --install "$path" >/dev/null
            fi
            say "package $type $(basename "$path")"
        done
    else
        warn "$KPKG missing; install the plasmoid and KWin script by hand"
    fi

    if command -v kwriteconfig6 >/dev/null 2>&1; then
        kwriteconfig6 --file kwinrc --group Plugins --key srcos-badgeEnabled true
        say "enabled KWin script srcos-badge"
        if command -v qdbus6 >/dev/null 2>&1; then
            qdbus6 org.kde.KWin /KWin reconfigure >/dev/null 2>&1 || true
        elif command -v qdbus >/dev/null 2>&1; then
            qdbus org.kde.KWin /KWin reconfigure >/dev/null 2>&1 || true
        fi
    else
        warn "kwriteconfig6 missing; enable 'srcOS Window Bindings' in System Settings > KWin Scripts"
    fi

    if [ ! -x "$SRCOS_ROOT/bin/srcos-open" ]; then
        warn "$SRCOS_ROOT/bin/srcos-open is missing: run 'sudo $0 --system' first"
    fi
    echo
    echo "Add the 'srcOS Apps' widget from the panel's Add Widgets dialog."
    echo "Enable the Android runtime with: systemctl --user enable --now srcos-waydroid.service"
}

case "$MODE" in
    system) system_mode ;;
    user) user_mode ;;
esac
