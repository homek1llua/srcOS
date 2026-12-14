# KDE Plasma integration

srcOS's desktop is Plasma, and every personality has to feel native in it. This
directory contains the glue. Nothing here reimplements Plasma; it uses the
public KWin, plasmoid and XDG interfaces.

```
integrations/kde/
  install.sh                     installs everything (user mode + --system mode)
  icons/srcos.svg                the srcOS icon (also used for .srcapp files)
  kwin/srcos-badge/              KWin script: window -> app/personality
  plasmoid/org.srcos.launcher/   "srcOS Apps" widget: registry + launcher
  desktop/srcos-handlers.desktop MIME/URI handler for PE, Mach-O, APK, .srcapp, srcos://
  desktop/srcos-mime.xml         defines application/x-srcos-app
  desktop/srcos-mimeapps.list    default associations
```

## What actually happens when a window appears

The one contract everything shares is the **Wayland app id**:

```
srcos-<personality>-<manifest app id>     e.g. srcos-win32-com.microsoft.notepad
```

`srcos-runtime` exports `SRCOS_WAYLAND_APP_ID` and a `.desktop` file named
`srcos-<id>.desktop` whose `StartupWMClass` is that same string. The srcNT,
Darling and Waydroid glue pass it to the toolkit (or set it directly for
foreign windows). Consequences:

* KWin can group and icon the window without guessing.
* The KWin script (`srcos-badge`) reads `Window.desktopFileName`, derives the
  personality, and publishes `RegisterWindow` to `srcosd` (`org.srcos.Session1`).
  It tolerates `srcosd` being absent, which is the current state.
* The plasmoid shows the same personality chip in its list.

**Honest limitation:** there is no titlebar decoration badge. KWin 6 removed
scripted painting effects, and a correct 6.x effect is a C++/QML plugin that
must be built against the exact KWin version. Rather than ship code that cannot
compile here, the personality is shown in the widget/task list and the window
is grouped correctly. A decoration effect is a clean follow-up; the data it
needs (app id, personality) is already present.

## The plasmoid

"srcOS Apps" reads the registry by running

```
/opt/srcOS/bin/srcos-runtime apps --json
```

and launches with `Qt.openUrlExternally("srcos://app/<id>")`, so it uses the
same handler as KRunner, the URL scheme and Dolphin. It shows each app's
personality chip, filters by name/id/personality, and has a settings page for a
non-default manifest directory.

Widgets run in plasmoid processes with a smaller environment than a terminal;
if `srcos-runtime` lives elsewhere, change `runtime` at the top of
`contents/ui/main.qml` (one place, no build step).

## The URL scheme

| URI | Effect |
|---|---|
| `srcos://app/org.mozilla.firefox` | launch an installed app |
| `srcos://file//home/user/x.exe` | install-if-needed, then launch |
| `srcos://file/%2Fhome%2Fuser%2Fx.apk` | percent-decoded equivalent |

`srcos-open` forwards to `srcos-runtime open`. Unknown schemes are rejected; the
handler never takes a shell string from the URI.

## Install

```sh
./integrations/kde/install.sh                 # per-user pieces
sudo ./integrations/kde/install.sh --system   # /opt/srcOS/bin + system MIME
```

`kpackagetool6` installs the plasmoid (`Plasma/Applet`) and the KWin script
(`KWin/Script`); `kwriteconfig6` enables the script and `qdbus6 … reconfigure`
applies it without a logout. Uninstall with `kpackagetool6 --remove`.

## Debugging

| Symptom | Check |
|---|---|
| no window mapping | `journalctl --user -f`; the script logs `[srcos] window …` |
| widget shows "cannot read the app list" | run `srcos-runtime apps --json` in a terminal |
| `srcos://` opens nothing | `xdg-mime query default x-scheme-handler/srcos` |
| wrong icon/badge | `srcos-runtime apps --json` personality, and the `.desktop` `StartupWMClass` |
