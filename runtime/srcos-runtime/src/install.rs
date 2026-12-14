//! `srcos-runtime install` — make a foreign program a first-class srcOS app.
//!
//! Installing is deliberately boring and local. We detect the personality from
//! the file's *bytes* (via `srcabi::detect`, the same code the kernel and the
//! boot log use), copy the payload into the app's private writable root, and
//! write two small text files:
//!
//! * `~/.srcos/apps/<id>.srcapp` — the manifest the runtime consumes.
//! * `~/.local/share/applications/srcos-<id>.desktop` — the launcher KDE shows,
//!   carrying the Wayland app id `srcos-<personality>-<id>` so the compositor,
//!   the plasmoid and the KWin integration can all recognise the window.
//!
//! There is no package manager and nothing is written outside the user's home.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use srcabi::detect::{detect, Evidence};
use srcapp::{App, Display, Fs, LinuxConf, Personality};

/// Everything the CLI has to decide before touching the filesystem. Passing
/// directories in (instead of reading `$HOME` here) keeps `install` testable.
#[derive(Debug, Clone)]
pub struct Request {
    pub source: PathBuf,
    pub apps_dir: PathBuf,
    pub applications_dir: Option<PathBuf>,
    pub id: Option<String>,
    pub name: Option<String>,
    pub distro: Option<String>,
    pub shim: Option<String>,
    pub force: bool,
}

#[derive(Debug, Clone)]
pub struct Installed {
    pub app: App,
    pub manifest: PathBuf,
    pub desktop: Option<PathBuf>,
    pub payload: Option<PathBuf>,
    pub evidence: Evidence,
    /// Something the user should know (e.g. "Waydroid installs the APK itself").
    pub note: Option<String>,
}

/// What `classify` found: the personality, why, and the identity we would give
/// the app if the user does not supply one.
#[derive(Debug, Clone)]
pub struct Probe {
    pub personality: Personality,
    pub evidence: Evidence,
    pub id: String,
    /// Human name from a bundle (`CFBundleDisplayName` / `CFBundleName`).
    pub name: Option<String>,
    /// Bundle executable name (`CFBundleExecutable`).
    pub executable: Option<String>,
}

/// Inspect a file without writing anything. `install` and `open` share this so
/// an already-installed app can be found again from the file the user clicked.
pub fn classify(source: &Path) -> Result<Probe, String> {
    if !source.exists() {
        return Err(format!("no such file: {}", source.display()));
    }
    let bytes = read_probe(source)?;
    let path_str = source.to_string_lossy();
    let (abi_personality, evidence) = detect(&path_str, &bytes).ok_or_else(|| {
        format!(
            "cannot tell what `{}` is: not ELF, PE, Mach-O or APK, and the name is not a known extension",
            source.display()
        )
    })?;
    let personality = map_personality(abi_personality);

    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "app".into());
    let mut probe = Probe {
        personality,
        evidence,
        id: format!("local.{}", slug(&stem)),
        name: None,
        executable: None,
    };

    if matches!(personality, Personality::Darwin) && source.is_dir() {
        let bundle = Bundle::read(source)?;
        if let Some(identifier) = &bundle.identifier {
            probe.id = sanitize_id(identifier);
        }
        probe.name = bundle.name;
        probe.executable = bundle.executable;
    }
    Ok(probe)
}

