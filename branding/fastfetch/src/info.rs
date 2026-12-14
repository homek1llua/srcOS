//! System information gathering with graceful fallbacks.
//!
//! Everything is best-effort: a missing `/proc` or `/sys` must degrade to a
//! readable line, never a panic. This is what lets the same binary run on a
//! srcOS host, a Debian container and a developer's Windows desktop.

use std::env;
use std::fs;
use std::path::Path;

pub fn gather() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut push = |k: &str, v: Option<String>| {
        if let Some(v) = v {
            let v = v.trim();
            if !v.is_empty() {
                out.push((k.to_string(), v.to_string()));
            }
        }
    };

    let (os_name, os_ver) = os_release();
    push("OS", Some(format!("{os_name} {os_ver}")));
    push("Host", host_model());
    push("Kernel", kernel());
    push("Uptime", uptime());
    push("Packages", packages());
    push("Shell", shell());
    push("Display", display());
    push("DE", desktop());
    push("WM", window_manager());
    push("Theme", theme());
    push("Terminal", terminal());
    push("CPU", cpu());
    push("GPU", gpu());
    push("Memory", memory());
    push("Disk", disk());
    push(
        "Personalities",
        Some("native · linux · win32 · darwin · android".to_string()),
    );
    push("Locale", locale());
    out
}

fn read_first(path: &str) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
}

fn os_release() -> (String, String) {
    // srcOS's own release file wins over the generic one.
    if let Some(v) = parse_kv("/etc/srcos-release", "PRETTY_NAME") {
        return (v, String::new());
    }
    if let Some(v) = parse_kv("/etc/os-release", "PRETTY_NAME") {
        let name = parse_kv("/etc/os-release", "NAME").unwrap_or_else(|| "Linux".into());
        let ver = parse_kv("/etc/os-release", "VERSION_ID").unwrap_or_default();
        // PRETTY_NAME usually already contains the version; avoid doubling it.
        if v.contains(&ver) || ver.is_empty() {
            let _ = name;
            return (v, String::new());
        }
        return (v, ver);
    }
    let os = env::consts::OS;
    let pretty = match os {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        other => other,
    };
    (pretty.to_string(), String::new())
}

fn parse_kv(path: &str, key: &str) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let line = line.trim();
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if k.trim() == key {
            return Some(v.trim().trim_matches('"').to_string());
        }
    }
    None
}

fn host_model() -> Option<String> {
    let vendor = read_first("/sys/devices/virtual/dmi/id/sys_vendor");
    let product = read_first("/sys/devices/virtual/dmi/id/product_name");
    match (vendor, product) {
        (Some(v), Some(p)) => Some(format!("{v} {p}")),
        (None, Some(p)) => Some(p),
        _ => env::var("COMPUTERNAME").ok(),
    }
}

fn kernel() -> Option<String> {
    read_first("/proc/sys/kernel/osrelease").or_else(|| {
        let os = env::consts::OS;
        Some(format!("{os} {}", env::consts::ARCH))
    })
}

fn uptime() -> Option<String> {
    let text = fs::read_to_string("/proc/uptime").ok()?;
    let secs: f64 = text.split_whitespace().next()?.parse().ok()?;
    Some(fmt_duration(secs as u64))
}

fn fmt_duration(total: u64) -> String {
    let d = total / 86_400;
    let h = (total % 86_400) / 3600;
    let m = (total % 3600) / 60;
    if d > 0 {
        format!("{d}d {h}h {m}m")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m")
    }
}

fn packages() -> Option<String> {
    // srcOS keeps its package database here; fall back to desktop entries.
    for dir in ["/var/lib/srcos/pkgs", "/var/lib/pkg", "/usr/lib/srcos/pkgs"] {
        if let Ok(rd) = fs::read_dir(dir) {
            let n = rd.filter(|e| e.is_ok()).count();
            if n > 0 {
                return Some(format!("{n} (srcos)"));
            }
        }
    }
    let n = count_ext("/usr/share/applications", "desktop");
    if n > 0 {
        return Some(format!("{n} (desktop)"));
    }
    None
}

fn count_ext(dir: &str, ext: &str) -> usize {
    fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| {
                    e.path()
                        .extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case(ext))
                })
                .count()
        })
        .unwrap_or(0)
}

fn shell() -> Option<String> {
    let s = env::var("SHELL").ok()?;
    Path::new(&s)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
}

fn display() -> Option<String> {
    // First connected DRM mode.
    if let Ok(rd) = fs::read_dir("/sys/class/drm") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.contains('-') {
                continue;
            }
            if let Ok(status) = fs::read_to_string(e.path().join("status")) {
                if status.trim() != "connected" {
                    continue;
                }
                if let Ok(modes) = fs::read_to_string(e.path().join("modes")) {
                    if let Some(mode) = modes.lines().next() {
                        if !mode.trim().is_empty() {
                            return Some(mode.trim().to_string());
                        }
                    }
                }
            }
        }
    }
    env::var("SRCOS_DISPLAY").ok()
}

