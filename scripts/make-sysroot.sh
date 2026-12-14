#!/usr/bin/env bash
# Build an immutable foreign-distro sysroot for srcOS.
#
# A Linux binary from Debian, Ubuntu, Arch or Alpine needs that distro's
# loader and libraries at the absolute paths it was linked against. This script
# downloads the distro's own root filesystem, trims the parts a runtime never
# uses, and installs it under:
#
#   /opt/srcOS/sysroots/<distro>-<release>/
#
# That directory becomes the read-only lower layer of every app installed with
# `--distro <distro>-<release>`. Nothing here modifies a shared sysroot after it
# is installed; rebuilding requires --force.
#
# Usage:
#   scripts/make-sysroot.sh debian:bookworm
#   scripts/make-sysroot.sh arch:latest --dest "$ROOTFS/opt/srcOS/sysroots"
#   scripts/make-sysroot.sh alpine:latest --print-url
#
# Environment:
#   SRCOS_PREFIX             install root (default /opt/srcOS)
#   SRCOS_SYSROOT_URL        override the download URL
#   SRCOS_SYSROOT_SHA256     expected tarball hash (strongly recommended)
#   SRCOS_SYSROOT_NO_STRIP=1 keep docs/man/cache (debugging)
#
# Supported distro ids:
#   debian:bookworm | debian:trixie | debian:bullseye
#   ubuntu:noble | ubuntu:jammy
#   arch:latest
#   alpine:latest
#
# NixOS is not a rootfs tarball; point SRCOS_SYSROOT_URL at a prepared Nix
# closure instead. Fedora/openSUSE are not wired up yet.

set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
PREFIX=${SRCOS_PREFIX:-/opt/srcOS}
DEST_ROOT=$PREFIX/sysroots
PRINT_URL=0
FORCE=0

say() { printf 'make-sysroot: %s\n' "$*"; }
die() { printf 'make-sysroot: error: %s\n' "$*" >&2; exit 1; }
warn() { printf 'make-sysroot: warning: %s\n' "$*" >&2; }

usage() {
    cat <<'EOF'
Usage: scripts/make-sysroot.sh <distro:release> [--dest DIR] [--force] [--print-url]

Install a foreign distro's runtime filesystem under
/opt/srcOS/sysroots/<distro>-<release> so Linux apps can use it as an
immutable lower layer.

Supported:
  debian:bookworm  debian:trixie  debian:bullseye
  ubuntu:noble     ubuntu:jammy
  arch:latest      alpine:latest

Environment:
  SRCOS_PREFIX           install root (default /opt/srcOS)
  SRCOS_SYSROOT_URL      override the download URL
  SRCOS_SYSROOT_SHA256   expected tarball hash (recommended)
  SRCOS_SYSROOT_NO_STRIP=1  keep docs/man/cache

Examples:
  scripts/make-sysroot.sh debian:bookworm
  scripts/make-sysroot.sh arch:latest --dest build/out/rootfs/opt/srcOS/sysroots
EOF
    exit 2
}

[ $# -ge 1 ] || usage
case "$1" in
    -h|--help) usage ;;
esac
DISTRO=$1
shift
while [ $# -gt 0 ]; do
    case "$1" in
        --dest) DEST_ROOT=${2:?--dest needs a path}; shift 2 ;;
        --force) FORCE=1; shift ;;
        --print-url) PRINT_URL=1; shift ;;
        -h|--help) usage ;;
        *) die "unknown argument: $1" ;;
    esac
done

command -v curl >/dev/null 2>&1 || die "curl is required"
command -v tar >/dev/null 2>&1 || die "tar is required"
command -v sha256sum >/dev/null 2>&1 || die "sha256sum is required"

# ---------------------------------------------------------------------------
# Where each distro publishes its root filesystem
# ---------------------------------------------------------------------------

# Debian publishes its root filesystems as OCI blobs in the debuerreotype
# artifacts repository. The retired bookworm/rootfs.tar.xz path is a 404;
# oci/blobs/rootfs.tar.gz is the current location.
debian_url() {
    printf 'https://raw.githubusercontent.com/debuerreotype/docker-debian-artifacts/dist-amd64/%s/slim/oci/blobs/rootfs.tar.gz' "$1"
}

# Ubuntu's base cloud images live under cdimage. The exact patch release moves,
# so resolve the first matching tarball from the directory listing.
ubuntu_url() {
    local rel=$1 base first
    base="https://cdimage.ubuntu.com/ubuntu-base/releases/$rel/release/"
    first=$(curl -fsSL "$base" | grep -oE 'ubuntu-base-[0-9.]+-base-amd64\.tar\.gz' | sort -Vu | tail -n1) \
        || die "cannot list $base"
    [ -n "$first" ] || die "no ubuntu-base tarball under $base"
    printf '%s%s' "$base" "$first"
}

# Alpine ships minirootfs images; musl loader lives at /lib/ld-musl-x86_64.so.1.
alpine_url() {
    local base first
    base="https://dl-cdn.alpinelinux.org/alpine/latest-stable/releases/x86_64/"
    first=$(curl -fsSL "$base" | grep -oE 'alpine-minirootfs-[0-9.]+-x86_64\.tar\.gz' | sort -Vu | tail -n1) \
        || die "cannot list $base"
    [ -n "$first" ] || die "no alpine-minirootfs tarball under $base"
    printf '%s%s' "$base" "$first"
}

