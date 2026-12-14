# srcOS status

*Version 0.1.0 "Lattice" — the foundation, not a finished OS.*

This file is the honest ledger: what is implemented, what is compiled but not
executed, and what is a documented gap. It is updated whenever a phase lands.

Legend: **built** = compiles and is covered by tests; **wired** = runs as part
of a host command; **designed** = interface/spec exists, no implementation;
**gap** = not present.

## Test summary

| Suite | Tests | State |
|---|---|---|
| root workspace (`cargo test --workspace`) | 57 | pass, warning-free |
| `srcabi` (`cargo test -p srcabi`) | 11 | pass |
| kernel release build (`x86_64-unknown-none`) | — | builds, ELF verified |

The kernel is excluded from the root workspace on purpose: it needs a bare-metal
target and must not inherit the host build settings.

## Runtime

| File | State | Notes |
|---|---|---|
| `runtime/srcapp/src/lib.rs` | built, wired | Strict TOML-subset parser, model, validation, serializer. Unknown keys/tables are errors. Round-trip tests cover quoting and the win32-without-loader case. |
| `runtime/srcos-runtime/src/main.rs` | built, wired | `plan`, `exec`, `list`, `apps`, `install`, `open`, `doctor`. Builds user/mount/PID/IPC/UTS namespaces, overlay (installed payload + sysroot lowers, private upper), read-only binds, reaper PID 1, env; `exec` is Linux-only and type-checked on Windows hosts. `doctor` reports Win32 shim coverage. |
| `runtime/srcos-runtime/src/install.rs` | built, wired | Content detection via `srcabi::detect`, payload copy into a private root, manifest + `.desktop` generation, Darwin `Info.plist` parsing. PE/ELF/Mach-O/APK tests. |

### Commands

```
srcos-runtime plan  <app.srcapp> [--json]
srcos-runtime exec  <app.srcapp> [args...]
srcos-runtime install <file> [--id --name --distro --shim --force --no-desktop]
srcos-runtime open  <file|srcos://app/<id>|srcos://file/<path>>
srcos-runtime list
srcos-runtime apps  [--json] [--dir PATH]
srcos-runtime doctor
```

The runtime does **not** depend on `srcosd`. The daemon adds one-instance
launches, window correlation and cross-sandbox file handoff; those are desktop
features, not launch requirements.

## ABI / kernel

| File | State | Notes |
|---|---|---|
| `kernel/abi/src/lib.rs` | built | Syscall surface table, personality enum, `Host` trait, `detect` (ELF/PE/Mach-O/APK + extension fallback). |
| `kernel/kernel/src/limine.rs` | built | Hand-written Limine protocol structs and requests; size asserts + marker arrays. |
| `kernel/kernel/src/main.rs` | built | `_start` (global_asm), `kmain`, memory-map/framebuffer/module scan, boot report, personality demo, panic handler. |
| `kernel/kernel/src/fb.rs` | built | Gradient + five personality stripes, RGB framebuffer only. |
| `kernel/kernel/src/serial.rs` | built | COM1 output. |

The kernel is a **proof of the boot path and the personality table**, not the
kernel srcOS would ship. The shipping image uses a from-source Linux kernel with
`build/kernel/srcOS.fragment` (ADR-0001); `kernel/` is the no_std experiment
that keeps the ABI surface honest.

## Windows layer

| Crate | State | Notes |
|---|---|---|
| `win32/pe` | built, wired | PE32/PE32+ headers, sections, imports, exports, TLS, subsystem, arch; `pe inspect` / `pe check` verified on `C:\Windows\System32\notepad.exe`. |
| `win32/ntdll` | built | NT service table, dispatch stubs, NTSTATUS↔errno mapping, 4 tests. |
| `win32/win32` | built | `kernel32` core implemented (14 functions: handles, file I/O, VirtualAlloc/Free, SystemInfo, command line, clock, last error), 21 tests. `user32`/`gdi32`/registry/socket shims are declared but staged. |

API bodies beyond `kernel32` are **staged**: the loader, dispatch machinery and
the PE mapper are real, but windowing, GDI, registry and Winsock are not. This
is the largest gap between "srcOS" and "runs Photoshop".

## Desktop integration