fn desktop() -> Option<String> {
    env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .map(|d| d.replace(':', " / "))
        .or_else(|| Some("KDE Plasma 6 (srcOS shell)".to_string()))
}

fn window_manager() -> Option<String> {
    if env::var_os("WAYLAND_DISPLAY").is_some() {
        Some("KWin (Wayland)".into())
    } else if env::var_os("DISPLAY").is_some() {
        Some("KWin (X11)".into())
    } else {
        None
    }
}

fn theme() -> Option<String> {
    let cfg = dirs_home().map(|h| format!("{h}/.config/kdeglobals"))?;
    let text = fs::read_to_string(cfg).ok()?;
    let mut scheme = None;
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == "ColorScheme" || k.trim() == "LookAndFeelPackage" {
                scheme = Some(v.trim().to_string());
            }
        }
    }
    scheme
}

fn terminal() -> Option<String> {
    env::var("TERM_PROGRAM")
        .ok()
        .or_else(|| {
            env::var("KONSOLE_VERSION")
                .ok()
                .map(|_| "Konsole".to_string())
        })
        .or_else(|| env::var("TERM").ok())
}

fn cpu() -> Option<String> {
    if let Ok(text) = fs::read_to_string("/proc/cpuinfo") {
        let mut model = None;
        let mut cores = 0;
        for line in text.lines() {
            if let Some((k, v)) = line.split_once(':') {
                match k.trim() {
                    "model name" if model.is_none() => model = Some(v.trim().to_string()),
                    "processor" => cores += 1,
                    _ => {}
                }
            }
        }
        if let Some(m) = model {
            return Some(if cores > 0 {
                format!("{m} ({cores})")
            } else {
                m
            });
        }
    }
    if let Ok(id) = env::var("PROCESSOR_IDENTIFIER") {
        return Some(id);
    }
    Some(env::consts::ARCH.to_string())
}

fn gpu() -> Option<String> {
    let rd = fs::read_dir("/sys/class/drm").ok()?;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let uevent = e.path().join("device/uevent");
        if let Ok(text) = fs::read_to_string(uevent) {
            let mut driver = None;
            let mut pci = None;
            for line in text.lines() {
                if let Some(v) = line.strip_prefix("DRIVER=") {
                    driver = Some(v.trim().to_string());
                }
                if let Some(v) = line.strip_prefix("PCI_ID=") {
                    pci = Some(v.trim().to_string());
                }
            }
            if driver.is_some() || pci.is_some() {
                return Some(match (driver, pci) {
                    (Some(d), Some(p)) => format!("{p} ({d})"),
                    (Some(d), None) => d,
                    (None, Some(p)) => p,
                    _ => unreachable!(),
                });
            }
        }
    }
    None
}

fn memory() -> Option<String> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    let mut total = 0u64;
    let mut avail = 0u64;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("MemTotal:") => total = it.next()?.parse().ok()?,
            Some("MemAvailable:") => avail = it.next()?.parse().ok()?,
            _ => {}
        }
    }
    if total == 0 {
        return None;
    }
    let used = total.saturating_sub(avail);
    Some(format!("{} / {}", gib(used * 1024), gib(total * 1024)))
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / 1024.0 / 1024.0 / 1024.0)
}

fn disk() -> Option<String> {
    // Sum of block-device capacities from /sys/block (512-byte sectors).
    let rd = fs::read_dir("/sys/block").ok()?;
    let mut sectors = 0u64;
    let mut devices = 0;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("loop") || name.starts_with("ram") || name.starts_with("zram") {
            continue;
        }
        if let Ok(text) = fs::read_to_string(e.path().join("size")) {
            if let Ok(n) = text.trim().parse::<u64>() {
                sectors += n;
                devices += 1;
            }
        }
    }
    if devices == 0 {
        return None;
    }
    Some(format!(
        "{} across {} device(s)",
        gib(sectors * 512),
        devices
    ))
}

fn locale() -> Option<String> {
    env::var("LANG").ok()
}

fn dirs_home() -> Option<String> {
    env::var("HOME")
        .ok()
        .or_else(|| env::var("USERPROFILE").ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_formats() {
        assert_eq!(fmt_duration(30), "0m");
        assert_eq!(fmt_duration(3_600), "1h 0m");
        assert_eq!(fmt_duration(90_061), "1d 1h 1m");
    }

    #[test]
    fn gather_never_panics_and_has_core_fields() {
        let info = gather();
        let keys: Vec<_> = info.iter().map(|(k, _)| k.as_str()).collect();
        assert!(keys.contains(&"OS"));
        assert!(keys.contains(&"Personalities"));
    }
}
