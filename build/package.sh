#!/usr/bin/env bash
# srcOS source package builder.
#
#   build/package.sh <name> <version> <source> <sha256|-> <kind>
#
# Called by build/build.sh for each line of build/packages/*.txt. The package
# is built in $SRCOS_SRC, installed with DESTDIR=$SRCOS_ROOTFS and
# prefix=$SRCOS_PREFIX, and recorded under /var/lib/srcos/packages.
#
# Kinds:
#   autotools   ./configure && make && make install
#   make        make && make install (PREFIX/DESTDIR passed)
#   cmake       cmake -S/-B && cmake --build && cmake --install
#   meson       meson setup && ninja && ninja install
#   cargo       cargo build --release; installs $SRCOS_CARGO_BINS
#   custom      runs $SRCOS_PACKAGE_SCRIPT, packages/scripts/<name>.sh, or
#               ./srcos-build.sh
#
# Environment:
#   SRCOS_ROOTFS      destination root (required)
#   SRCOS_PREFIX      install prefix inside the root (default /usr)
#   SRCOS_SRC         source/build tree (default <rootfs>/../src)
#   SRCOS_DL          downloads (default <rootfs>/../dl)
#   JOBS              parallelism
#   SRCOS_REBUILD=1   rebuild even if the receipt exists
set -euo pipefail

usage() {
    sed -n '2,25p' "$0" | sed 's/^# \{0,1\}//'
    exit 2
}

[ "$#" -eq 5 ] || usage

NAME=$1
VERSION=$2
SOURCE=$3
SHA256=$4
KIND=$5

: "${SRCOS_ROOTFS:?SRCOS_ROOTFS must be set}"
SRCOS_PREFIX=${SRCOS_PREFIX:-/usr}
SRCOS_SRC=${SRCOS_SRC:-$(cd "$SRCOS_ROOTFS/.." && pwd)/src}
SRCOS_DL=${SRCOS_DL:-$(cd "$SRCOS_ROOTFS/.." && pwd)/dl}
JOBS=${JOBS:-$(nproc 2>/dev/null || echo 2)}

say() { printf '    %s\n' "$*"; }
die() { printf '  package %s: %s\n' "$NAME" "$*" >&2; exit 1; }

require() {
    local tool
    for tool in "$@"; do
        command -v "$tool" >/dev/null 2>&1 || die "missing build tool '$tool'"
    done
}

receipt=$SRCOS_ROOTFS/var/lib/srcos/packages/$NAME.receipt
if [ -f "$receipt" ] && [ "${SRCOS_REBUILD:-0}" != "1" ]; then
    say "already installed ($(head -n1 "$receipt" 2>/dev/null || echo "$VERSION"))"
    exit 0
fi

mkdir -p "$SRCOS_SRC" "$SRCOS_DL" "$(dirname "$receipt")"
work=$SRCOS_SRC/$NAME-$VERSION

# --- fetch --------------------------------------------------------------
fetch() {
    local url=$1 dest=$2
    if [ -f "$dest" ]; then
        return 0
    fi
    say "download $url"
    curl -fL --retry 3 --connect-timeout 20 -o "$dest.part" "$url"
    mv "$dest.part" "$dest"
}

verify() {
    local file=$1
    if [ "$SHA256" = "-" ] || [ -z "$SHA256" ]; then
        say "warning: $NAME is not hash-pinned; set a sha256 in build/packages/"
        return 0
    fi
    if ! command -v sha256sum >/dev/null 2>&1; then
        die "sha256sum is required to verify $file"
    fi
    local actual
    actual=$(sha256sum "$file" | cut -d' ' -f1)
    [ "$actual" = "$SHA256" ] || die "sha256 mismatch for $file (expected $SHA256, got $actual)"
}

if [ ! -d "$work" ]; then
    case "$SOURCE" in
        http://*|https://*)
            archive=$SRCOS_DL/$(basename "${SOURCE%%\?*}")
            fetch "$SOURCE" "$archive"
            verify "$archive"
            say "extract $(basename "$archive")"
            mkdir -p "$work"
            tar -xf "$archive" -C "$work" --strip-components=1
            ;;
        file://*)
            src=${SOURCE#file://}
            if [ -d "$src" ]; then
                cp -a "$src/." "$work"
            else
                verify "$src"
                mkdir -p "$work"
                tar -xf "$src" -C "$work" --strip-components=1
            fi
            ;;
        *)
            [ -e "$SOURCE" ] || die "source not found: $SOURCE"
            if [ -d "$SOURCE" ]; then
                cp -a "$SOURCE/." "$work"
            else
                verify "$SOURCE"
                mkdir -p "$work"
                tar -xf "$SOURCE" -C "$work" --strip-components=1
            fi
            ;;
    esac
