# ADR-0003 — Per-app filesystems: immutable sysroot + writable overlay

**Status:** accepted

## Context

Users want installed apps from four ecosystems to feel native: install, launch,
update, uninstall, with their own data, without one app corrupting another and
without root.

## Decision

Every app runs in a private mount namespace whose root is:

```
overlayfs(
  lowerdir = immutable sysroot layers   (shared, read-only, content-addressed)
  upperdir = ~/.srcos/apps/<id>/root     (private, writable)
  workdir  = ~/.srcos/apps/<id>/work
)
+ private tmpfs /tmp, /run, /dev
+ /proc, /sys (read-only)
+ explicit bind mounts declared in the manifest
```

"Install" = materialise the immutable layer (a sysroot or a package tree).
"Uninstall" = delete `~/.srcos/apps/<id>`. No package manager needs root for app
installs, and the base system is never mutated by an app.

Windows and macOS apps use the same mechanism; their "registry"/"Library" is just
a file subtree inside the app root.

## Consequences

- Strong default isolation, no daemon needed to enforce it (namespaces do).
- Shared sysroots keep disk use low.
- Explicit binds are the only way out — auditable in one file per app.
