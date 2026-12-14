# srcOS architecture

> One userspace, many ABIs, isolated per app.

## 1. The big picture

```
┌────────────────────────────────────────────────────────────────────────┐
│ KDE Plasma 6 (Wayland)                                                  │
│  plasmashell · KWin · Dolphin · srcOS plasmoid · window-badge KWin script│
├────────────────────────────────────────────────────────────────────────┤
│ srcosd (session daemon, D-Bus)                                          │
│  · owns the app registry (.srcapp)      · launches via srcos-runtime    │
│  · tracks personalities per window      · brokers file/URL handoff      │
├───────────────┬───────────────┬──────────────────┬─────────────────────┤
│ srcos-runtime │ srcos-runtime │ srcos-runtime    │ srcos-runtime       │
│  linux        │  win32        │  darwin          │  android            │
│  own loader   │  srcnt loader │  Darling         │  Waydroid (LXC)     │
│  + sysroot    │  + PE + NT    │  + Mach-O/OBSD   │  + binder/ashmem    │
├───────────────┴───────────────┴──────────────────┴─────────────────────┤
│ srcOS kernel (Linux-based, srcOS patch set)                             │
│  namespaces · overlayfs · binderfs · ashmem · futex · io_uring · DRM    │
├────────────────────────────────────────────────────────────────────────┤
│ hardware                                                                │
└────────────────────────────────────────────────────────────────────────┘
```

Two layers carry the whole design:

1. **`srcos-runtime`** — turns a manifest into a *plane of execution*: a mount
   namespace, a root filesystem, an environment, and the right loader.
2. **A personality backend** — the thing that actually makes foreign code run
   (`linux` = sysroot loader + ABI shim, `win32` = PE loader + NT layer,
   `darwin` = Darling, `android` = Waydroid).

## 2. Why a Linux-based kernel (ADR-0001)

Darling needs Mach traps and an OBSD personality *hosted on a POSIX kernel*;
Waydroid needs `binder`, `ashmem` and Linux namespaces; KDE needs DRM/KMS, evdev,
Wayland and PipeWire. Reimplementing all of that on a new kernel before any app
runs would be years of work with zero apps to show. srcOS therefore ships its own
**from-source kernel build** (Linux + srcOS patch set + srcOS config), not a
distro's kernel package. The "own Linux binaries" requirement is met at the
**userland** layer (own libc, loader and ABI shims), which is where binary
compatibility actually lives. See `adr/0001-kernel.md`.

## 3. The app manifest: `.srcapp`

A single declarative file describes an app completely. The runtime derives the
entire sandbox from it; the desktop derives its launcher, icon, badge and MIME
associations from it.

```toml
[app]
id          = "org.mozilla.firefox"
name        = "Firefox"
personality = "linux"          # linux | native | win32 | darwin | android
distro      = "debian:bookworm" # linux only: selects the sysroot/shim set
exec        = "usr/lib/firefox/firefox"
args        = ["--new-instance"]

[fs]
isolate = true
# The app's private, writable root. Created on first run.
root    = "~/.srcos/apps/org.mozilla.firefox/root"
# Immutable layers stacked underneath `root` (lowerdirs, read-only).
lower   = ["sysroot:debian:bookworm"]
# Explicit user-visible bind mounts; everything else is invisible.
bind = [
  { host = "~/Downloads", guest = "/home/user/Downloads", mode = "rw" },
  { host = "~/Pictures",  guest = "/home/user/Pictures",  mode = "ro" },
]

[display]
protocol = "wayland"
integrate = "kde"

[personality.linux]
loader = "lib64/ld-linux-x86-64.so.2"   # inside the sysroot
shim   = "glibc-2.36"                    # ABI shim profile
```

`.srcapp` is validated against a schema (`runtime/srcapp`). Unknown keys are an
error, so a typo can never silently produce an unisolated app.

Apps are normally not written by hand. `srcos-runtime install <file>` inspects
the bytes (ELF, PE, Mach-O, APK; directory bundles by name), copies the payload
into the app's private root, derives an id (or takes `--id`), and writes both the
manifest and a `.desktop` file. `srcos-runtime open` does the same but only
when the app is not installed yet, then launches it. Detection lives in one
place (`srcabi::detect`), so the installer, the kernel boot report and the `pe`
tool always agree on what a file is.

## 4. The Linux personality (own binaries)

The Linux personality has two jobs.

### 4.1 Native: srcOS's libc build

