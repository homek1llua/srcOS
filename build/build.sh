#!/usr/bin/env bash
# srcOS image builder.
#
#   ./build/build.sh check      show which host tools are missing
#   ./build/build.sh kernel     build the Linux kernel + srcOS config
#   ./build/build.sh rootfs     assemble the root filesystem (packages + srcOS)
#   ./build/build.sh sysroots   install foreign-distro runtime sysroots
#   ./build/build.sh desktop    stage Plasma + the srcOS KDE integration
#   ./build/build.sh initramfs  build the live initramfs
#   ./build/build.sh iso        produce dist/srcOS-<version>-<arch>.iso
#   ./build/build.sh all        kernel + rootfs + sysroots + desktop + initramfs + iso
#   ./build/build.sh clean      remove build/out and dist
#
# This script runs on a Linux build host. It deliberately does not try to run
# on Windows: the kernel and userland are built with a Linux toolchain.
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
# shellcheck disable=SC1091
. "$HERE/config.env"

BUILD=${SRCOS_BUILD_DIR}
ROOTFS=$BUILD/rootfs
DIST=${SRCOS_DIST_DIR}
SRC=$BUILD/src
DL=$BUILD/dl
KERNEL_SRC=$SRC/linux-$LINUX_VERSION
ISO_ROOT=$BUILD/iso-root
INITRAMFS=$BUILD/initramfs

export SRCOS_ROOTFS=$ROOTFS
export SRCOS_SRC=$SRC
export SRCOS_DL=$DL
export SRCOS_BUILD_DIR=$BUILD

