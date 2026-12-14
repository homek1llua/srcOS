//! `srcos-runtime` — the srcOS app launcher.
//!
//! Given an `.srcapp` manifest it builds an *execution plan*: an isolated root
//! filesystem, the mounts that connect the app to the user's world, an
//! environment, and the right loader for the app's personality. `plan` prints
//! that plan anywhere; `exec` realises it on a Linux-based srcOS host.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use srcapp::{App, BindMode, Personality};

mod install;

const PREFIX: &str = "/opt/srcOS";
const VERSION: &str = "0.1.0";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        usage();
        return ExitCode::from(2);
    };

    let result = match cmd {
        "plan" => cmd_plan(&args[1..]),
        "exec" | "run" => cmd_exec(&args[1..]),
        "list" => cmd_list(),
        "apps" => cmd_apps(&args[1..]),
        "install" => cmd_install(&args[1..]),
        "open" => cmd_open(&args[1..]),
        "doctor" => cmd_doctor(),
        "--version" | "-V" => {
            println!("srcos-runtime {VERSION}");
            Ok(())
        }
        "--help" | "-h" | "help" => {
            usage();
            Ok(())
        }
        other => Err(format!("unknown command `{other}`")),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("srcos-runtime: {msg}");
            ExitCode::from(1)
        }
    }
}

fn usage() {
    println!(
        "srcos-runtime {VERSION} — one userspace, many ABIs

usage:
  srcos-runtime plan  <app.srcapp> [--json]   show the isolation/launch plan
  srcos-runtime exec  <app.srcapp> [args...]  launch the app (Linux host)
  srcos-runtime install <file> [options]      install a program as an isolated app
  srcos-runtime open  <file|srcos://...>      install (if needed) and launch
  srcos-runtime list                          list registered apps
  srcos-runtime apps  [--json] [--dir PATH]   inventory of manifests (desktop UI)
  srcos-runtime doctor                        check host prerequisites

install options:
  --id ID --name NAME --distro D --shim S --force --no-desktop --apps-dir DIR --json"
    );
}

// ---------------------------------------------------------------------------
// Plan
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct MountSpec {
    source: String,
    target: String,
    fstype: String,
    options: String,
}

#[derive(Debug, Clone)]
struct ExecPlan {
    app_id: String,
    name: String,
    personality: Personality,
    program: String,
    argv: Vec<String>,
    env: BTreeMap<String, String>,
    root: String,
    upper: String,
    work: String,
    lowers: Vec<String>,
    mounts: Vec<MountSpec>,
    loader: Option<String>,
}