srcOS builds glibc and its loader from upstream source (`build/packages/scripts/
glibc.sh`) and installs them at `/lib64`, so the `native` personality has a real
libc without copying a distro's packaged userland. Programs run on that loader
with no ABI shim; this is the reference ABI today. A dedicated `libsrc.so` is
future work (see `status.md`), not a shipped component.

### 4.2 Foreign: any distro's binaries

A binary from Debian/Arch/NixOS expects:

- a dynamic loader at an absolute path (`/lib64/ld-linux-x86-64.so.2`, or NixOS's
  store path),
- a set of `DT_NEEDED` sonames with exact symbol versions (`GLIBC_2.34`, …),
- a filesystem layout (`/usr/lib`, `/etc`, `/var`).

srcOS handles this by **not pretending to be that distro**:

1. **Sysroot** — an immutable, content-addressed tree under
   `/opt/srcOS/sysroots/<distro>-<release>/` (for example `debian-bookworm/`)
   containing exactly the libraries that distro's binaries need (built once by
   `scripts/make-sysroot.sh`, shared by all apps of that distro).
2. **ABI shim** — `libsrcos-abi.so`, loaded via `LD_PRELOAD`, translates the
   small set of syscalls/interfaces that differ (e.g. `statx` fallbacks, older
   `clone3` behaviour, `getrandom` on old kernels) and forwards everything else.
3. **Loader redirect** — after `chroot`, `srcos-runtime` execs the loader from
   the app root by its absolute path (`/lib64/ld-linux-x86-64.so.2`) and passes
   the binary as an argument. Because the sysroot is the overlay's first lower
   layer, the loader exists at exactly the path `PT_INTERP` names; exec'ing it
   explicitly is what guarantees the host loader is never used, and NixOS
   store-path interpreters work the same way.

The app root is an overlay:

```
lowerdir = ~/.srcos/apps/<id>/root (installed payload, read-only)
           + sysroot layers (read-only)
upperdir = ~/.srcos/apps/<id>/root.upper (writable, private)
workdir  = ~/.srcos/apps/<id>/root.work
```

Nothing the app writes can touch the installed payload, the sysroot or another
app.

Isolation uses user, mount, PID, IPC and UTS namespaces (with a mount-namespace
fallback when user namespaces are unavailable), every `ro` bind is re-mounted
read-only with `MS_REMOUNT|MS_BIND|MS_RDONLY`, and `PR_SET_NO_NEW_PRIVS` is set
before `exec`. The app is forked a second time inside the PID namespace: a
minimal PID 1 reaps orphans and mirrors the app's exit status, so forking apps
(Firefox, Chrome, Wine) behave normally. `/proc` therefore shows only the app's
own processes.

## 5. The Windows personality (custom layer)

No Wine. `win32/` is an independent implementation with three crates:

- **`win32/pe`** — PE/COFF loader: headers, sections/relocations, import
  resolution, exports, TLS, subsystem detection. *Implemented and unit-tested
  against real Windows system DLLs.*
- **`win32/ntdll`** — the `Nt*`/`Zw*` syscall surface. Maps NT system services
  onto srcOS kernel syscalls, with the object manager, handles and the
  `UNICODE_STRING`/`IO_STATUS_BLOCK` conventions modelled explicitly.
- **`win32/win32`** — `kernel32`, `user32`, `gdi32`, `advapi32`, `shell32` shims.
  The `kernel32` core is real: handles, `CreateFileW`/`ReadFile`/`WriteFile`,
  `VirtualAlloc`/`VirtualFree`, `GetSystemInfo`, `GetCommandLineW`, the clock and
  last-error state, each with tests. Window management, GDI and the registry are
  declared in the table and still staged.

Execution flow (design): `srcos-runtime` sets up the isolated root and execs the
**srcNT loader**, which maps the PE, resolves imports against the shim DLLs,
builds the TEB/PEB, and jumps to the entry point. The PE mapper, relocation
pass, import tables and `kernel32` bodies exist; the loader executable, TEB/PEB
setup and the trampoline that calls `Export::shim` are not built yet. A per-app
"registry" is designed as a file tree in the app root, so installs are file
copies, exactly like native apps.

## 6. The Darwin personality (Darling)

Darling provides the Mach-O loader, `libSystem`, `dyld`, and the macOS
frameworks. srcOS adds:

- a prefix per app (`~/.srcos/apps/<id>/root/home/user/.darling`, exported as
  `DPREFIX`), so no two apps share Darling state,