pub fn install(req: &Request) -> Result<Installed, String> {
    let source = &req.source;
    if !source.exists() {
        return Err(format!("no such file: {}", source.display()));
    }

    // Directory bundles are identified by name; everything else by content.
    let detected = classify(source)?;
    let personality = detected.personality;
    let evidence = detected.evidence;

    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "app".into());
    let file_name = source
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| stem.clone());

    let id = req.id.clone().unwrap_or_else(|| detected.id.clone());
    if !is_valid_id(&id) {
        return Err(format!(
            "`{id}` is not a valid app id (letters, digits, '.', '-', '_', and at least one '.')"
        ));
    }

    let name = req
        .name
        .clone()
        .or(detected.name.clone())
        .unwrap_or_else(|| title_case(&stem));

    let app_dir = req.apps_dir.join(&id);
    let root = app_dir.join("root");
    let manifest_path = req.apps_dir.join(format!("{id}.srcapp"));
    if manifest_path.exists() && !req.force {
        return Err(format!(
            "{} is already installed (use --force to replace it)",
            manifest_path.display()
        ));
    }

    let mut note = None;
    let mut payload = None;
    let mut distro = None;
    let mut lower = Vec::new();
    let mut linux = LinuxConf::default();

    let exec = match personality {
        Personality::Native => {
            // /opt is outside the host /usr bind that native apps get, so the
            // payload stays visible next to the system libraries.
            let dest = root.join("opt").join(&id).join(&file_name);
            copy_payload(source, &dest)?;
            payload = Some(dest.clone());
            format!("opt/{id}/{file_name}")
        }
        Personality::Linux => {
            let d = req
                .distro
                .clone()
                .unwrap_or_else(|| "debian:bookworm".into());
            let dest = root.join("usr/lib").join(&id).join(&file_name);
            copy_payload(source, &dest)?;
            payload = Some(dest.clone());
            lower.push(format!("sysroot:{d}"));
            linux = LinuxConf {
                loader: "lib64/ld-linux-x86-64.so.2".into(),
                shim: req.shim.clone().unwrap_or_else(|| "glibc-2.36".into()),
            };
            distro = Some(d);
            format!("usr/lib/{id}/{file_name}")
        }
        Personality::Win32 => {
            let dest = root.join("opt").join(&id).join(&file_name);
            copy_payload(source, &dest)?;
            payload = Some(dest.clone());
            format!("opt/{id}/{file_name}")
        }
        Personality::Darwin => {
            if source.is_dir() {
                let dest = root.join("Applications").join(&file_name);
                copy_payload(source, &dest)?;
                payload = Some(dest.clone());
                let exe = detected
                    .executable
                    .clone()
                    .unwrap_or_else(|| stem.clone());
                let inner = format!("Applications/{file_name}/Contents/MacOS/{exe}");
                if !dest.join("Contents/MacOS").join(&exe).exists() {
                    note = Some(format!(
                        "bundle has no Contents/MacOS/{exe}; edit app.exec in {}",
                        manifest_path.display()
                    ));
                }
                inner
            } else {
                let dest = root.join("opt").join(&id).join(&file_name);
                copy_payload(source, &dest)?;
                payload = Some(dest.clone());
                format!("opt/{id}/{file_name}")
            }
        }
        Personality::Android => {
            // Waydroid owns the APK; the manifest only names the package.
            note = Some(
                "Android apps live in Waydroid: run `srcos-waydroid install <apk>` (or open the APK) \
                 so the package exists, then launch this app"
                    .into(),
            );
            id.clone()
        }
    };

    let root_field = display_root(&root, &home_dir());
    let app = App {
        id: id.clone(),
        name,
        personality,
        distro,
        exec,
        args: Vec::new(),
        fs: Fs {
            isolate: true,
            root: root_field,
            lower,
            bind: Vec::new(),
        },
        display: Display {
            protocol: "wayland".into(),
            integrate: "kde".into(),
        },
        linux,
    };

    let text = app.to_manifest();
    // Never write a manifest the parser cannot read back.
    App::parse(&text).map_err(|e| format!("internal error: generated manifest is invalid: {e}"))?;
    if let Some(parent) = manifest_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("creating {}: {e}", parent.display()))?;
    }
    fs::write(&manifest_path, &text)
        .map_err(|e| format!("writing {}: {e}", manifest_path.display()))?;

    let desktop = match &req.applications_dir {
        Some(dir) => {
            let path = dir.join(format!("srcos-{id}.desktop"));
            fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
            fs::write(&path, desktop_entry(&app, &manifest_path))
                .map_err(|e| format!("writing {}: {e}", path.display()))?;
            Some(path)
        }
        None => None,
    };

    Ok(Installed {
        app,
        manifest: manifest_path,
        desktop,
        payload,
        evidence,
        note,
    })
}

/// The Wayland `app_id` / StartupWMClass for a manifest. The personality is part
/// of the name so KDE can style foreign windows without inspecting their pixels.
pub fn window_app_id(app: &App) -> String {
    format!("srcos-{}-{}", app.personality.as_str(), app.id)
}

fn desktop_entry(app: &App, manifest: &Path) -> String {
    let id = window_app_id(app);
    let categories = match app.personality {
        Personality::Linux | Personality::Native => "Utility;",
        Personality::Win32 => "Utility;",
        Personality::Darwin => "Utility;",
        Personality::Android => "Utility;",
    };
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.5\n\
         Name={name}\n\
         Comment={personality} application installed by srcOS\n\
         Exec=/opt/srcOS/bin/srcos-runtime exec \"{manifest}\"\n\
         TryExec=/opt/srcOS/bin/srcos-runtime\n\
         Icon=application-x-executable\n\
         Terminal=false\n\
         Categories={categories}\n\
         StartupNotify=true\n\
         StartupWMClass={id}\n\
         X-KDE-StartupWMClass={id}\n\
         X-SRCOS-Personality={personality}\n\
         X-SRCOS-Manifest={manifest}\n\
         X-SRCOS-AppId={appid}\n",
        name = desktop_escape(&app.name),
        personality = app.personality.as_str(),
        manifest = manifest.display(),
        appid = app.id,
    )
}

/// Desktop entries are ini-ish: newlines and tabs would break the file.
fn desktop_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', " ").replace('\t', " ")
}