fn build_plan(app: &App, manifest: Option<&Path>) -> Result<ExecPlan, String> {
    let home = home_dir().ok_or("HOME is not set")?;
    let runtime_dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("{home}/.run"));
    let wayland = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());

    let root = expand(&app.fs.root, &home);
    let upper = format!("{root}.upper");
    let work = format!("{root}.work");

    let mut lowers = Vec::new();
    for l in &app.fs.lower {
        lowers.push(sysroot_path(l, &home));
    }
    if lowers.is_empty() {
        // Every personality has an immutable base layer: the native base or the
        // runtime that hosts foreign code (shim DLLs, Darling prefix, Waydroid).
        lowers.push(match app.personality {
            Personality::Native => format!("{PREFIX}/base"),
            Personality::Linux => format!("{PREFIX}/base"),
            Personality::Win32 => format!("{PREFIX}/personalities/win32"),
            Personality::Darwin => format!("{PREFIX}/personalities/darwin"),
            Personality::Android => format!("{PREFIX}/personalities/android"),
        });
    }
    // The installer writes the app payload into `root`. It is the highest
    // priority lower layer, so the payload wins over the personality base while
    // writes still land in `root.upper` and never modify the installed files.
    if Path::new(&root).is_dir() {
        lowers.insert(0, root.clone());
    }

    let mut env = BTreeMap::new();
    env.insert("HOME".into(), "/home/user".into());
    env.insert("USER".into(), "user".into());
    env.insert("LOGNAME".into(), "user".into());
    env.insert("PATH".into(), "/usr/local/bin:/usr/bin:/bin".into());
    env.insert("XDG_RUNTIME_DIR".into(), "/run/user/1000".into());
    env.insert("WAYLAND_DISPLAY".into(), "wayland-0".into());
    env.insert("SRCOS_APP_ID".into(), app.id.clone());
    env.insert("SRCOS_PERSONALITY".into(), app.personality.to_string());
    env.insert("SRCOS_VERSION".into(), VERSION.into());
    env.insert(
        "TZ".into(),
        std::env::var("TZ").unwrap_or_else(|_| "UTC".into()),
    );
    env.insert(
        "LANG".into(),
        std::env::var("LANG").unwrap_or_else(|_| "en_US.UTF-8".into()),
    );
    // The Wayland app_id is namespaced by personality. KWin, the srcOS plasmoid
    // and `.desktop` files all key on `srcos-<personality>-<app id>`, so no
    // component has to guess a window's origin from its pixels.
    env.insert("SRCOS_WAYLAND_APP_ID".into(), install::window_app_id(app));
    env.insert(
        "SRCOS_DESKTOP_FILE".into(),
        format!("srcos-{}.desktop", app.id),
    );
    env.insert(
        "BAMF_DESKTOP_FILE_HINT".into(),
        format!("srcos-{}.desktop", app.id),
    );

    let mut mounts = Vec::new();
    // The root overlay is mounted first by the executor; list it for the plan.
    mounts.push(MountSpec {
        source: format!("overlay(lower={})", lowers.join(":")),
        target: "/".into(),
        fstype: "overlay".into(),
        options: format!(
            "lowerdir={},upperdir={upper},workdir={work}",
            lowers.join(":")
        ),
    });
    mounts.push(MountSpec {
        source: "proc".into(),
        target: "/proc".into(),
        fstype: "proc".into(),
        options: "nosuid,nodev,noexec".into(),
    });
    mounts.push(MountSpec {
        source: "sysfs".into(),
        target: "/sys".into(),
        fstype: "sysfs".into(),
        options: "nosuid,nodev,noexec,ro".into(),
    });
    mounts.push(MountSpec {
        source: "tmpfs".into(),
        target: "/tmp".into(),
        fstype: "tmpfs".into(),
        options: "mode=1777,nosuid,nodev".into(),
    });
    mounts.push(MountSpec {
        source: "tmpfs".into(),
        target: "/run".into(),
        fstype: "tmpfs".into(),
        options: "mode=755,nosuid,nodev".into(),
    });
    mounts.push(MountSpec {
        source: "/dev".into(),
        target: "/dev".into(),
        fstype: "none".into(),
        options: "rbind,nosuid".into(),
    });

    // Foreign personalities need a loader that lives outside the app's sysroot.
    // Bind the runtime's `libexec` (and the ABI shims) into the same absolute
    // path inside the root, so `exec` after `chroot` finds them.
    let foreign = matches!(
        app.personality,
        Personality::Win32 | Personality::Darwin | Personality::Android
    );
    if foreign {
        mounts.push(MountSpec {
            source: format!("{PREFIX}/libexec"),
            target: format!("{PREFIX}/libexec"),
            fstype: "none".into(),
            options: "rbind,ro".into(),
        });
    }
    if matches!(app.personality, Personality::Linux) && !app.linux.shim.is_empty() {
        mounts.push(MountSpec {
            source: format!("{PREFIX}/abi"),
            target: format!("{PREFIX}/abi"),
            fstype: "none".into(),
            options: "rbind,ro".into(),
        });
    }

    // The manifest is the app's own identity document. Bind the file the
    // runtime was actually given (or the installed copy) read-only, and only
    // advertise SRCOS_MANIFEST when that bind exists.
    let manifest = manifest.map(Path::to_path_buf).or_else(|| {
        default_apps_dir()
            .ok()
            .map(|d| d.join(format!("{}.srcapp", app.id)))
    });
    if let Some(host) = manifest.filter(|p| p.exists()) {
        mounts.push(MountSpec {
            source: host.to_string_lossy().into_owned(),
            target: "/run/srcOS/app.srcapp".into(),
            fstype: "none".into(),
            options: "rbind,ro".into(),
        });
        env.insert("SRCOS_MANIFEST".into(), "/run/srcOS/app.srcapp".into());
    }

    // Desktop plumbing, only for apps that can show a window.
    if app.display.integrate == "kde" {
        for (src, dst) in [
            (
                format!("{runtime_dir}/{wayland}"),
                "/run/user/1000/wayland-0".to_string(),
            ),
            (
                format!("{runtime_dir}/pipewire-0"),
                "/run/user/1000/pipewire-0".to_string(),
            ),
            (
                format!("{runtime_dir}/bus"),
                "/run/user/1000/bus".to_string(),
            ),
        ] {
            if Path::new(&src).exists() {
                mounts.push(MountSpec {
                    source: src,
                    target: dst,
                    fstype: "none".into(),
                    options: "rbind".into(),
                });
            }
        }
        // `/dev` is already bound wholesale above, so GPU nodes arrive with
        // it. A separate /dev/dri bind would only try to create a mountpoint
        // inside that bind and fail on machines without a GPU.
    }

    // Native programs run on the system's own libraries. Bind the read-only
    // system trees into the sandbox; the app payload lives under /opt, so these
    // mounts do not hide it. Foreign personalities use their sysroot instead.
    if app.personality == Personality::Native {
        for dir in ["/bin", "/sbin", "/lib", "/lib64", "/usr", "/etc"] {
            if Path::new(dir).exists() {
                mounts.push(MountSpec {
                    source: dir.into(),
                    target: dir.into(),
                    fstype: "none".into(),
                    options: "rbind,ro".into(),
                });
            }
        }
    }

    for b in &app.fs.bind {
        let host = expand(&b.host, &home);
        let opts = match b.mode {
            BindMode::Ro => "rbind,ro",
            BindMode::Rw => "rbind",
        };
        mounts.push(MountSpec {
            source: host,
            target: b.guest.clone(),
            fstype: "none".into(),
            options: opts.into(),
        });
    }

    // Personality-specific program + loader.
    let (loader, program, argv) = match app.personality {
        Personality::Native => (
            None,
            format!("/{}", trim_slash(&app.exec)),
            app.args.clone(),
        ),
        Personality::Linux => {
            // The sysroot is the overlay's first lower layer, so its loader is
            // already present *inside* the sandbox at its usual absolute path.
            // Exec'ing it by that path (rather than by the host path) is what
            // lets us `chroot` first and still bypass the binary's PT_INTERP.
            let loader_path = format!("/{}", trim_slash(&app.linux.loader));
            let mut argv = vec![format!("/{}", trim_slash(&app.exec))];
            argv.extend(app.args.iter().cloned());
            (Some(loader_path), argv[0].clone(), argv)
        }
        Personality::Win32 => (
            Some(format!("{PREFIX}/libexec/srcnt")),
            format!("/{}", trim_slash(&app.exec)),
            {
                let mut a = vec![format!("/{}", trim_slash(&app.exec))];
                a.extend(app.args.iter().cloned());
                a
            },
        ),
        Personality::Darwin => (
            Some(format!("{PREFIX}/libexec/srcos-darling")),
            "shell".into(),
            {
                let mut a = vec!["shell".to_string(), format!("/{}", trim_slash(&app.exec))];
                a.extend(app.args.iter().cloned());
                a
            },
        ),
        Personality::Android => (
            Some(format!("{PREFIX}/libexec/srcos-waydroid")),
            app.id.clone(),
            {
                let mut a = vec![app.id.clone()];
                a.extend(app.args.iter().cloned());
                a
            },
        ),
    };

    if let Some(shim) = nonempty(&app.linux.shim) {
        if matches!(app.personality, Personality::Linux) {
            env.insert(
                "LD_PRELOAD".into(),
                format!("{PREFIX}/abi/{shim}/libsrcos-abi.so"),
            );
        }
    }

    Ok(ExecPlan {
        app_id: app.id.clone(),
        name: app.name.clone(),
        personality: app.personality,
        program,
        argv,
        env,
        root,
        upper,
        work,
        lowers,
        mounts,
        loader,
    })
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