- `.app` discovery and registration into the Plasma launcher,
- window integration (Darling's X11/Wayland surfaces become KDE windows),
- a `srcos-darling` wrapper so `open -a` works.

## 7. The Android personality (Waydroid)

Waydroid runs a full Android system image in an LXC container on the srcOS
kernel. srcOS adds:

- `binderfs` + `memfd` enabled in the kernel config (`ashmem` is kept for older
  images),
- a `srcos-waydroid.service` **user** unit that starts the session with the
  desktop and stops it on logout (the container is Waydroid's own system unit),
- APK registration and launching through `srcos-waydroid`,
- per-app shortcuts generated on install, with real KDE icons,
- window tagging through the same `srcos-android-<id>` app id used by every
  other personality.

Android is the one personality whose isolation boundary is Android's own
sandbox, not a per-app mount namespace: all apps share one Android image.

## 8. Desktop integration

The one contract every component shares is the **namespaced Wayland app id**:

```
srcos-<personality>-<manifest app id>     e.g. srcos-win32-com.microsoft.notepad
```

`srcos-runtime` exports `SRCOS_WAYLAND_APP_ID`, a matching
`SRCOS_DESKTOP_FILE`/`BAMF_DESKTOP_FILE_HINT`, and writes
`~/.local/share/applications/srcos-<id>.desktop` whose `StartupWMClass` is the
same string. KWin therefore groups and icons the window without guessing, and no
component has to infer a window's origin from its pixels.

- **KWin script (`srcos-badge`)**: reads `Window.desktopFileName` (Wayland) and
  `resourceClass` (Xwayland), derives `<personality>/<app id>`, and publishes it
  to `srcosd` via `RegisterWindow`. It tolerates the daemon being absent.
- **Plasmoid (`org.srcos.launcher`)**: lists `srcos-runtime apps --json`, shows a
  personality chip, filters, and launches with `srcos://app/<id>`.
- **`srcosd`**: the designed D-Bus session service that owns one-instance
  launches, window correlation, cross-sandbox file handoff and lifetime cleanup.
  The interface is in `integrations/shared/org.srcos.Session1.xml`; the daemon
  itself is not implemented. The runtime never depends on it.
- **`srcos://`**: `srcos://app/<id>` opens an installed app,
  `srcos://file/<path-or-escaped-path>` installs a file if needed and launches
  it. The handler (`srcos-open`) forwards to `srcos-runtime open` and never
  interprets the URI as shell input.
- **No titlebar decoration badge.** KWin 6 removed scripted painting effects; a
  correct 6.x effect is a compiled C++/QML plugin tied to the KWin version. The
  data it needs is already exported; the badge is shown in the widget/task list
  and window grouping is correct.

## 9. Boot and build

- **Kernel**: from-source Linux + `build/kernel/srcOS.fragment` (overlayfs,
  namespaces, binderfs, DRM/evdev, PipeWire, storage, serial). The patch
  directory is empty by design: ADR-0001 puts compatibility in userland, not in
  kernel forks. The `kernel/` Rust crate is a separate no_std experiment that
  proves the boot path and ABI table; it is not the shipping kernel.
- **Rootfs**: manifest-driven (`build/packages/manifest.txt`), built from
  upstream tarballs by `build/package.sh`. Every package installs into a
  DESTDIR root and leaves a receipt under `/var/lib/srcos/packages`. Source
  hashes are unpinned in this tree; `scripts/pin-sources.sh` fills them in at
  release time.
- **Desktop**: `build/desktop.sh` stages a `kde-builder` install prefix into the
  rootfs and installs the srcOS KDE integration system-wide (plasmoid, KWin
  script, MIME/URI handler, icon, SDDM Wayland session).
- **Initramfs**: Busybox + `build/iso/init`; finds the squashfs by
  `CDLABEL=SRCOS`, assembles a tmpfs-backed overlay, `switch_root`s to systemd.
- **ISO**: Limine (BIOS + UEFI), not systemd-boot. `build/build.sh iso` writes a
  hybrid El Torito image with the volume label `SRCOS` and the kernel/initramfs
  under `/boot`. The menu has normal, verbose and safe-graphics entries.
- **Verification**: the ISO pipeline is documented but has never been booted on
  this development host (no C toolchain, Limine binaries or QEMU). Treat it as
  untested until `./build/build.sh all` runs on a Linux build host.

## 10. Isolation model summary

| Resource | Default | Escape hatch |
|---|---|---|
| `/` | private overlay over sysroot | — |
| `$HOME` | private, empty | explicit `bind` |
| `/tmp` | private tmpfs | — |
| Network | shared | `net = "isolate"` |
| Display | Wayland socket (proxied) | — |
| GPU | via `/dev/dri` (gated) | `gpu = false` |
| Clipboard | proxied via `srcosd` | `clipboard = false` |
