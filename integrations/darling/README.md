# Darling integration

srcOS does not reimplement macOS. It integrates [Darling](https://www.darlinghq.org/)
as the `darwin` personality and owns the desktop-facing glue.

## Layout on a srcOS host

```
/opt/srcOS/personalities/darwin/     the darwin lower layer, read-only
  usr/bin/darling                    upstream launcher
  usr/lib/darling/...                dyld, libSystem, frameworks
/opt/srcOS/libexec/srcos-darling     this wrapper (bind-mounted into every app root)
~/.srcos/apps/<id>/root              the app's private, writable root
~/.srcos/apps/<id>/root/Applications/Foo.app
~/.srcos/apps/<id>/root/home/user/.darling   that app's Darling prefix
```

`srcos-runtime install Foo.app` copies the bundle into the app root, reads
`CFBundleIdentifier` / `CFBundleName` / `CFBundleExecutable` from
`Contents/Info.plist`, and writes the `.srcapp` manifest plus a `.desktop` file.
The bundle is the only thing copied; no macOS system libraries are ever shipped.

## Execution

The runtime builds this argv (inside the app's mount namespace):

```
/opt/srcOS/libexec/srcos-darling  shell  /Applications/Foo.app/Contents/MacOS/Foo
```

`srcos-darling` sets `DPREFIX=$HOME/.darling` and execs upstream
`darling shell`. Because `HOME` is private to the app, two apps can never share
a prefix, and the prefix persists in the app's own writable overlay — which is
exactly the per-app filesystem rule applied to macOS software.

## Using it

```sh
srcos-darling register ~/Downloads/Notes.app   # install as an app
srcos-runtime list                             # darwin.<bundle id>
srcos-darling open ~/Downloads/Notes.app       # install-if-needed + launch
srcos-darling status
```

The KDE handler also routes `application/x-mach-binary` files here, so
double-clicking a Mach-O binary in Dolphin does the same thing.

## What srcOS adds / does not add

| Adds | Does not add |
|---|---|
| per-app prefix and overlay | a macOS license |
| bundle discovery, `.srcapp` + `.desktop` generation | App Store / iCloud / DRM |
| Wayland window tagging (`srcos-darwin-<id>`) | a reimplementation of Cocoa |
| a single uninstall point (`~/.srcos/apps/<id>`) | Apple frameworks or binaries |

macOS software is licensed by Apple; owning the copy is the user's
responsibility. Darling is the compatibility layer, not a license grant.

## Requirements

* A srcOS (Linux) kernel with `binfmt_misc`, `futex`, `epoll`, namespaces and
  normal POSIX SysV/POSIX IPC — the shipping kernel config enables them.
* A Darling build linked against the native srcOS base. `srcos-runtime doctor`
  checks for `libexec/srcos-darling` and the personality layer.
* X11 or Wayland for windowed apps; srcOS binds the session's Wayland socket
  into the app root when `display.integrate = "kde"`.
