// srcOS KWin integration.
//
// Windows launched by srcOS carry a namespaced Wayland app id:
//
//     srcos-<personality>-<app id>       e.g. srcos-win32-com.microsoft.notepad
//
// KWin exposes it as `Window.desktopFileName` (Wayland) and, for Xwayland
// clients, as `Window.resourceClass`. This script recognises both, remembers
// which windows belong to which app, and publishes the mapping to `srcosd`
// (`org.srcos.Session1.RegisterWindow`).
//
// It is intentionally tolerant of the broker being absent: `callDBus` to a
// missing service is a no-op, and the desktop stays fully usable.

"use strict";

const PERSONALITIES = ["native", "linux", "win32", "darwin", "android"];
const SERVICE = "org.srcos.Session";
const OBJECT = "/org/srcos/Session";
const INTERFACE = "org.srcos.Session1";

// window id -> "<personality>/<app id>"; used to avoid duplicate D-Bus calls.
const seen = new Map();

function windowKey(window) {
    try {
        return String(window.internalId);
    } catch (e) {
        // Older/non-Qt wrappers may not expose internalId.
    }
    try {
        return String(window.pid) + ":" + String(window.caption);
    } catch (e) {
        return "";
    }
}

function tagOf(window) {
    const ids = [];
    try {
        if (window.desktopFileName) {
            ids.push(String(window.desktopFileName));
        }
    } catch (e) {}
    try {
        if (window.resourceClass) {
            ids.push(String(window.resourceClass));
        }
    } catch (e) {}

    for (const id of ids) {
        if (id.indexOf("srcos-") !== 0) {
            continue;
        }
        for (const personality of PERSONALITIES) {
            const prefix = "srcos-" + personality + "-";
            if (id.indexOf(prefix) === 0) {
                return { personality: personality, appId: id.slice(prefix.length) };
            }
        }
    }
    return null;
}

function register(window) {
    if (!window) {
        return;
    }
    try {
        if (window.deleted) {
            return;
        }
    } catch (e) {}

    const tag = tagOf(window);
    if (!tag) {
        return;
    }
    const key = windowKey(window);
    if (!key) {
        return;
    }
    const value = tag.personality + "/" + tag.appId;
    if (seen.get(key) === value) {
        return;
    }
    seen.set(key, value);
    console.info("[srcos] window " + key + " -> " + value);
    callDBus(SERVICE, OBJECT, INTERFACE, "RegisterWindow", key, tag.appId, tag.personality);
}

function unregister(window) {
    const key = windowKey(window);
    if (!key || !seen.has(key)) {
        return;
    }
    seen.delete(key);
    callDBus(SERVICE, OBJECT, INTERFACE, "UnregisterWindow", key);
}

function scan() {
    let windows = [];
    try {
        windows = workspace.windowList();
    } catch (e) {
        // KWin 5 fallback; harmless on 6.
        try {
            windows = workspace.clientList();
        } catch (e2) {
            windows = [];
        }
    }
    for (const window of windows) {
        register(window);
    }
}

workspace.windowAdded.connect(register);
workspace.windowRemoved.connect(unregister);
workspace.windowActivated.connect(register);
scan();