# An explicit URL always wins, and lets an unsupported distro (NixOS, a
# vendor rootfs) be installed from a prepared tarball.
if [ -n "${SRCOS_SYSROOT_URL:-}" ]; then
    URL=$SRCOS_SYSROOT_URL
else
    case "$DISTRO" in
        debian:bookworm|debian:trixie|debian:bullseye)
            URL=$(debian_url "${DISTRO#debian:}") ;;
        ubuntu:noble|ubuntu:jammy)
            URL=$(ubuntu_url "${DISTRO#ubuntu:}") ;;
        arch:latest)
            URL="https://geo.mirror.pkgbuild.com/iso/latest/archlinux-bootstrap-x86_64.tar.zst" ;;
        alpine:latest)
            URL=$(alpine_url) ;;
        nixos:*)
            die "NixOS has no rootfs tarball; set SRCOS_SYSROOT_URL to a prepared closure" ;;
        *)
            die "unsupported distro '$DISTRO' (see --help)" ;;
    esac
fi

if [ "$PRINT_URL" = "1" ]; then
    printf '%s\n' "$URL"
    exit 0
fi

DEST=$DEST_ROOT/$(printf '%s' "$DISTRO" | tr ':' '-')
if [ -e "$DEST" ] && [ "$FORCE" != "1" ]; then
    die "$DEST already exists (use --force to rebuild it)"
fi

say "distro  $DISTRO"
say "source  $URL"
say "dest    $DEST"

TMP=$(mktemp -d "${TMPDIR:-/tmp}/srcos-sysroot.XXXXXX")
trap 'rm -rf "$TMP"' EXIT
TARBALL=$TMP/rootfs.tar

say "downloading"
curl -fL --retry 3 --connect-timeout 20 -o "$TARBALL.part" "$URL"
mv "$TARBALL.part" "$TARBALL"

if [ -n "${SRCOS_SYSROOT_SHA256:-}" ]; then
    say "verifying sha256"
    printf '%s  %s\n' "$SRCOS_SYSROOT_SHA256" "$TARBALL" | sha256sum -c - >/dev/null \
        || die "sha256 mismatch for $URL"
else
    warn "SRCOS_SYSROOT_SHA256 is unset; the download is not verified"
fi

say "extracting"
mkdir -p "$TMP/tree"
case "$URL" in
    *.tar.zst|*.tzst) tar --zstd -xf "$TARBALL" -C "$TMP/tree" ;;
    *.tar.xz|*.txz)   tar -xJf "$TARBALL" -C "$TMP/tree" ;;
    *.tar.gz|*.tgz)   tar -xzf "$TARBALL" -C "$TMP/tree" ;;
    *) die "unknown archive type: $URL" ;;
esac

# Arch's bootstrap tarball extracts to root.x86_64/; flatten a single wrapper
# directory so the result is a normal root.
TREE=$TMP/tree
entries=("$TREE"/*)
if [ "${#entries[@]}" -eq 1 ] && [ -d "${entries[0]}/usr" ]; then
    TREE=${entries[0]}
fi

[ -d "$TREE/etc" ] || die "extracted tree does not look like a rootfs (no /etc)"
[ -d "$TREE/usr" ] || die "extracted tree does not look like a rootfs (no /usr)"
if [ ! -e "$TREE/lib64/ld-linux-x86-64.so.2" ] \
    && [ ! -e "$TREE/lib/ld-linux-x86-64.so.2" ] \
    && [ ! -e "$TREE/lib/ld-musl-x86_64.so.1" ]; then
    die "no x86_64 dynamic loader in $DISTRO (unsupported architecture?)"
fi

# Device nodes are created by the running system, never shipped in a sysroot.
rm -rf "$TREE/dev" "$TREE/proc" "$TREE/sys" "$TREE/tmp"
mkdir -p "$TREE/dev" "$TREE/proc" "$TREE/sys" "$TREE/tmp"
chmod 1777 "$TREE/tmp"

if [ "${SRCOS_SYSROOT_NO_STRIP:-0}" != "1" ]; then
    say "trimming documentation, headers and caches"
    for d in \
        usr/share/doc usr/share/man usr/share/info usr/share/gtk-doc \
        usr/include usr/src var/cache var/log var/tmp
    do
        rm -rf "${TREE:?}/$d"
    done
    mkdir -p "$TREE/usr/share" "$TREE/var"
fi

# Record provenance inside the sysroot so `srcos-runtime doctor` and bug
# reports can tell where a libc came from.
mkdir -p "$TREE/etc/srcos"
{
    printf 'distro=%s\n' "$DISTRO"
    printf 'source=%s\n' "$URL"
    printf 'sha256=%s\n' "$(sha256sum "$TARBALL" | cut -d' ' -f1)"
    printf 'built=%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
} > "$TREE/etc/srcos/sysroot.conf"

mkdir -p "$(dirname "$DEST")"
if [ -e "$DEST" ]; then
    rm -rf "$DEST"
fi
# Same filesystem as the final location, so the rename is atomic.
STAGE=$DEST_ROOT/.stage-$(printf '%s' "$DISTRO" | tr ':' '-')-$$
trap 'rm -rf "$TMP" "$STAGE"' EXIT
mkdir -p "$STAGE"
cp -a "$TREE"/. "$STAGE"/
mv "$STAGE" "$DEST"

size=$(du -sh "$DEST" 2>/dev/null | cut -f1 || printf '?')
say "installed $DEST ($size)"
say "apps can now use: --distro $DISTRO"