fn load(path: &str) -> Result<App, String> {
    App::from_path(path).map_err(|e| format!("{path}: {e}"))
}

fn cmd_plan(args: &[String]) -> Result<(), String> {
    let mut json = false;
    let mut path = None;
    for a in args {
        match a.as_str() {
            "--json" => json = true,
            other => path = Some(other.to_string()),
        }
    }
    let path = path.ok_or("usage: srcos-runtime plan <app.srcapp> [--json]")?;
    let app = load(&path)?;
    if !app.fs.isolate {
        eprintln!(
            "srcos-runtime: warning: {} requests isolation = false",
            app.id
        );
    }
    let plan = build_plan(&app, Some(Path::new(&path)))?;
    if json {
        print!("{}", plan_json(&plan));
    } else {
        print!("{}", plan_text(&plan));
    }
    Ok(())
}

fn cmd_list() -> Result<(), String> {
    let dir = default_apps_dir()?;
    let mut found = 0;
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "srcapp") {
                let app = load(p.to_string_lossy().as_ref())?;
                println!(
                    "{:<32} {:<8} {}",
                    app.id,
                    app.personality.to_string(),
                    p.display()
                );
                found += 1;
            }
        }
    }
    if found == 0 {
        println!("no apps registered in {}", dir.display());
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct AppEntry {
    id: String,
    name: String,
    personality: String,
    path: String,
    error: Option<String>,
}

fn cmd_apps(args: &[String]) -> Result<(), String> {
    let mut json = false;
    let mut dir: Option<String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" => json = true,
            "--dir" => dir = it.next().cloned(),
            other => return Err(format!("apps: unknown argument `{other}`")),
        }
    }

    let home = home_dir().unwrap_or_else(|| ".".into());
    let dir = dir
        .or_else(|| std::env::var("SRCOS_APPS").ok())
        .unwrap_or_else(|| {
            let installed = PathBuf::from(&home).join(".srcos/apps");
            if installed.is_dir() {
                installed.to_string_lossy().into_owned()
            } else {
                "apps".into()
            }
        });

    let mut entries = Vec::new();
    match std::fs::read_dir(&dir) {
        Ok(rd) => {
            let mut paths: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "srcapp"))
                .collect();
            paths.sort();
            for p in paths {
                let path = p.to_string_lossy().into_owned();
                match load(p.to_string_lossy().as_ref()) {
                    Ok(app) => entries.push(AppEntry {
                        id: app.id,
                        name: app.name,
                        personality: app.personality.to_string(),
                        path,
                        error: None,
                    }),
                    Err(e) => entries.push(AppEntry {
                        id: p
                            .file_stem()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "?".into()),
                        name: String::new(),
                        personality: "?".into(),
                        path,
                        error: Some(e),
                    }),
                }
            }
        }
        Err(e) => return Err(format!("apps: cannot read {dir}: {e}")),
    }

    if json {
        println!("[");
        for (i, e) in entries.iter().enumerate() {
            let comma = if i + 1 == entries.len() { "" } else { "," };
            match &e.error {
                None => println!(
                    "  {{\"id\":\"{}\",\"name\":\"{}\",\"personality\":\"{}\",\"path\":\"{}\"}}{comma}",
                    json_escape(&e.id),
                    json_escape(&e.name),
                    json_escape(&e.personality),
                    json_escape(&e.path)
                ),
                Some(err) => println!(
                    "  {{\"id\":\"{}\",\"personality\":\"?\",\"path\":\"{}\",\"error\":\"{}\"}}{comma}",
                    json_escape(&e.id),
                    json_escape(&e.path),
                    json_escape(err)
                ),
            }
        }
        println!("]");
    } else if entries.is_empty() {
        println!("no .srcapp manifests in {dir}");
    } else {
        println!("{:<34} {:<8} NAME", "ID", "PERSONALITY");
        for e in &entries {
            match &e.error {
                None => println!("{:<34} {:<8} {}", e.id, e.personality, e.name),
                Some(err) => println!("{:<34} {:<8} ! {err}", e.id, "?"),
            }
        }
        println!("\n{count} manifest(s) in {dir}", count = entries.len());
    }
    Ok(())
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn cmd_install(args: &[String]) -> Result<(), String> {
    let mut source: Option<PathBuf> = None;
    let mut id = None;
    let mut name = None;
    let mut distro = None;
    let mut shim = None;
    let mut force = false;
    let mut json = false;
    let mut no_desktop = false;
    let mut apps_dir = None;

    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--id" => id = it.next().cloned(),
            "--name" => name = it.next().cloned(),
            "--distro" => distro = it.next().cloned(),
            "--shim" => shim = it.next().cloned(),
            "--apps-dir" => apps_dir = it.next().map(PathBuf::from),
            "--force" => force = true,
            "--json" => json = true,
            "--no-desktop" => no_desktop = true,
            other if other.starts_with('-') => {
                return Err(format!("install: unknown argument `{other}`"))
            }
            other => {
                if source.is_some() {
                    return Err("install: exactly one file may be installed at a time".into());
                }
                source = Some(PathBuf::from(other));
            }
        }
    }

    let source = source.ok_or("install: expected a file (an .exe, ELF, .app, .apk, ...)")?;
    let apps_dir = match apps_dir {
        Some(d) => d,
        None => default_apps_dir()?,
    };
    let installed = install::install(&install::Request {
        source,
        apps_dir,
        applications_dir: if no_desktop {
            None
        } else {
            default_applications_dir()
        },
        id,
        name,
        distro,
        shim,
        force,
    })?;

    if json {
        println!(
            "{{\"id\":{}, \"name\":{}, \"personality\":{}, \"evidence\":{}, \"manifest\":{}, \"payload\":{}, \"desktop\":{}}}",
            json_escape(&installed.app.id),
            json_escape(&installed.app.name),
            json_escape(installed.app.personality.as_str()),
            json_escape(installed.evidence.as_str()),
            json_escape(&installed.manifest.to_string_lossy()),
            installed
                .payload
                .as_ref()
                .map(|p| json_escape(&p.to_string_lossy()))
                .unwrap_or_else(|| "null".into()),
            installed
                .desktop
                .as_ref()
                .map(|p| json_escape(&p.to_string_lossy()))
                .unwrap_or_else(|| "null".into()),
        );
        return Ok(());
    }

    println!(
        "installed {} ({}, {})",
        installed.app.id,
        installed.app.personality,
        installed.evidence.as_str()
    );
    println!("  manifest  {}", installed.manifest.display());
    println!("  root      {}", installed.app.fs.root);
    if let Some(payload) = &installed.payload {
        println!("  payload   {}", payload.display());
    }
    if let Some(desktop) = &installed.desktop {
        println!("  desktop   {}", desktop.display());
    }
    if let Some(note) = &installed.note {
        println!("  note      {note}");
    }
    Ok(())
}