| Path | State | Notes |
|---|---|---|
| `integrations/kde/kwin/srcos-badge` | designed, shipped | Reads the namespaced Wayland app id, publishes `RegisterWindow`, tolerates an absent broker. |
| `integrations/kde/plasmoid/org.srcos.launcher` | designed, shipped | Registry + launcher over `srcos-runtime apps --json`; opens via `srcos://app/<id>`. |
| `integrations/kde/desktop/*` | wired on install | MIME/URI handler for PE, Mach-O, APK, `.srcapp`, `srcos://`. |
| `integrations/shared/org.srcos.Session1.xml` | designed | D-Bus contract for `srcosd`. No daemon implementation yet. |
| `integrations/darling/*` | shipped | Wrapper, per-app `DPREFIX`, config, docs. Requires an upstream Darling build. |
| `integrations/waydroid/*` | shipped | Session unit, install/launch wrapper, branding, config. Requires Waydroid. |

No titlebar decoration badge: KWin 6 removed scripted painting. Personality is
shown in the widget/task list and the window is grouped correctly. See
`integrations/kde/README.md`.

## Build system

| Path | State | Notes |
|---|---|---|
| `build/build.sh` | shipped | `check`, `kernel`, `rootfs`, `sysroots`, `desktop`, `initramfs`, `iso`, `all`, `clean`. Linux build host only. |
| `build/package.sh` | shipped | Upstream-tarball builder (autotools/make/cmake/meson/cargo/custom), receipts, optional per-package env, per-package scripts in `build/packages/scripts/`. |
| `build/packages/*.txt` | shipped | `base.txt`, `desktop.txt`, optional personality runtimes. Includes glibc, built from upstream source. Hashes are unpinned until `scripts/pin-sources.sh` runs. |
| `build/packages/scripts/glibc.sh` | shipped | Out-of-tree glibc build; installs the loader and shared libraries into `/lib64`. |
| `scripts/make-sysroot.sh` | shipped | Downloads a distro root filesystem, trims it, records provenance, and installs it atomically under `/opt/srcOS/sysroots/<distro>-<release>`. |
| `build/kernel/srcOS.fragment` | shipped | Overlayfs, namespaces, binderfs, DRM/evdev, PipeWire, storage, serial. |
| `build/iso/init` | shipped | Busybox initramfs: finds the squashfs, builds a tmpfs overlay, `switch_root`. |
| `build/iso/limine.conf` | shipped | Three entries: normal, verbose, safe graphics. |
| `build/desktop.sh`, `build/kde-builderrc` | shipped | Stages a kde-builder install prefix, installs the srcOS KDE pieces system-wide. |

Not verified end-to-end: this host has no C toolchain, no Limine binaries and no
QEMU, so the ISO pipeline has never produced a booted image. The phases are
written against the documented Limine/El Torito layout, but they are untested
here and should be treated as such.

## Known gaps, in priority order

1. **Win32 API coverage.** `kernel32`'s core is implemented; `user32`, `gdi32`,
   `advapi32`, Winsock and the loader/TEB/PEB trampoline are not. This is years
   of work, not a missing file.
2. **srcOS libc and loader.** The `native` personality runs on glibc built from
   upstream source into `/lib64`; there is no independent `libsrc` in this tree
   yet. The `linux` path uses per-distro sysroots and shims.
3. **`srcosd`.** Interface and consumers exist; the daemon does not.
4. **Darling and Waydroid builds.** Glue only; upstream builds are not vendored.
5. **ISO/boot verification.** Blocked on a Linux host with QEMU.
6. **Plasma packaging.** `kde-builder` is the chosen path; its output is staged
   by `build/desktop.sh`, not built by `build/package.sh`.
7. **GPU/audio end-to-end.** Kernel config and Mesa/PipeWire packages are
   listed; no hardware session has been run.

## What a user can do today

On a Windows or Linux development host:

```sh
cargo test --workspace
cargo run -p fastfetch -- --art branding/ascii-art.txt
cargo run -p pe -- inspect C:\Windows\System32\notepad.exe
cargo run -p srcos-runtime -- install C:\Windows\System32\notepad.exe --no-desktop
cargo run -p srcos-runtime -- plan apps/firefox.srcapp
```

On a Linux host with the prerequisites the same runtime can `exec` a Linux app
inside its namespace. Everything above that line — the desktop, the ISO, the
foreign loaders — needs the corresponding upstream build.