fn map_personality(p: srcabi::Personality) -> Personality {
    match p {
        srcabi::Personality::Native => Personality::Native,
        srcabi::Personality::Linux => Personality::Linux,
        srcabi::Personality::Win32 => Personality::Win32,
        srcabi::Personality::Darwin => Personality::Darwin,
        srcabi::Personality::Android => Personality::Android,
    }
}

/// Read enough of a file to classify it. APK detection scans up to 1 MiB for
/// `AndroidManifest.xml`; everything else needs a handful of bytes.
fn read_probe(path: &Path) -> Result<Vec<u8>, String> {
    if path.is_dir() {
        return Ok(Vec::new());
    }
    let reader = fs::File::open(path).map_err(|e| format!("opening {}: {e}", path.display()))?;
    let mut buf = Vec::new();
    reader
        .take(1 << 20)
        .read_to_end(&mut buf)
        .map_err(|e| format!("reading {}: {e}", path.display()))?;
    Ok(buf)
}

fn copy_payload(source: &Path, dest: &Path) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("creating {}: {e}", parent.display()))?;
    }
    // `--force` replaces the payload but never the app's writable root (that is
    // user data). Removing just the install target makes reinstall idempotent,
    // including for symlinks inside bundles.
    if let Ok(meta) = fs::symlink_metadata(dest) {
        if meta.is_dir() && !meta.file_type().is_symlink() {
            fs::remove_dir_all(dest)
        } else {
            fs::remove_file(dest)
        }
        .map_err(|e| format!("replacing {}: {e}", dest.display()))?;
    }
    copy_tree(source, dest).map_err(|e| format!("copying {} -> {}: {e}", source.display(), dest.display()))
}

fn copy_tree(source: &Path, dest: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(source)?;
    if meta.file_type().is_symlink() {
        copy_symlink(source, dest)
    } else if meta.is_dir() {
        fs::create_dir_all(dest)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_tree(&entry.path(), &dest.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(source, dest).map(|_| ())
    }
}

#[cfg(unix)]
fn copy_symlink(source: &Path, dest: &Path) -> io::Result<()> {
    let target = fs::read_link(source)?;
    std::os::unix::fs::symlink(target, dest)
}

/// Windows has no portable symlinks without extra privileges; dereferencing the
/// target is the safe choice for app bundles.
#[cfg(not(unix))]
fn copy_symlink(source: &Path, dest: &Path) -> io::Result<()> {
    let meta = fs::metadata(source)?;
    if meta.is_dir() {
        copy_tree(source, dest)
    } else {
        fs::copy(source, dest).map(|_| ())
    }
}

/// A macOS bundle's identity, read from `Contents/Info.plist` without a plist
/// dependency. Only the three keys we need are looked up.
#[derive(Debug, Default)]
struct Bundle {
    identifier: Option<String>,
    name: Option<String>,
    executable: Option<String>,
}

impl Bundle {
    fn read(dir: &Path) -> Result<Self, String> {
        let plist = dir.join("Contents/Info.plist");
        let Ok(text) = fs::read_to_string(&plist) else {
            return Ok(Self::default());
        };
        Ok(Self {
            identifier: plist_value(&text, "CFBundleIdentifier"),
            name: plist_value(&text, "CFBundleDisplayName")
                .or_else(|| plist_value(&text, "CFBundleName")),
            executable: plist_value(&text, "CFBundleExecutable"),
        })
    }
}

/// Find `<key>KEY</key>` and return the following `<string>value</string>`.
/// Handles the XML plist layout used by real bundles; binary plists return None.
fn plist_value(text: &str, key: &str) -> Option<String> {
    let needle = format!("<key>{key}</key>");
    let at = text.find(&needle)? + needle.len();
    let rest = &text[at..];
    let start = rest.find("<string>")? + "<string>".len();
    let rest = &rest[start..];
    let end = rest.find("</string>")?;
    let value = rest[..end].trim();
    if value.is_empty() || value.contains('<') {
        None
    } else {
        Some(unescape_xml(value))
    }
}

fn unescape_xml(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

/// Identifier fragments: lowercase, `[a-z0-9]`, single separators, and a dot
/// somewhere. `Notepad++ (x64).exe` becomes `local.notepad-x64`.
pub fn slug(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "app".into()
    } else {
        out
    }
}

fn sanitize_id(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    for c in id.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
            out.push(c.to_ascii_lowercase());
        }
    }
    if out.is_empty() || !out.contains('.') {
        format!("local.{}", slug(id))
    } else {
        out
    }
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.contains('.')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

fn title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut start = true;
    for c in s.chars() {
        match c {
            '-' | '_' | '.' => {
                out.push(' ');
                start = true;
            }
            c if start => {
                out.extend(c.to_uppercase());
                start = false;
            }
            c => out.push(c),
        }
    }
    let out = out.trim().to_string();
    if out.is_empty() {
        "Application".into()
    } else {
        out
    }
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
}

