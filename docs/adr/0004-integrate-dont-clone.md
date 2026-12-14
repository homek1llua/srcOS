# ADR-0004 — Integrate Darling and Waydroid; reimplement only Windows

**Status:** accepted

## Context

The user asked for macOS support via Darling and Android via Waydroid, and a
"custom layer" for Windows. The question is where to draw the line between
integrating an upstream project and writing our own.

## Decision

- **macOS → Darling (upstream).** Darling is the only mature Mach-O/libSystem
  compatibility layer; reimplementing it means reimplementing macOS.
- **Android → Waydroid (upstream).** Waydroid already runs a real Android system
  image in LXC on a Linux kernel. Reimplementing ART + the Android framework is
  out of scope by orders of magnitude.
- **Windows → custom (this repo).** No Wine. `win32/` implements the PE loader,
  the NT syscall surface, and the Win32 API shims. This is the piece the user
  explicitly asked to be custom.

srcOS owns, in every case, the **integration**: app manifests, per-app prefixes,
desktop registration, window management, and the `srcosd` broker. Upstream code
stays upstream; we do not fork-and-abandon.

## Consequences

- App ecosystems work far sooner than a from-scratch implementation would allow.
- The Windows layer is the long pole; it is staged by API surface (start with
  console + file/process APIs, then user32/gdi32, then COM).
- Licensing: Darling (MIT-ish per component) and Waydroid (GPL) are compatible
  with a free distro; the Windows layer is independent code, so no Microsoft
  binaries ship.
