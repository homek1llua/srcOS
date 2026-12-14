# Waydroid integration

Android apps are the one personality where the OS already has a complete
implementation: [Waydroid](https://waydro.id/) boots a real Android system image
in an LXC container. srcOS integrates it instead of reimplementing ART.

## Layout

```
/opt/srcOS/personalities/android/    android lower layer (Waydroid CLI, images)
/opt/srcOS/libexec/srcos-waydroid    this wrapper
/var/lib/waydroid/                   the Android image and app data (system-wide)
~/.srcos/apps/<id>.srcapp            one manifest per Android app
```

Waydroid keeps a single Android image, so "per-app filesystem" for Android
means *per package* data inside that image (`/data/data/<package>`), managed by
Android itself. The srcOS app root still exists and isolates the launcher's
view; it does not duplicate the Android system image per app (that would cost
tens of gigabytes and gain nothing).

## Kernel requirements

Waydroid needs `binderfs` and normal Linux namespaces. The shipping kernel
config (`build/kernel/srcOS.fragment`) sets:

```
CONFIG_ANDROID_BINDER_IPC=y
CONFIG_ANDROID_BINDERFS=y
CONFIG_ANDROID_BINDER_DEVICES="binder,hwbinder,vndbinder"
CONFIG_NAMESPACES=y
CONFIG_USER_NS=y
CONFIG_NET_NS=y
CONFIG_OVERLAY_FS=y
```

`ashmem` is not required on modern kernels: Waydroid uses `memfd` where the
Android image supports it.

## Lifecycle

`srcos-waydroid.service` is a **user** unit. It starts the Waydroid session when
the Plasma session comes up and stops it on logout. The container itself is
started by Waydroid's own system service; the `ExecStartPre` is best-effort so a
system where the container is already running still works.

```sh
systemctl --user enable --now srcos-waydroid.service
srcos-waydroid status
```

## Installing an app

An APK does not reveal its Android package id without `aapt`/Waydroid, so the
Waydroid wrapper is the authoritative installer:

```sh
srcos-waydroid install ~/Downloads/Telegram.apk
srcos-waydroid org.telegram.messenger      # launch
```

`srcos-runtime install Telegram.apk` still writes a manifest and desktop entry
for the app list, but it names the package after the file (`local.telegram`)
unless you pass `--id org.telegram.messenger`. Use `--id` when you want the
launcher entry to line up with the installed package. The KDE handler registers
the APK the same way and prints the follow-up command; it does not guess a
package id.

## Window integration

Android windows are ordinary Wayland surfaces. The runtime sets
`SRCOS_WAYLAND_APP_ID=srcos-android-<id>`; the srcOS KWin integration uses that
to show the Android badge and the plasmoid groups the window with its app. The
Waydroid window itself keeps its own caption.

## Branding

`srcos-waydroid brand` (run automatically by `install` and `session`) sets
`ro.product.brand`, `ro.product.manufacturer`, `ro.product.model` and
`ro.build.display.id` through `waydroid prop set`. It is best-effort: images
without a writable property store keep their upstream identity.

## Limitations (honest list)

* All Android apps share one Android image and one kernel container.
* No Play Services unless the user initialises Waydroid with GApps.
* Android apps do not get srcOS's mount-namespace isolation; Android's own
  sandbox is the isolation boundary.
* `waydroid app launch` takes no argv, so manifest `args` are ignored for this
  personality (the wrapper says so instead of silently dropping them).