fi

cd "$work"

# Per-package build options, kept out of the manifest so the manifest stays a
# one-line-per-package inventory. Example: build/packages/env/systemd.env
#   SRCOS_MESON_ARGS="-Ddefault-dnssec=no -Dhwdb=false"
if [ -r "$(dirname "$0")/packages/env/$NAME.env" ]; then
    # shellcheck disable=SC1090
    . "$(dirname "$0")/packages/env/$NAME.env"
fi

# --- build --------------------------------------------------------------
export PREFIX=$SRCOS_PREFIX
export DESTDIR=$SRCOS_ROOTFS
export MAKEFLAGS="-j$JOBS"

build_and_install() {
    case "$KIND" in
        autotools)
            require make
            if [ ! -x ./configure ]; then
                die "kind=autotools but ./configure is missing"
            fi
            ./configure --prefix="$SRCOS_PREFIX" --disable-static \
                ${SRCOS_CONFIGURE_ARGS:-}
            make -j"$JOBS"
            make install DESTDIR="$SRCOS_ROOTFS"
            ;;
        make)
            require make
            # Hand-written Makefiles (zlib, zstd, iproute2) still need their
            # own configure step; run it when the tree ships one.
            if [ -x ./configure ] && [ ! -f Makefile ]; then
                ./configure --prefix="$SRCOS_PREFIX" ${SRCOS_CONFIGURE_ARGS:-}
            fi
            # Most hand-written Makefiles honour these; the ones that do not
            # install into $DESTDIR/$PREFIX anyway, which is what we want.
            make -j"$JOBS" PREFIX="$SRCOS_PREFIX"
            make install PREFIX="$SRCOS_PREFIX" DESTDIR="$SRCOS_ROOTFS"
            ;;
        cmake)
            require cmake
            cmake -S . -B build \
                -DCMAKE_BUILD_TYPE=Release \
                -DCMAKE_INSTALL_PREFIX="$SRCOS_PREFIX" \
                ${SRCOS_CMAKE_ARGS:-}
            cmake --build build -j"$JOBS"
            DESTDIR="$SRCOS_ROOTFS" cmake --install build
            ;;
        meson)
            require meson ninja
            meson setup build --prefix="$SRCOS_PREFIX" --buildtype=release \
                ${SRCOS_MESON_ARGS:-}
            ninja -C build
            DESTDIR="$SRCOS_ROOTFS" ninja -C build install
            ;;
        cargo)
            require cargo
            cargo build --release --locked ${SRCOS_CARGO_ARGS:-}
            local bin
            for bin in ${SRCOS_CARGO_BINS:-}; do
                install -D -m 0755 "target/release/$bin" \
                    "$SRCOS_ROOTFS$SRCOS_PREFIX/bin/$bin"
            done
            ;;
        custom)
            if [ -n "${SRCOS_PACKAGE_SCRIPT:-}" ]; then
                # shellcheck disable=SC2086
                bash "$SRCOS_PACKAGE_SCRIPT" "$work" "$SRCOS_ROOTFS" "$SRCOS_PREFIX"
            elif [ -x "$(dirname "$0")/packages/scripts/$NAME.sh" ]; then
                # Per-package build scripts live next to the manifest. glibc,
                # for example, refuses an in-tree build, which no generic kind
                # can express.
                bash "$(dirname "$0")/packages/scripts/$NAME.sh" \
                    "$work" "$SRCOS_ROOTFS" "$SRCOS_PREFIX"
            elif [ -x ./srcos-build.sh ]; then
                ./srcos-build.sh
            else
                die "kind=custom needs \$SRCOS_PACKAGE_SCRIPT, packages/scripts/$NAME.sh or ./srcos-build.sh"
            fi
            ;;
        *)
            die "unknown build kind '$KIND'"
            ;;
    esac
}
build_and_install

# --- record -------------------------------------------------------------
{
    printf '%s %s\n' "$NAME" "$VERSION"
    printf 'source   %s\n' "$SOURCE"
    printf 'sha256   %s\n' "$SHA256"
    printf 'kind     %s\n' "$KIND"
    printf 'prefix   %s\n' "$SRCOS_PREFIX"
    printf 'built    %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
} >"$receipt"

say "installed $NAME $VERSION"