fn cmd_open(args: &[String]) -> Result<(), String> {
    let target = args
        .first()
        .ok_or("open: expected a file or an `srcos://` URI")?;

    if let Some(rest) = target.strip_prefix("srcos://") {
        if let Some(id) = rest.strip_prefix("app/") {
            return exec_app(id.trim_end_matches('/'));
        }
        if let Some(path) = rest.strip_prefix("file/") {
            return open_path(Path::new(&percent_decode(path)));
        }
        return exec_app(rest.trim_end_matches('/'));
    }
    if let Some(path) = target.strip_prefix("file://") {
        return open_path(Path::new(&percent_decode(path)));
    }
    open_path(Path::new(target))
}

fn exec_app(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("open: empty app id".into());
    }
    let manifest = if id.ends_with(".srcapp") {
        PathBuf::from(id)
    } else {
        default_apps_dir()?.join(format!("{id}.srcapp"))
    };
    if !manifest.exists() {
        return Err(format!(
            "open: no app `{id}` ({} not found)",
            manifest.display()
        ));
    }
    cmd_exec(&[manifest.to_string_lossy().into_owned()])
}

fn open_path(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("open: no such file: {}", path.display()));
    }
    if path.extension().is_some_and(|e| e == "srcapp") {
        return cmd_exec(&[path.to_string_lossy().into_owned()]);
    }

    let probe = install::classify(path)?;
    let apps_dir = default_apps_dir()?;
    let manifest = apps_dir.join(format!("{}.srcapp", probe.id));
    let mut installed = None;
    if !manifest.exists() {
        let done = install::install(&install::Request {
            source: path.to_path_buf(),
            apps_dir,
            applications_dir: default_applications_dir(),
            id: None,
            name: None,
            distro: None,
            shim: None,
            force: false,
        })?;
        eprintln!(
            "srcOS: installed {} ({}, {})",
            done.app.id,
            done.app.personality,
            done.evidence.as_str()
        );
        if let Some(note) = &done.note {
            eprintln!("srcOS: {note}");
        }
        installed = Some(done);
    }
    let manifest = installed
        .as_ref()
        .map(|i| i.manifest.clone())
        .unwrap_or(manifest);

    // Android is the one personality whose process is not started from the
    // manifest's exec path: Waydroid runs the package inside its own image.
    // Launching a guessed package id would only produce a confusing error, so
    // install the manifest + desktop entry and say what to do next.
    if probe.personality == Personality::Android {
        if probe.id.starts_with("local.") {
            eprintln!(
                "srcOS: the APK does not reveal its package id; register it with \
                 `srcos-waydroid install {}` and reinstall with `--id <package>` \
                 if you want the launcher entry to match",
                path.display()
            );
        }
        eprintln!("srcOS: Android apps launch through Waydroid (`srcos-waydroid <package>`)");
        return Ok(());
    }

    cmd_exec(&[manifest.to_string_lossy().into_owned()])
}

fn default_apps_dir() -> Result<PathBuf, String> {
    if let Ok(dir) = std::env::var("SRCOS_APPS") {
        return Ok(PathBuf::from(dir));
    }
    home_dir()
        .map(|h| PathBuf::from(h).join(".srcos/apps"))
        .ok_or_else(|| "HOME is not set".into())
}

fn default_applications_dir() -> Option<PathBuf> {
    if let Ok(data) = std::env::var("XDG_DATA_HOME") {
        return Some(PathBuf::from(data).join("applications"));
    }
    home_dir().map(|h| PathBuf::from(h).join(".local/share/applications"))
}

