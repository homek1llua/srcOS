#!/usr/bin/env bash
# Install the Plasma desktop and the srcOS KDE integration into the rootfs.
#
# Plasma is not built by build/package.sh: its module graph is large, changes
# every release, and upstream already ships a build orchestrator. This script
# stages the result of that orchestrator into the image, then installs the
# pieces srcOS owns.
#
#   # one-time, on the build host
#   kde-builder --rc-file build/kde-builderrc --install-dir ~/kde/usr
#
#   # every image build
#   SRCOS_KDE_PREFIX=~/kde/usr ./build/build.sh desktop
#
# If SRCOS_KDE_PREFIX is unset the script skips the Plasma staging (useful for
# a headless or rescue image) but still installs the srcOS integration.
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
# shellcheck disable=SC1091
. "$HERE/config.env"

ROOTFS=${SRCOS_ROOTFS:-$SRCOS_BUILD_DIR/rootfs}
KDE_PREFIX=${SRCOS_KDE_PREFIX:-}

say() { printf '    %s\n' "$*"; }
warn() { printf '  ! %s\n' "$*" >&2; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

[ -d "$ROOTFS" ] || die "$ROOTFS does not exist: run './build/build.sh rootfs' first"

if [ -n "$KDE_PREFIX" ]; then
    [ -d "$KDE_PREFIX" ] || die "SRCOS_KDE_PREFIX=$KDE_PREFIX is not a directory"
    say "staging Plasma from $KDE_PREFIX"
    # -a preserves symlinks; the desktop relies on them heavily.
    cp -a "$KDE_PREFIX/." "$ROOTFS/"
elif [ "${SRCOS_REQUIRE_DESKTOP:-0}" = "1" ]; then
    die "SRCOS_REQUIRE_DESKTOP=1 but SRCOS_KDE_PREFIX is not set"
else
    warn "SRCOS_KDE_PREFIX not set: staging srcOS integration only, no Plasma"
fi

say "installing srcOS KDE integration"
install -d "$ROOTFS/usr/share/plasma/plasmoids" \
    "$ROOTFS/usr/share/kwin/scripts" \
    "$ROOTFS/usr/share/mime/packages" \
    "$ROOTFS/usr/share/icons/hicolor/scalable/apps" \
    "$ROOTFS/usr/share/applications" \
    "$ROOTFS/etc/xdg"

cp -a "$ROOT/integrations/kde/plasmoid/org.srcos.launcher" \
    "$ROOTFS/usr/share/plasma/plasmoids/"
cp -a "$ROOT/integrations/kde/kwin/srcos-badge" \
    "$ROOTFS/usr/share/kwin/scripts/"
install -m 0644 "$ROOT/integrations/kde/desktop/srcos-handlers.desktop" \
    "$ROOTFS/usr/share/applications/srcos-handlers.desktop"
install -m 0644 "$ROOT/integrations/kde/desktop/srcos-mime.xml" \
    "$ROOTFS/usr/share/mime/packages/srcos.xml"
install -m 0644 "$ROOT/integrations/kde/icons/srcos.svg" \
    "$ROOTFS/usr/share/icons/hicolor/scalable/apps/srcos.svg"

# System-wide default associations. A user's mimeapps.list still wins.
install -m 0644 "$ROOT/integrations/kde/desktop/srcos-mimeapps.list" \
    "$ROOTFS/etc/xdg/mimeapps.list"

# Enable the KWin script for every new user. KWin 6 reads [Plugins] from
# kwinrc; if the key is unknown to an older KWin it is ignored.
cat >"$ROOTFS/etc/xdg/kwinrc" <<'EOF'
[Plugins]
srcos-badgeEnabled=true
EOF

# A Wayland session by default; the X11 session stays available as a fallback.
install -d "$ROOTFS/etc/sddm.conf.d"
cat >"$ROOTFS/etc/sddm.conf.d/10-srcos.conf" <<'EOF'
[General]
DisplayServer=wayland
HaltCommand=/usr/bin/systemctl poweroff
RebootCommand=/usr/bin/systemctl reboot

[Theme]
Current=breeze
EOF

say "desktop ready"
