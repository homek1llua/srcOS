# srcOS

A desktop operating system whose defining feature is **one userspace, many ABIs**.

srcOS runs native Linux programs built against its own from-source userland, and
runs *unmodified* binaries from the other worlds through per-personality runtimes:

| Personality | What it runs | How srcOS provides it |
|---|---|---|
| `linux` | ELF64 binaries from **any** Linux distro (Debian, Arch, NixOS, Fedora, Alpine…) | That distro's **sysroot** (loader + libc) plus a **glibc/musl ABI shim**, exec'd under the sysroot loader after chroot |
| `native` | Programs built against srcOS's from-source libc | First-class; the reference ABI |
| `win32` | Windows `.exe` / `.dll` (x86_64, i386, arm64) | **Custom PE loader + NT/Win32 layer** (`win32/`) — no Wine |
| `darwin` | macOS `.app` bundles / Mach-O | [Darling](https://www.darlinghq.org/) integration under `integrations/darling/` |
| `android` | Android apps (APK) | [Waydroid](https://waydro.id/) integration under `integrations/waydroid/` |

Every program — regardless of personality — gets **its own isolated filesystem
tree** (a writable overlay over an immutable sysroot, plus explicit bind mounts
for the user's folders), so Windows and macOS apps "install like native ones".
The desktop is **KDE Plasma** with srcOS integrations: a window badge that shows
each window's personality, a unified launcher, and an `srcos://` URL scheme.

---

## Honest status

This repository is the **foundation, not a finished OS**. It is written so that
the load-bearing pieces are real code you can build and run today, and the huge
pieces (Darling, Waydroid, a full Win32 API, a GPU driver stack) are integrated
rather than reimplemented from zero.

| Component | State |
|---|---|
| `runtime/` (`.srcapp` manifests, personality dispatch, namespace planner) | **Implemented**: `plan`/`exec`/`install`/`open`/`apps`; `exec` is Linux-only |
| `win32/pe` (PE/COFF parser: sections, imports, exports, subsystem, arch) | **Implemented + tested against real Windows DLLs** |
| `win32/ntdll`, `win32/win32` | Loader/dispatch machinery and the `kernel32` core are real; `user32`/GDI/registry are staged |
| `branding/fastfetch` | **Implemented** — renders the supplied `ascii-art.txt` |
| `kernel/` | Bootable Rust `no_std` kernel (Limine), syscall personality table, ABI detection |
| `integrations/darling` | Wrapper, per-app prefix, `.app` registration, docs (needs upstream Darling) |
| `integrations/waydroid` | Session unit, APK install/launch wrapper, branding, docs (needs upstream Waydroid) |
| `integrations/kde` | KWin script, plasmoid, `.desktop` handlers, `srcos://` scheme |
| `build/` | Manifest-driven rootfs + package builder + Limine ISO pipeline (untested here) |

See [`docs/architecture.md`](docs/architecture.md) for how the pieces fit, and
[`docs/status.md`](docs/status.md) for the per-file ledger.

### What "run any Linux binary on your own" means here

srcOS does **not** ship Debian's or Arch's userland. It builds its libc and
loader from upstream glibc source (the `native` personality). A Debian binary
that was linked against glibc 2.36 still needs glibc 2.36 at runtime, so srcOS
ships **ABI shims + sysroots**, not another distro's package manager. This is
the same idea as a Steam runtime / Flatpak runtime, but integrated into the OS
and per-app.

### Legal / practical notes (read this)

- macOS software is covered by Apple's EULA; Darling is a compatibility layer,
  not a macOS license. srcOS ships the *integration*; obtaining Apple binaries
  is the user's responsibility.
- Windows binaries likewise need their own licenses. The Win32 layer is an
  independent implementation.
- "Seamless" is the design goal; the current tree is a working skeleton, not a
  claim that every program already runs.

---

## Quickstart

```sh
# 1. Build the tools that don't need a Linux host (works on Windows too)
cargo build -p fastfetch -p srcos-runtime -p srcapp -p pe

# 2. Render the srcOS system info (uses branding/ascii-art.txt)
cargo run -p fastfetch -- --art branding/ascii-art.txt

# 3. Inspect what a Windows binary needs
cargo run -p pe -- inspect C:\Windows\System32\notepad.exe

# 4. Install it as an isolated app (manifest + .desktop), then inspect the plan
cargo run -p srcos-runtime -- install C:\Windows\System32\notepad.exe
cargo run -p srcos-runtime -- plan apps/firefox.srcapp

# 5. On a Linux srcOS host, actually launch an app
sudo srcos-runtime exec apps/firefox.srcapp

# 6. Everything at once (Linux dev host)
./scripts/check.sh
```

Build the bootable image (needs a Linux host with the srcOS toolchain, Limine
and QEMU for testing):

```sh
./build/build.sh all            # -> dist/srcOS-0.1.0-x86_64.iso
```

`all` runs `kernel`, `rootfs`, `sysroots`, `desktop`, `initramfs` and `iso`.
The `sysroots` phase fetches a foreign distro's runtime filesystem (Debian
bookworm by default) so Linux apps can run out of the box; override the set
with `SRCOS_SYSROOTS="debian:bookworm arch:latest"` or skip it with
`SRCOS_SYSROOTS=none`.

## Layout

```
srcOS/
  docs/                 architecture + decisions + status
  kernel/               Rust no_std kernel (Limine), syscall personality dispatch
  runtime/              srcos-runtime (launcher) + srcapp (manifest model)
  win32/                custom Windows layer: pe loader, ntdll, win32
  integrations/         darling, waydroid, kde, shared D-Bus service
  branding/             ascii-art.txt + fastfetch
  build/                rootfs/package/ISO builder, kernel config, Limine files
  scripts/              dev checks, source pinning, manifest generator
```

## Design axioms

1. **One kernel, many personalities.** The ABI is a pluggable object, not a
   fork of the kernel.
2. **Isolation by default.** No app sees another app's root. The user's folders
   are explicit binds.
3. **Immutable base, writable app layer.** A sysroot is never modified; each app
   writes to its own overlay.
4. **Integrate, don't clone.** Darling and Waydroid are upstream projects; srcOS
   owns the glue and the desktop integration.
5. **No secrets in the tree.** Nothing from Microsoft, Apple or Google ships
   here; all assets are original or OFL/CC0.