fn percent_decode(s: &str) -> String {
    fn hex(c: u8) -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push(hi * 16 + lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn cmd_doctor() -> Result<(), String> {
    let mut ok = true;
    let line = |state: &str, msg: String| println!("[{state:>4}] {msg}");

    if cfg!(target_os = "linux") {
        line(
            "ok",
            format!("host {} {}", std::env::consts::OS, std::env::consts::ARCH),
        );
    } else {
        line(
            "info",
            "host is not Linux; `plan` works, `exec` is unavailable".into(),
        );
    }

    if Path::new(PREFIX).is_dir() {
        line("ok", format!("{PREFIX} present"));
    } else {
        ok = false;
        line("FAIL", format!("{PREFIX} missing (install the srcOS base)"));
    }

    let sysroots = Path::new(PREFIX).join("sysroots");
    if sysroots.is_dir() {
        let n = std::fs::read_dir(&sysroots).map(|r| r.count()).unwrap_or(0);
        line("ok", format!("{n} sysroot(s) under {}", sysroots.display()));
    } else {
        line("warn", "no shared sysroots installed".into());
    }

    for (name, path) in [
        ("srcnt (Windows)", "libexec/srcnt"),
        ("srcos-darling (macOS)", "libexec/srcos-darling"),
        ("srcos-waydroid (Android)", "libexec/srcos-waydroid"),
    ] {
        let p = Path::new(PREFIX).join(path);
        if p.exists() {
            line("ok", format!("{name} at {}", p.display()));
        } else {
            line("warn", format!("{name} not installed ({})", p.display()));
        }
    }

    if let Ok(txt) = std::fs::read_to_string("/proc/sys/kernel/unprivileged_userns_clone") {
        if txt.trim() == "0" {
            line("warn", "unprivileged user namespaces are disabled".into());
        }
    }
    if let Ok(txt) = std::fs::read_to_string("/proc/filesystems") {
        if !txt.contains("overlay") {
            ok = false;
            line("FAIL", "overlayfs is not available".into());
        } else {
            line("ok", "overlayfs available".into());
        }
    }

    let (done, total) = srcwin::coverage();
    let pct = done
        .checked_mul(100)
        .unwrap_or(0)
        .checked_div(total)
        .unwrap_or(0);
    line(
        "info",
        format!("win32 shims: {done}/{total} implemented ({pct}%)"),
    );

    if ok {
        Ok(())
    } else {
        Err("host does not meet srcOS requirements".into())
    }
}

fn cmd_exec(args: &[String]) -> Result<(), String> {
    // `exec <app> [-- extra args]`
    let Some(path) = args.first() else {
        return Err("usage: srcos-runtime exec <app.srcapp> [args...]".into());
    };
    let app = load(path)?;
    let mut plan = build_plan(&app, Some(Path::new(path)))?;

    // Append extra args after `--` (or any trailing args).
    let extra: Vec<String> = args[1..].to_vec();
    if !extra.is_empty() {
        plan.argv.extend(extra);
    }

    if !app.fs.isolate {
        return Err(format!(
            "refusing to exec {} with isolation disabled",
            app.id
        ));
    }

    #[cfg(target_os = "linux")]
    {
        unix::execute(&plan)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = plan;
        Err("`exec` needs a Linux host; use `plan` here".into())
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn home_dir() -> Option<String> {
    std::env::var("HOME")
        .ok()
        .or_else(|| std::env::var("USERPROFILE").ok())
}

fn expand(path: &str, home: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/") {
        format!("{home}/{rest}")
    } else if path == "~" {
        home.to_string()
    } else {
        path.to_string()
    }
}

fn sysroot_path(spec: &str, home: &str) -> String {
    let spec = expand(spec, home);
    if let Some(rest) = spec.strip_prefix("sysroot:") {
        let name = rest.replace([':', '/'], "-");
        format!("{PREFIX}/sysroots/{name}")
    } else if spec.starts_with('/') {
        spec
    } else {
        format!("{PREFIX}/sysroots/{spec}")
    }
}

fn trim_slash(s: &str) -> &str {
    s.trim_start_matches('/')
}

fn nonempty(s: &str) -> Option<&str> {
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn plan_text(p: &ExecPlan) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "srcOS execution plan\n  app         {}\n  personality {}\n  program     {}\n",
        p.app_id, p.personality, p.program
    ));
    if let Some(l) = &p.loader {
        out.push_str(&format!("  loader      {l}\n"));
    }
    out.push_str(&format!(
        "  root        {}\n  upper       {}\n  work        {}\n  lower       {}\n",
        p.root,
        p.upper,
        p.work,
        p.lowers.join("\n              ")
    ));
    out.push_str("\n  mounts:\n");
    for m in &p.mounts {
        out.push_str(&format!(
            "    {:<18} -> {:<28} {:<8} {}\n",
            m.source, m.target, m.fstype, m.options
        ));
    }
    out.push_str("\n  environment:\n");
    for (k, v) in &p.env {
        out.push_str(&format!("    {k}={v}\n"));
    }
    out.push_str(&format!("\n  argv: {:?}\n", p.argv));
    out
}

fn plan_json(p: &ExecPlan) -> String {
    let mut s = String::from("{\n");
    s.push_str(&format!("  \"app\": {},\n", jstr(&p.app_id)));
    s.push_str(&format!("  \"name\": {},\n", jstr(&p.name)));
    s.push_str(&format!(
        "  \"personality\": {},\n",
        jstr(p.personality.as_str())
    ));
    s.push_str(&format!("  \"program\": {},\n", jstr(&p.program)));
    s.push_str(&format!("  \"root\": {},\n", jstr(&p.root)));
    s.push_str(&format!("  \"upper\": {},\n", jstr(&p.upper)));
    s.push_str(&format!("  \"work\": {},\n", jstr(&p.work)));
    s.push_str(&format!(
        "  \"lower\": [{}],\n",
        p.lowers
            .iter()
            .map(|x| jstr(x))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    match &p.loader {
        Some(l) => s.push_str(&format!("  \"loader\": {},\n", jstr(l))),
        None => s.push_str("  \"loader\": null,\n"),
    }
    s.push_str(&format!(
        "  \"argv\": [{}],\n",
        p.argv
            .iter()
            .map(|x| jstr(x))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    s.push_str("  \"mounts\": [\n");
    for (i, m) in p.mounts.iter().enumerate() {
        s.push_str(&format!(
            "    {{\"source\": {}, \"target\": {}, \"fstype\": {}, \"options\": {}}}{}\n",
            jstr(&m.source),
            jstr(&m.target),
            jstr(&m.fstype),
            jstr(&m.options),
            if i + 1 == p.mounts.len() { "" } else { "," }
        ));
    }
    s.push_str("  ],\n  \"env\": {");
    for (i, (k, v)) in p.env.iter().enumerate() {
        if i > 0 {
            s.push_str(", ");
        }
        s.push_str(&format!("{}: {}", jstr(k), jstr(v)));
    }
    s.push_str("}\n}\n");
    s
}

fn jstr(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

// ---------------------------------------------------------------------------
// Linux execution
// ---------------------------------------------------------------------------

#[cfg(target_os = "linux")]
mod unix {
    use super::*;
    use std::ffi::CString;
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    pub fn execute(plan: &ExecPlan) -> Result<(), String> {
        // 1. New mount + user namespace so overlay mounts need no root.
        unsafe {
            if libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWUSER) != 0 {
                // Fall back to mount-namespace only (requires root).
                if libc::unshare(libc::CLONE_NEWNS) != 0 {
                    return Err(format!(
                        "unshare failed: {}",
                        std::io::Error::last_os_error()
                    ));
                }
            } else {
                write_map("setgroups", "deny")?;
                write_map("uid_map", &format!("0 {} 1", libc::getuid()))?;
                write_map("gid_map", &format!("0 {} 1", libc::getgid()))?;
            }

            // PID, IPC and UTS namespaces. Without CLONE_NEWPID the sandbox's
            // /proc would expose every host process, and SysV IPC would be
            // shared between apps. CLONE_NEWPID only affects children, so the
            // mount work below happens in a forked child that becomes PID 1.
            if libc::unshare(libc::CLONE_NEWPID | libc::CLONE_NEWIPC | libc::CLONE_NEWUTS) != 0 {
                return Err(format!(
                    "unshare(pid/ipc/uts) failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let pid = libc::fork();
            if pid < 0 {
                return Err(format!("fork failed: {}", std::io::Error::last_os_error()));
            }
            if pid > 0 {
                return wait_for(pid);
            }
        }

        // --- child (PID 1 in the new namespace) ---------------------------
        unsafe {
            // Make the mount tree private so nothing propagates back.
            let slash = CString::new("/").unwrap();
            if libc::mount(
                std::ptr::null(),
                slash.as_ptr(),
                std::ptr::null(),
                libc::MS_REC | libc::MS_PRIVATE,
                std::ptr::null(),
            ) != 0
            {
                return Err(format!(
                    "mount --make-rprivate /: {}",
                    std::io::Error::last_os_error()
                ));
            }
        }

        // 2. Materialise the overlay.
        mkdir_p(&plan.root)?;
        mkdir_p(&plan.upper)?;
        mkdir_p(&plan.work)?;
        mount_overlay(plan)?;

        // 3. Mount the rest *inside* the new root. Targets are prepared in
        // mount order, because e.g. /run is a fresh tmpfs and the manifest
        // bind has to create its mountpoint inside that tmpfs afterwards.
        for m in &plan.mounts {
            if m.fstype == "overlay" {
                continue;
            }
            let target = format!("{}{}", plan.root, m.target);
            prepare_target(&plan.root, &m.target, &m.source)?;
            mount_one(&m.source, &target, &m.fstype, &m.options)?;
        }

        // 4. Enter the root.
        let root = CString::new(plan.root.as_str()).map_err(|_| "NUL in root path")?;
        unsafe {
            if libc::chroot(root.as_ptr()) != 0 {
                return Err(format!(
                    "chroot failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let cwd = CString::new("/").unwrap();
            if libc::chdir(cwd.as_ptr()) != 0 {
                return Err(format!("chdir failed: {}", std::io::Error::last_os_error()));
            }
            // No setuid/execve privilege gain from here on. In a user
            // namespace this is belt-and-braces; in the root fallback it is the
            // difference between a sandbox and a suggestion.
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                return Err(format!(
                    "PR_SET_NO_NEW_PRIVS: {}",
                    std::io::Error::last_os_error()
                ));
            }
        }

        // 5. Fork once more so the app is not PID 1. Firefox, Chrome and Wine
        // all fork unexpectedly; if the app were PID 1 nobody would reap its
        // orphans and PID 1's signal semantics would swallow normal kills.
        // The intermediate process stays behind as a tiny reaper and mirrors
        // the app's exit status to the host.
        let app = unsafe { libc::fork() };
        if app < 0 {
            return Err(format!("fork failed: {}", std::io::Error::last_os_error()));
        }
        if app > 0 {
            let status = reap(app);
            unsafe { libc::_exit(status) };
        }

        // 6. Build the command and exec.
        let (prog, argv) = match &plan.loader {
            Some(loader) => (loader.clone(), plan.argv.clone()),
            None => (plan.program.clone(), plan.argv.clone()),
        };
        let mut cmd = Command::new(&prog);
        cmd.args(&argv);
        cmd.env_clear();
        for (k, v) in &plan.env {
            cmd.env(k, v);
        }
        cmd.current_dir("/");
        let err = cmd.exec();
        Err(format!("exec {prog} failed: {err}"))
    }

    /// PID 1's only job: wait for the app, reap any orphans reparented to us,
    /// and turn the wait status into a conventional exit code (128+signal).
    fn reap(app: libc::pid_t) -> libc::c_int {
        loop {
            let mut status: libc::c_int = 0;
            let r = unsafe { libc::waitpid(app, &mut status, 0) };
            if r < 0 {
                let e = std::io::Error::last_os_error();
                if e.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                return 127;
            }
            // Collect anything else that was reparented to PID 1.
            loop {
                let more = unsafe { libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) };
                if more <= 0 {
                    break;
                }
            }
            if libc::WIFEXITED(status) {
                return libc::WEXITSTATUS(status);
            }
            if libc::WIFSIGNALED(status) {
                return 128 + libc::WTERMSIG(status);
            }
            // Stopped/continued: keep waiting for real termination.
        }
    }

    fn write_map(file: &str, value: &str) -> Result<(), String> {
        let path = format!("/proc/self/{file}");
        std::fs::write(&path, value).map_err(|e| format!("writing {path}: {e}"))
    }

    /// Reap the sandbox's PID 1 and translate its status into the host exit.
    fn wait_for(pid: libc::pid_t) -> Result<(), String> {
        let mut status: libc::c_int = 0;
        loop {
            let r = unsafe { libc::waitpid(pid, &mut status, 0) };
            if r >= 0 {
                break;
            }
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return Err(format!("waitpid({pid}): {e}"));
        }
        if libc::WIFEXITED(status) {
            let code = libc::WEXITSTATUS(status);
            if code == 0 {
                Ok(())
            } else {
                Err(format!("app exited with status {code}"))
            }
        } else if libc::WIFSIGNALED(status) {
            Err(format!(
                "app terminated by signal {}",
                libc::WTERMSIG(status)
            ))
        } else {
            Ok(())
        }
    }

    /// Create one mountpoint. Binding a file or socket onto a directory fails
    /// with ENOTDIR, so only directory sources get a directory target. The
    /// target lives inside the already-mounted tree (e.g. /run is a fresh
    /// tmpfs), which is why this runs per entry instead of up front.
    fn prepare_target(root: &str, target: &str, source: &str) -> Result<(), String> {
        let host = format!("{root}{target}");
        let source_is_dir = std::fs::metadata(source)
            .map(|m| m.is_dir())
            .unwrap_or(true);
        if source_is_dir {
            return mkdir_p(&host);
        }
        if let Some(parent) = Path::new(&host).parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
        }
        if let Ok(meta) = std::fs::symlink_metadata(&host) {
            if meta.is_dir() {
                // A stale empty directory from an older layout would make the
                // bind fail; the writable upper keeps no data here.
                std::fs::remove_dir(&host)
                    .map_err(|e| format!("replacing mountpoint {host}: {e}"))?;
            }
        }
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&host)
            .map(|_| ())
            .map_err(|e| format!("create mountpoint {host}: {e}"))
    }

    fn mkdir_p(path: &str) -> Result<(), String> {
        std::fs::create_dir_all(path).map_err(|e| format!("mkdir {path}: {e}"))
    }

    fn mount_overlay(plan: &ExecPlan) -> Result<(), String> {
        let opts = format!(
            "lowerdir={},upperdir={},workdir={}",
            plan.lowers.join(":"),
            plan.upper,
            plan.work
        );
        let source = CString::new("overlay").unwrap();
        let target = CString::new(plan.root.as_str()).map_err(|_| "NUL in root")?;
        let fstype = CString::new("overlay").unwrap();
        let data = CString::new(opts.as_str()).map_err(|_| "NUL in overlay options")?;
        unsafe {
            if libc::mount(
                source.as_ptr(),
                target.as_ptr(),
                fstype.as_ptr(),
                0,
                data.as_ptr() as *const libc::c_void,
            ) != 0
            {
                return Err(format!(
                    "mount overlay on {}: {}",
                    plan.root,
                    std::io::Error::last_os_error()
                ));
            }
        }
        Ok(())
    }

    fn mount_one(source: &str, target: &str, fstype: &str, options: &str) -> Result<(), String> {
        let mut flags: libc::c_ulong = 0;
        let mut bind = false;
        let mut readonly = false;
        let mut data_opts: Vec<&str> = Vec::new();
        for o in options.split(',') {
            match o {
                "" => {}
                "ro" => readonly = true,
                "rbind" => {
                    bind = true;
                    flags |= libc::MS_BIND | libc::MS_REC;
                }
                "bind" => {
                    bind = true;
                    flags |= libc::MS_BIND;
                }
                "nosuid" => flags |= libc::MS_NOSUID,
                "nodev" => flags |= libc::MS_NODEV,
                "noexec" => flags |= libc::MS_NOEXEC,
                other => data_opts.push(other),
            }
        }

        // MS_RDONLY is silently ignored on the initial bind; it has to be
        // applied with a second MS_REMOUNT|MS_BIND call. Without this, every
        // "ro" bind (sysroots, libexec, the app's own manifest) is writable.
        let initial_flags = if bind {
            flags
        } else if readonly {
            flags | libc::MS_RDONLY
        } else {
            flags
        };

        let src = CString::new(source).map_err(|_| "NUL in mount source")?;
        let tgt = CString::new(target).map_err(|_| "NUL in mount target")?;
        let fs = CString::new(fstype).unwrap_or_else(|_| CString::new("none").unwrap());
        let data = CString::new(data_opts.join(",")).unwrap();
        let data_ptr = if data_opts.is_empty() {
            std::ptr::null()
        } else {
            data.as_ptr() as *const libc::c_void
        };

        unsafe {
            if libc::mount(
                src.as_ptr(),
                tgt.as_ptr(),
                fs.as_ptr(),
                initial_flags,
                data_ptr,
            ) != 0
            {
                // Non-fatal for optional desktop plumbing.
                let e = std::io::Error::last_os_error();
                if e.raw_os_error() == Some(libc::ENOENT) {
                    return Ok(());
                }
                return Err(format!("mount {source} -> {target}: {e}"));
            }

            // Bind mounts ignore MS_RDONLY/MS_NOSUID on the first call. A
            // second MS_REMOUNT|MS_BIND makes the flags real. Recursive binds
            // only remount the top mount; the paths srcOS marks read-only and
            // the device tree have no sensitive submounts.
            let security = flags & (libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC);
            if bind && (readonly || security != 0) {
                let readonly_flag = if readonly { libc::MS_RDONLY } else { 0 };
                let remount = libc::MS_REMOUNT | libc::MS_BIND | security | readonly_flag;
                if libc::mount(
                    std::ptr::null(),
                    tgt.as_ptr(),
                    std::ptr::null(),
                    remount,
                    std::ptr::null(),
                ) != 0
                {
                    return Err(format!(
                        "remount {target}{}: {}",
                        if readonly { " read-only" } else { "" },
                        std::io::Error::last_os_error()
                    ));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn firefox() -> App {
        App::parse(
            r#"
[app]
id = "org.mozilla.firefox"
name = "Firefox"
personality = "linux"
distro = "debian:bookworm"
exec = "usr/lib/firefox/firefox"
args = ["--new-instance"]

[fs]
isolate = true
lower = ["sysroot:debian:bookworm"]
bind = [ { host = "~/Downloads", guest = "/home/user/Downloads", mode = "rw" } ]

[personality.linux]
loader = "lib64/ld-linux-x86-64.so.2"
shim = "glibc-2.36"
"#,
        )
        .unwrap()
    }

    #[test]
    fn plan_uses_the_sysroot_loader() {
        std::env::set_var("HOME", "/home/tester");
        let p = build_plan(&firefox(), None).unwrap();
        // Root-relative on purpose: it must exist after chroot.
        assert_eq!(p.loader.as_deref(), Some("/lib64/ld-linux-x86-64.so.2"));
        assert_eq!(p.program, "/usr/lib/firefox/firefox");
        assert!(p.lowers[0].ends_with("debian-bookworm"));
    }

    #[test]
    fn plan_binds_user_folders_and_sets_identity() {
        std::env::set_var("HOME", "/home/tester");
        let p = build_plan(&firefox(), None).unwrap();
        assert!(p.mounts.iter().any(|m| m.target == "/home/user/Downloads"
            && m.source == "/home/tester/Downloads"
            && m.options.contains("rbind")));
        assert_eq!(p.env["SRCOS_PERSONALITY"], "linux");
        assert_eq!(p.env["HOME"], "/home/user");
    }

    #[test]
    fn manifest_is_bound_when_a_file_is_given() {
        std::env::set_var("HOME", "/home/tester");
        let path =
            std::env::temp_dir().join(format!("srcos-manifest-{}.srcapp", std::process::id()));
        std::fs::write(
            &path,
            "[app]\nid = \"a.b\"\nname = \"B\"\npersonality = \"native\"\nexec = \"bin/b\"\n",
        )
        .unwrap();
        let p = build_plan(&firefox(), Some(&path)).unwrap();
        let m = p
            .mounts
            .iter()
            .find(|m| m.target == "/run/srcOS/app.srcapp")
            .expect("manifest bind");
        assert_eq!(Path::new(&m.source), path);
        assert!(m.options.contains("ro"));
        assert_eq!(p.env["SRCOS_MANIFEST"], "/run/srcOS/app.srcapp");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn app_payload_is_the_first_lower_when_root_exists() {
        let root = std::env::temp_dir().join(format!("srcos-payload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("usr/lib/app")).unwrap();
        let root_s = root.to_string_lossy().replace('\\', "/");
        std::env::set_var("HOME", "/home/tester");
        let app = App::parse(&format!(
            "[app]\nid = \"a.b\"\nname = \"B\"\npersonality = \"native\"\nexec = \"usr/lib/app/b\"\n\n\
             [fs]\nisolate = true\nroot = \"{root_s}\"\n"
        ))
        .unwrap();
        let p = build_plan(&app, None).unwrap();
        assert_eq!(p.lowers[0], root_s);
        assert!(p.lowers.len() >= 2);
        assert!(p
            .mounts
            .iter()
            .any(|m| m.fstype == "overlay" && m.options.contains(&format!("lowerdir={root_s}:"))));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn overlay_options_carry_lower_upper_work() {
        std::env::set_var("HOME", "/home/tester");
        let p = build_plan(&firefox(), None).unwrap();
        let root_mount = p.mounts.iter().find(|m| m.fstype == "overlay").unwrap();
        assert!(root_mount.options.contains("lowerdir="));
        assert!(root_mount.options.contains("upperdir="));
        assert!(root_mount.options.contains("workdir="));
    }

    #[test]
    fn foreign_windows_get_a_namespaced_app_id_and_loader() {
        std::env::set_var("HOME", "/home/tester");
        let app = App::parse(
            r#"
[app]
id = "com.example.tool"
name = "Tool"
personality = "win32"
exec = "opt/com.example.tool/tool.exe"

[fs]
root = "~/.srcos/apps/com.example.tool/root"
"#,
        )
        .unwrap();
        let p = build_plan(&app, None).unwrap();
        assert_eq!(
            p.env["SRCOS_WAYLAND_APP_ID"],
            "srcos-win32-com.example.tool"
        );
        assert_eq!(
            p.env["SRCOS_DESKTOP_FILE"],
            "srcos-com.example.tool.desktop"
        );
        assert!(p
            .mounts
            .iter()
            .any(|m| m.source == "/opt/srcOS/libexec" && m.options.contains("rbind")));
        // A win32 app must never be given a Linux loader.
        assert_eq!(p.loader.as_deref(), Some("/opt/srcOS/libexec/srcnt"));
    }

    #[test]
    fn percent_decoding_handles_spaces_and_bad_input() {
        assert_eq!(percent_decode("a%20b"), "a b");
        assert_eq!(percent_decode("%2Ftmp%2Fx"), "/tmp/x");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
    }
}
