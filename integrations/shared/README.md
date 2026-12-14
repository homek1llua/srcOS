# `srcosd` and the shared desktop contracts

This directory holds the pieces every personality integration agrees on:

| File | Purpose |
|---|---|
| `srcos-personalities.ini` | names, badge colours and app-id prefixes for the five personalities |
| `org.srcos.Session1.xml` | D-Bus API of the session broker (install to `/usr/share/dbus-1/interfaces/`) |
| `srcosd.service` | user unit template for the broker |
| `srcos-open` | MIME/URI handler entry point (install to `/opt/srcOS/bin`) |

## Why a session broker at all?

`srcos-runtime` can launch an app with no daemon: it reads a manifest, builds a
mount namespace and execs. That is the fallback path and it is implemented
today. A desktop needs four things a one-shot launcher cannot provide:

1. **One instance per app.** Clicking Firefox twice must focus the window, not
   start a second browser with a second private root.
2. **Window ↔ app correlation.** The compositor sees a Wayland `app_id`, not a
   process tree. Something has to map windows back to manifests, personalities
   and sandbox roots so "Quit" and "Show files" do the right thing.
3. **File handoff between sandboxes.** Dragging a screenshot from a Windows app
   into a Linux app crosses two private roots. The broker performs the copy,
   because neither app may see the other's paths.
4. **Lifetime cleanup.** When the last window of an app closes, its transient
   runtime directory is reaped; its overlay and manifest stay.

None of those are needed by `plan`/`install`/`exec`, so the runtime does not
depend on the daemon.

## Window tagging: the contract

The runtime sets, for every app it starts:

| Variable | Value | Consumer |
|---|---|---|
| `SRCOS_PERSONALITY` | `native` \| `linux` \| `win32` \| `darwin` \| `android` | toolkits, tests |
| `SRCOS_APP_ID` | manifest `app.id` | srcosd |
| `SRCOS_WAYLAND_APP_ID` | `srcos-<personality>-<app id>` | srcNT, Darling glue, Qt/GTK app-id setup |
| `SRCOS_DESKTOP_FILE` | `srcos-<app id>.desktop` | KDE/GNOME startup matching |
| `BAMF_DESKTOP_FILE_HINT` | same as above | compatibility with existing docks |

The **Wayland app id is the contract**, because KWin can read it
(`Window.desktopFileName`) without X11 properties, and because
`~/.local/share/applications/<app id>.desktop` is how icons and grouping work.
`srcos-runtime install` writes exactly that desktop file, with
`StartupWMClass=srcos-<personality>-<id>`.

`_SRCOS_PERSONALITY` (an X11 property set by the Xwayland/Darling path) is kept
as a secondary signal for X11 clients; it is not the primary mechanism.

## State machine

```
installed ──launch──▶ starting ──window maps──▶ running ──last window closes──▶ exited
     ▲                                            │
     └────────────── install / uninstall ─────────┘
```

* **installed**: `<apps>/<id>.srcapp` exists; overlay may not exist yet.
* **starting**: `srcos-runtime exec` forked; no window registered yet.
* **running**: at least one window or a TTY-less process is alive.
* **exited**: process reaped; state is kept in memory only (nothing to corrupt
  on a crash).

The daemon is deliberately **not** the source of truth for installation: the
manifest directory is. `srcosd` watches it (`inotify`) and emits `AppsChanged`.

## Security rules

* Methods take **app ids**, never host paths. `Launch` may add argv; `Install`
  is the only method that accepts a path, and it re-runs the same detection and
  overlay rules as the CLI.
* `ShareFile` copies from a path *inside* the source app's root; it rejects
  `..` traversal and symlinks that escape the root.
* Window ids are opaque compositor ids. A client that lies about a window id
  only pollutes the badge map; it cannot address another app's sandbox.
* The daemon runs as the user, never root. Mounts happen in the caller's user
  namespace (`clone(CLONE_NEWUSER|CLONE_NEWNS)`), as in `srcos-runtime exec`.

## Status

The XML is the agreed interface; the daemon is **not implemented** in this tree
yet. Today:

* the plasmoid launches apps by URI (`srcos://app/<id>`) through `srcos-open`,
* the KWin script publishes window tags with `callDBus` and silently tolerates
  the service being absent,
* one-instance behaviour is approximated by the toolkit's own single-instance
  handling.

Implementing `srcosd` is a self-contained next step: a Rust binary speaking
D-Bus over the session bus, with the runtime reused as a library
(`srcos_runtime::plan`/`exec`) rather than reimplementing the sandbox.