say() { printf '\n==> %s\n' "$*"; }
note() { printf '    %s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

need() {
    local missing=()
    for tool in "$@"; do
        command -v "$tool" >/dev/null 2>&1 || missing+=("$tool")
    done
    if [ "${#missing[@]}" -gt 0 ]; then
        die "missing host tool(s): ${missing[*]}"
    fi
}

fetch() {
    # fetch <url> <dest>
    local url=$1 dest=$2
    if [ -f "$dest" ]; then
        return 0
    fi
    mkdir -p "$(dirname "$dest")"
    note "download $url"
    curl -fL --retry 3 --connect-timeout 20 -o "$dest.part" "$url"
    mv "$dest.part" "$dest"
}

cmd_check() {
    local want=(git make gcc ld bc flex bison gawk perl python3 \
                curl tar xz bzip2 zstd cpio xorriso mksquashfs \
                cmake ninja pkg-config patch busybox cargo rustc sha256sum)
    say "host tools"
    local missing=()
    for tool in "${want[@]}"; do
        if command -v "$tool" >/dev/null 2>&1; then
            printf '  ok      %-12s %s\n' "$tool" "$(command -v "$tool")"
        else
            printf '  MISSING %-12s\n' "$tool"
            missing+=("$tool")
        fi
    done
    say "boot loader files"
    if [ -d "$LIMINE_DIR" ] && [ -f "$LIMINE_DIR/limine-bios-cd.bin" ]; then
        note "$LIMINE_DIR (limine $LIMINE_VERSION)"
    else
        note "missing: set LIMINE_DIR (e.g. pacman -S limine / apt install limine)"
    fi
    if [ "${#missing[@]}" -gt 0 ]; then
        die "install the missing tools before building"
    fi
    note "all required tools present"
}

apply_patches() {
    local dir=$1
    local applied=0
    shopt -s nullglob
    for patch in "$HERE"/kernel/patches/*.patch; do
        note "patch $(basename "$patch")"
        patch -d "$dir" -p1 --forward <"$patch"
        applied=$((applied + 1))
    done
    shopt -u nullglob
    note "$applied srcOS patch(es) applied"
}

cmd_kernel() {
    need git make gcc bc flex bison perl tar xz
    mkdir -p "$SRC" "$DL" "$ROOTFS/boot"

    local tarball=$DL/linux-$LINUX_VERSION.tar.xz
    local series=${LINUX_VERSION%%.*}
    fetch "https://cdn.kernel.org/pub/linux/kernel/v$series.x/linux-$LINUX_VERSION.tar.xz" "$tarball"
    if [ ! -d "$KERNEL_SRC" ]; then
        tar -C "$SRC" -xf "$tarball"
    fi

    apply_patches "$KERNEL_SRC"

    say "configuring linux $LINUX_VERSION (x86_64_defconfig + srcOS.fragment)"
    make -C "$KERNEL_SRC" ARCH=x86_64 x86_64_defconfig >/dev/null
    "$KERNEL_SRC/scripts/kconfig/merge_config.sh" -m -O "$KERNEL_SRC" \
        "$KERNEL_SRC/.config" "$HERE/kernel/srcOS.fragment" >/dev/null
    make -C "$KERNEL_SRC" ARCH=x86_64 olddefconfig >/dev/null

    say "building kernel with $JOBS jobs"
    # GCC 14+ defaults to gnu23 and also turns unterminated-string-initialization
    # into a hard error on some 6.12.x ACPICA headers. Pin the C dialect for all
    # target compilation (including EFI stub, which ignores KCFLAGS) and keep
    # warnings from breaking a known-good upstream kernel release.
    make -C "$KERNEL_SRC" ARCH=x86_64 -j"$JOBS" WERROR=0 \
        CC="gcc -std=gnu11" \
        KCFLAGS='-Wno-error=unterminated-string-initialization' \
        bzImage modules
    install -D -m 0644 "$KERNEL_SRC/arch/x86/boot/bzImage" "$ROOTFS/boot/vmlinuz-srcos"
    make -C "$KERNEL_SRC" ARCH=x86_64 INSTALL_MOD_PATH="$ROOTFS" modules_install >/dev/null
    note "installed $ROOTFS/boot/vmlinuz-srcos"
}

rootfs_skeleton() {
    say "root filesystem skeleton"
    local d
    for d in boot dev etc home proc run sys tmp usr var root \
             opt/srcOS/bin opt/srcOS/libexec opt/srcOS/sysroots opt/srcOS/base \
             opt/srcOS/personalities opt/srcOS/abi opt/srcOS/share/doc \
             usr/lib/systemd/system-preset usr/lib/sysusers.d usr/lib/tmpfiles.d \
             var/lib var/log var/cache home/user; do
        mkdir -p "$ROOTFS/$d"
    done
    chmod 1777 "$ROOTFS/tmp"
    chmod 700 "$ROOTFS/root"
    chmod 755 "$ROOTFS/home/user"

    # usr-merge: every modern distro presents /bin, /sbin and /lib as symlinks
    # into /usr, and a lot of software hardcodes those paths. /lib64 stays a
    # real directory because the loader lives there.
    local link
    for link in bin sbin lib; do
        if [ ! -e "$ROOTFS/$link" ] && [ ! -L "$ROOTFS/$link" ]; then
            ln -s "usr/$link" "$ROOTFS/$link"
        fi
    done
    if [ ! -e "$ROOTFS/usr/lib64" ] && [ ! -L "$ROOTFS/usr/lib64" ]; then
        ln -s ../lib64 "$ROOTFS/usr/lib64"
    fi

    write_os_release
    install -m 0644 "$HERE/rootfs/usr/lib/systemd/system-preset/30-srcos.preset" \
        "$ROOTFS/usr/lib/systemd/system-preset/30-srcos.preset"
    install -m 0644 "$HERE/rootfs/usr/lib/sysusers.d/10-srcos.conf" \
        "$ROOTFS/usr/lib/sysusers.d/10-srcos.conf"
    install -m 0644 "$HERE/rootfs/usr/lib/tmpfiles.d/10-srcos.conf" \
        "$ROOTFS/usr/lib/tmpfiles.d/10-srcos.conf"
    install -m 0644 "$HERE/rootfs/etc/motd" "$ROOTFS/etc/motd"

    mkdir -p "$ROOTFS/etc/srcos"
    install -m 0644 "$ROOT/integrations/darling/darling.conf" "$ROOTFS/etc/srcos/darling.conf"
    install -m 0644 "$ROOT/integrations/waydroid/waydroid.conf" "$ROOTFS/etc/srcos/waydroid.conf"

    if [ ! -f "$ROOTFS/etc/machine-id" ]; then
        : >"$ROOTFS/etc/machine-id"
    fi
}

write_os_release() {
    mkdir -p "$ROOTFS/etc" "$ROOTFS/usr/lib"
    local body
    body=$(cat <<EOF
NAME="srcOS"
ID=srcos
ID_LIKE=linux
VERSION="${SRCOS_VERSION} (${SRCOS_CODENAME})"
VERSION_ID="${SRCOS_VERSION}"
VERSION_CODENAME=${SRCOS_CODENAME}
PRETTY_NAME="srcOS ${SRCOS_VERSION} (${SRCOS_CODENAME})"
HOME_URL="https://srcos.example/"
BUG_REPORT_URL="https://srcos.example/issues"
DOCUMENTATION_URL="https://srcos.example/docs"
ANSI_COLOR="38;5;45"
EOF
)
    printf '%s\n' "$body" >"$ROOTFS/etc/os-release"
    printf '%s\n' "$body" >"$ROOTFS/usr/lib/os-release"
}

rootfs_packages() {
    if [ "${SRCOS_NO_PACKAGES:-0}" = "1" ]; then
        say "skipping packages (SRCOS_NO_PACKAGES=1)"
        return
    fi
    need git make gcc g++ pkg-config tar xz zstd bison gawk perl python3
    say "building packages from build/packages/manifest.txt"
    while IFS= read -r line; do
        line=${line%%#*}
        line=$(printf '%s' "$line" | tr -d '\r' | sed 's/^[[:space:]]*//;s/[[:space:]]*$//')
        [ -z "$line" ] && continue
        case $line in
            @include\ *)
                local include=${line#@include }
                note "include packages/$include"
                while IFS= read -r nested; do
                    nested=${nested%%#*}
                    nested=$(printf '%s' "$nested" | tr -d '\r' | sed 's/^[[:space:]]*//;s/[[:space:]]*$//')
                    [ -z "$nested" ] && continue
                    build_package_line "$nested"
                done <"$HERE/packages/$include"
                ;;
            *)
                build_package_line "$line"
                ;;
        esac
    done <"$HERE/packages/manifest.txt"
}

build_package_line() {
    local line=$1
    local IFS='|'
    # shellcheck disable=SC2086
    set -- $line
    unset IFS
    if [ "$#" -lt 5 ]; then
        die "bad package line (need name|version|source|sha256|build): $line"
    fi
    local name=$1 version=$2 source=$3 sha=$4 kind=$5
    if [ -n "${SRCOS_PACKAGE_FILTER:-}" ] && [[ " $SRCOS_PACKAGE_FILTER " != *" $name "* ]]; then
        return
    fi
    note "$name $version ($kind)"
    SRCOS_PREFIX=/usr "$HERE/package.sh" "$name" "$version" "$source" "$sha" "$kind"
}

rootfs_srcos_tools() {
    say "building srcOS tooling (Rust)"
    need cargo
    (cd "$ROOT" && cargo build --release -p srcos-runtime -p fastfetch -p pe)
    install -D -m 0755 "$ROOT/target/release/srcos-runtime" "$ROOTFS/opt/srcOS/bin/srcos-runtime"
    install -D -m 0755 "$ROOT/target/release/fastfetch" "$ROOTFS/opt/srcOS/bin/fastfetch"
    install -D -m 0755 "$ROOT/target/release/pe" "$ROOTFS/opt/srcOS/bin/pe"

    install -D -m 0755 "$ROOT/integrations/shared/srcos-open" "$ROOTFS/opt/srcOS/bin/srcos-open"
    install -D -m 0755 "$ROOT/integrations/darling/srcos-darling" "$ROOTFS/opt/srcOS/libexec/srcos-darling"
    install -D -m 0755 "$ROOT/integrations/waydroid/srcos-waydroid" "$ROOTFS/opt/srcOS/libexec/srcos-waydroid"
    ln -sf ../libexec/srcos-darling "$ROOTFS/opt/srcOS/bin/srcos-darling"
    ln -sf ../libexec/srcos-waydroid "$ROOTFS/opt/srcOS/bin/srcos-waydroid"

    install -D -m 0644 "$ROOT/integrations/shared/srcosd.service" \
        "$ROOTFS/usr/lib/systemd/user/srcosd.service"
    install -D -m 0644 "$ROOT/integrations/waydroid/srcos-waydroid.service" \
        "$ROOTFS/usr/lib/systemd/user/srcos-waydroid.service"
    install -D -m 0644 "$ROOT/integrations/shared/org.srcos.Session1.xml" \
        "$ROOTFS/usr/share/dbus-1/interfaces/org.srcos.Session1.xml"
    install -D -m 0644 "$ROOT/integrations/kde/desktop/srcos-mime.xml" \
        "$ROOTFS/usr/share/mime/packages/srcos.xml"
    install -D -m 0644 "$ROOT/integrations/kde/icons/srcos.svg" \
        "$ROOTFS/usr/share/icons/hicolor/scalable/apps/srcos.svg"

    mkdir -p "$ROOTFS/opt/srcOS/share/doc"
    cp -R "$ROOT/integrations" "$ROOTFS/opt/srcOS/share/doc/integrations"
    cp -R "$ROOT/docs" "$ROOTFS/opt/srcOS/share/doc/srcos-docs"
    cp "$ROOT/README.md" "$ROOTFS/opt/srcOS/share/doc/README.md"
}

rootfs_ldconfig() {
    local loader=$ROOTFS/lib64/ld-linux-x86-64.so.2
    local ldconfig=$ROOTFS/usr/sbin/ldconfig
    if [ ! -e "$loader" ] || [ ! -x "$ldconfig" ]; then
        note "glibc not installed yet: skipping ldconfig"
        return 0
    fi
    say "generating /etc/ld.so.cache"
    # Run the image's own loader and ldconfig; the host's libc must not leak
    # into the cache. `-r` makes ldconfig treat $ROOTFS as /.
    if ! "$loader" --library-path "$ROOTFS/lib64:$ROOTFS/usr/lib" \
        "$ldconfig" -r "$ROOTFS"; then
        note "warning: ldconfig failed; ld.so.conf remains authoritative"
    fi
}

cmd_rootfs() {
    mkdir -p "$ROOTFS" "$SRC" "$DL"
    rootfs_skeleton
    rootfs_packages
    rootfs_srcos_tools
    rootfs_ldconfig
    say "root filesystem ready at $ROOTFS"
}

cmd_sysroots() {
    need curl tar sha256sum
    local list=${SRCOS_SYSROOTS:-debian:bookworm}
    if [ "$list" = "none" ]; then
        note "SRCOS_SYSROOTS=none: no foreign sysroots"
        return 0
    fi
    local dest=$ROOTFS/opt/srcOS/sysroots
    mkdir -p "$dest"
    say "installing foreign sysroots ($list)"
    local distro target
    for distro in $list; do
        target=$dest/$(printf '%s' "$distro" | tr ':' '-')
        if [ -d "$target" ] && [ "${SRCOS_SYSROOT_FORCE:-0}" != "1" ]; then
            note "$distro already installed"
            continue
        fi
        if [ "${SRCOS_SYSROOT_FORCE:-0}" = "1" ]; then
            "$ROOT/scripts/make-sysroot.sh" "$distro" --dest "$dest" --force
        else
            "$ROOT/scripts/make-sysroot.sh" "$distro" --dest "$dest"
        fi
    done
}

cmd_desktop() {
    [ -d "$ROOTFS" ] || die "rootfs missing: run './build/build.sh rootfs' first"
    if [ -x "$HERE/desktop.sh" ]; then
        SRCOS_ROOTFS="$ROOTFS" "$HERE/desktop.sh"
    else
        die "build/desktop.sh is missing"
    fi
}

cmd_initramfs() {
    need cpio zstd
    local busybox
    busybox=$(command -v busybox || true)
    [ -n "$busybox" ] || die "busybox is required for the initramfs"
    say "building initramfs"
    rm -rf "$INITRAMFS"
    mkdir -p "$INITRAMFS/bin" "$INITRAMFS/proc" "$INITRAMFS/sys" \
        "$INITRAMFS/dev" "$INITRAMFS/run" "$INITRAMFS/mnt" "$INITRAMFS/newroot"
    install -m 0755 "$busybox" "$INITRAMFS/bin/busybox"
    for applet in sh mount umount mkdir switch_root sleep dmesg \
                  blkid losetup mdev modprobe find sed grep cat \
                  poweroff reboot; do
        ln -sf busybox "$INITRAMFS/bin/$applet"
    done
    install -m 0755 "$HERE/iso/init" "$INITRAMFS/init"
    (cd "$INITRAMFS" && find . -print0 | cpio --null -o -H newc 2>/dev/null | \
        zstd -19 -T0 -q -o "$ROOTFS/boot/initramfs.cpio.zst")
    note "$ROOTFS/boot/initramfs.cpio.zst"
}

cmd_iso() {
    need xorriso mksquashfs
    [ -f "$ROOTFS/boot/vmlinuz-srcos" ] || die "kernel missing: run './build/build.sh kernel' first"
    [ -f "$ROOTFS/boot/initramfs.cpio.zst" ] || die "initramfs missing: run './build/build.sh initramfs'"
    if [ ! -f "$LIMINE_DIR/limine-bios-cd.bin" ] || [ ! -f "$LIMINE_DIR/limine-uefi-cd.bin" ]; then
        die "Limine files not found in $LIMINE_DIR (set LIMINE_DIR)"
    fi
    mkdir -p "$DIST" "$ISO_ROOT"
    say "squashing root filesystem"
    rm -f "$ISO_ROOT/root.squashfs"
    mksquashfs "$ROOTFS" "$ISO_ROOT/root.squashfs" -noappend -comp zstd -no-progress

    say "staging ISO tree"
    mkdir -p "$ISO_ROOT/boot/limine" "$ISO_ROOT/EFI/BOOT" "$ISO_ROOT/limine"
    install -m 0644 "$ROOTFS/boot/vmlinuz-srcos" "$ISO_ROOT/boot/vmlinuz-srcos"
    install -m 0644 "$ROOTFS/boot/initramfs.cpio.zst" "$ISO_ROOT/boot/initramfs.cpio.zst"
    # Limine looks for config/sys in several locations; provide all common ones.
    install -m 0644 "$HERE/iso/limine.conf" "$ISO_ROOT/limine.conf"
    install -m 0644 "$HERE/iso/limine.conf" "$ISO_ROOT/boot/limine.conf"
    install -m 0644 "$HERE/iso/limine.conf" "$ISO_ROOT/boot/limine/limine.conf"
    install -m 0644 "$HERE/iso/limine.conf" "$ISO_ROOT/limine/limine.conf"
    install -m 0644 "$LIMINE_DIR/limine-bios.sys" "$ISO_ROOT/limine-bios.sys"
    install -m 0644 "$LIMINE_DIR/limine-bios.sys" "$ISO_ROOT/boot/limine-bios.sys"
    install -m 0644 "$LIMINE_DIR/limine-bios.sys" "$ISO_ROOT/boot/limine/limine-bios.sys"
    install -m 0644 "$LIMINE_DIR/limine-bios.sys" "$ISO_ROOT/limine/limine-bios.sys"
    install -m 0644 "$LIMINE_DIR/limine-bios-cd.bin" "$ISO_ROOT/boot/limine/limine-bios-cd.bin"
    install -m 0644 "$LIMINE_DIR/limine-uefi-cd.bin" "$ISO_ROOT/boot/limine/limine-uefi-cd.bin"
    install -m 0644 "$LIMINE_DIR/BOOTX64.EFI" "$ISO_ROOT/EFI/BOOT/BOOTX64.EFI"

    local image=$DIST/srcOS-${SRCOS_VERSION}-${SRCOS_ARCH}.iso
    say "writing $image"
    xorriso -as mkisofs \
        -R -J -joliet-long \
        -V SRCOS \
        -b boot/limine/limine-bios-cd.bin \
        -no-emul-boot -boot-load-size 4 -boot-info-table \
        --efi-boot boot/limine/limine-uefi-cd.bin \
        -efi-boot-part --efi-boot-image \
        --protective-msdos-label \
        "$ISO_ROOT" -o "$image" >/dev/null
    # BIOS hybrid install is useful for dd-to-USB boot, but can interfere with
    # El Torito CD boot in some environments. Keep it opt-in.
    if [ "${SRCOS_LIMINE_BIOS_INSTALL:-0}" = "1" ]; then
        if command -v limine >/dev/null 2>&1; then
            limine bios-install "$image" >/dev/null
        else
            note "limine CLI not found: BIOS hybrid boot may need 'limine bios-install $image'"
        fi
    else
        note "skipped limine bios-install (set SRCOS_LIMINE_BIOS_INSTALL=1 for hybrid BIOS install)"
    fi
    note "$image"
}

cmd_clean() {
    say "removing $BUILD and $DIST"
    rm -rf "$BUILD" "$DIST"
}

cmd_all() {
    cmd_kernel
    cmd_rootfs
    cmd_sysroots
    cmd_desktop
    cmd_initramfs
    cmd_iso
}

configure_umask() { umask 022; }
configure_umask

case "${1:-help}" in
    check) cmd_check ;;
    kernel) cmd_kernel ;;
    rootfs) cmd_rootfs ;;
    sysroots) cmd_sysroots ;;
    desktop) cmd_desktop ;;
    initramfs) cmd_initramfs ;;
    iso) cmd_iso ;;
    all) cmd_all ;;
    clean) cmd_clean ;;
    help|-h|--help)
        sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'
        ;;
    *)
        die "unknown phase '$1' (try: check kernel rootfs sysroots desktop initramfs iso all clean)"
        ;;
esac