/// Manifests prefer `~` so they survive a home directory rename.
fn display_root(root: &Path, home: &Option<PathBuf>) -> String {
    if let Some(home) = home {
        if let Ok(rel) = root.strip_prefix(home) {
            return format!("~/{}", rel.to_string_lossy().replace('\\', "/"));
        }
    }
    root.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_stable_and_safe() {
        assert_eq!(slug("Notepad++ (x64)"), "notepad-x64");
        assert_eq!(slug("  weird__ name..exe"), "weird-name-exe");
        assert_eq!(slug("***"), "app");
        assert_eq!(slug("Ünïcode"), "n-code");
    }

    #[test]
    fn titles_are_human() {
        assert_eq!(title_case("notepad++"), "Notepad++");
        assert_eq!(title_case("my_cool-app"), "My Cool App");
        assert_eq!(title_case(""), "Application");
    }

    #[test]
    fn ids_from_bundles_are_sanitized() {
        assert_eq!(sanitize_id("com.apple.Safari"), "com.apple.safari");
        assert_eq!(sanitize_id("Safari"), "local.safari");
        assert_eq!(sanitize_id("org.example.my app!"), "org.example.myapp");
    }

    #[test]
    fn plist_lookup_reads_real_layout() {
        let plist = r#"<?xml version="1.0"?>
<plist><dict>
  <key>CFBundleIdentifier</key><string>com.example.Notes</string>
  <key>CFBundleName</key><string>Notes &amp; Things</string>
  <key>CFBundleExecutable</key><string>Notes</string>
</dict></plist>"#;
        assert_eq!(
            plist_value(plist, "CFBundleIdentifier").as_deref(),
            Some("com.example.Notes")
        );
        assert_eq!(
            plist_value(plist, "CFBundleName").as_deref(),
            Some("Notes & Things")
        );
        assert_eq!(plist_value(plist, "CFBundleVersion"), None);
    }

    #[test]
    fn real_app_id_and_desktop_entry() {
        let app = App::parse(
            r#"
[app]
id = "local.notepad"
name = "Notepad"
personality = "win32"
exec = "opt/local.notepad/notepad.exe"

[fs]
root = "~/.srcos/apps/local.notepad/root"
"#,
        )
        .unwrap();
        assert_eq!(window_app_id(&app), "srcos-win32-local.notepad");
        let entry = desktop_entry(&app, Path::new("/home/u/.srcos/apps/local.notepad.srcapp"));
        assert!(entry.contains("StartupWMClass=srcos-win32-local.notepad"));
        assert!(entry.contains("X-SRCOS-Personality=win32"));
        assert!(entry.contains("exec \"/home/u/.srcos/apps/local.notepad.srcapp\""));
    }

    #[test]
    fn installs_a_pe_into_a_private_root() {
        let base = std::env::temp_dir().join(format!(
            "srcos-install-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        let apps = base.join("apps");
        let desktop = base.join("applications");
        fs::create_dir_all(&apps).unwrap();

        let exe = base.join("Notepad.exe");
        let mut bytes = b"MZ".to_vec();
        bytes.resize(0x200, 0);
        fs::write(&exe, &bytes).unwrap();

        let installed = install(&Request {
            source: exe,
            apps_dir: apps.clone(),
            applications_dir: Some(desktop),
            id: None,
            name: None,
            distro: None,
            shim: None,
            force: false,
        })
        .unwrap();

        assert_eq!(installed.app.id, "local.notepad");
        assert_eq!(installed.app.personality, Personality::Win32);
        assert_eq!(installed.app.exec, "opt/local.notepad/Notepad.exe");
        assert_eq!(installed.evidence, Evidence::Pe);
        assert!(installed
            .payload
            .as_ref()
            .unwrap()
            .ends_with("root/opt/local.notepad/Notepad.exe"));
        assert!(installed.payload.as_ref().unwrap().exists());

        let reread = App::from_path(&installed.manifest).unwrap();
        assert_eq!(reread.id, "local.notepad");
        assert!(
            reread.fs.root.ends_with("/apps/local.notepad/root"),
            "unexpected root: {}",
            reread.fs.root
        );
        assert!(installed
            .desktop
            .as_ref()
            .unwrap()
            .ends_with("srcos-local.notepad.desktop"));

        // Re-installing must refuse instead of silently changing a manifest.
        let again = install(&Request {
            source: base.join("Notepad.exe"),
            apps_dir: apps,
            applications_dir: None,
            id: None,
            name: None,
            distro: None,
            shim: None,
            force: false,
        });
        assert!(again.unwrap_err().contains("already installed"));

        let _ = fs::remove_dir_all(&base);
    }
}
