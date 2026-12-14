#!/usr/bin/env bash
# Build the srcOS C library from upstream glibc source.
#
# package.sh calls this as:
#   packages/scripts/glibc.sh <work> <rootfs> <prefix>
#
# glibc refuses an in-tree build, so this is a `custom` package rather than the
# generic `autotools` kind. Everything is installed under <rootfs>; the build
# host's libc is only used to *compile* it.
#
# The loader and the shared libraries go to /lib64 so the interpreter path
# emitted by the host toolchain (`/lib64/ld-linux-x86-64.so.2`) works both
# inside the image and inside every per-app sysroot. /usr/lib holds the
# development files and the libraries srcOS packages install themselves; the
# rootfs post-pass runs ldconfig so those are findable.
set -euo pipefail

WORK=${1:?usage: glibc.sh <work> <rootfs> <prefix>}
ROOTFS=${2:?usage: glibc.sh <work> <rootfs> <prefix>}
PREFIX=${3:-/usr}
JOBS=${JOBS:-$(nproc 2>/dev/null || echo 2)}

say() { printf '    %s\n' "$*"; }
die() { printf '  package glibc: %s\n' "$*" >&2; exit 1; }

[ -x "$WORK/configure" ] || die "$WORK/configure is missing"
mkdir -p "$ROOTFS/lib64" "$ROOTFS/usr/lib" "$ROOTFS/etc/ld.so.conf.d"

BUILD=$WORK/build-srcos
mkdir -p "$BUILD"
cd "$BUILD"

if [ ! -f config.status ]; then
    say "configuring glibc (prefix=$PREFIX, libdir=/lib64)"
    # --enable-kernel matches the shipping kernel in build/config.env. A lower
    # value would pull in compatibility code for kernels srcOS never runs.
    "$WORK/configure" \
        --prefix="$PREFIX" \
        --libdir=/lib64 \
        --libexecdir=/lib64 \
        --enable-kernel="${SRCOS_GLIBC_KERNEL:-6.12}" \
        --disable-profile \
        --disable-werror \
        --disable-nscd \
        ${SRCOS_GLIBC_CONFIGURE_ARGS:-}
else
    say "reusing glibc build tree"
fi

say "building glibc with $JOBS jobs"
make -j"$JOBS"
say "installing glibc into $ROOTFS"
make install DESTDIR="$ROOTFS"

# glibc's configure chooses where the runtime loader and shared objects go
# (libdir vs the "slibdir" Makefile variable). If it chose /usr/lib, mirror
# them into /lib64, the path the toolchain puts in PT_INTERP and the first
# entry in the loader's built-in search path.
if [ ! -e "$ROOTFS/lib64/ld-linux-x86-64.so.2" ] \
    || [ ! -e "$ROOTFS/lib64/libc.so.6" ]; then
    src=$(find "$ROOTFS" -name 'libc.so.6' -type f | head -n1)
    [ -n "$src" ] || die "install produced no libc.so.6"
    srcdir=$(dirname "$src")
    mkdir -p "$ROOTFS/lib64"
    say "mirroring runtime libraries from $srcdir to /lib64"
    for so in "$srcdir"/*.so*; do
        [ -e "$so" ] || continue
        rel=${srcdir#"$ROOTFS"}
        ln -sfn "../${rel#/}/$(basename "$so")" \
            "$ROOTFS/lib64/$(basename "$so")"
    done
fi

[ -e "$ROOTFS/lib64/ld-linux-x86-64.so.2" ] \
    || die "install did not produce /lib64/ld-linux-x86-64.so.2"

# ld.so reads these when the cache is missing or stale. The rootfs post-pass
# regenerates /etc/ld.so.cache once every package is installed.
if [ ! -e "$ROOTFS/etc/ld.so.conf" ]; then
    printf 'include /etc/ld.so.conf.d/*.conf\n' >"$ROOTFS/etc/ld.so.conf"
fi
{
    printf '# srcOS native library paths\n'
    printf '/lib64\n'
    printf '/usr/lib\n'
} >"$ROOTFS/etc/ld.so.conf.d/srcos.conf"

say "installed glibc $(sed -n 's/^#define VERSION "\(.*\)"/\1/p' "$WORK/version.h" | head -n1)"
