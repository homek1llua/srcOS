# ADR-0001 — Linux-based kernel with a srcOS patch set

**Status:** accepted

## Context

srcOS must host four execution environments: native/Linux ELF, Windows PE, macOS
Mach-O (Darling), and Android (Waydroid), plus a full KDE Plasma desktop.

Darling needs Mach traps and an OBSD personality on top of a POSIX kernel.
Waydroid needs `binder`, `ashmem`, cgroup and mount namespaces. KDE needs DRM/KMS,
evdev, Wayland, PipeWire, and a GPU driver stack. All of these assume a Linux
kernel interface.

## Decision

srcOS maintains **its own kernel build**: a from-source Linux kernel plus the
`srcOS` patch set and `srcOS_defconfig` (binderfs, ashmem, overlayfs, user
namespaces, futex2, io_uring, zram, the DRM stack). It is *not* a distro's kernel
package; it is built and versioned by srcOS.

The requirement "support Linux binaries on your own" is met where binary
compatibility actually lives — the **userland**: srcOS has its own libc, dynamic
loader, and ABI shims, rather than borrowing Debian's or Arch's userland.

## Consequences

- Every compatibility layer that targets Linux works with minimal glue.
- We inherit kernel maintenance (security backports) but keep full control of the
  config and patch set.
- A future "clean-slate microkernel" remains possible: the ABI personalities are
  already isolated behind `srcos-runtime` and the kernel syscall dispatch table,
  so a different kernel only has to implement that table.

## Alternatives rejected

- **Microkernel (seL4-style) first:** years before the first app runs; no
  Darling/Waydroid/GPU path.
- **Use a distro kernel package:** fails the "independent distro" requirement and
  ties srcOS to another project's config.
