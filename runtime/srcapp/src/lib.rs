//! `srcapp` — the `.srcapp` application manifest.
//!
//! A `.srcapp` file is a strict, line-oriented TOML subset. It is parsed without
//! third-party crates so the same parser runs in the boot environment and in the
//! desktop session. Unknown keys are rejected: a typo must never silently
//! produce an *unisolated* app.
//!
//! ```toml
//! [app]
//! id          = "org.mozilla.firefox"
//! name        = "Firefox"
//! personality = "linux"
//! distro      = "debian:bookworm"
//! exec        = "usr/lib/firefox/firefox"
//! args        = ["--new-instance"]
//!
//! [fs]
//! isolate = true
//! root    = "~/.srcos/apps/org.mozilla.firefox/root"
//! lower   = ["sysroot:debian:bookworm"]
//! bind    = [ { host = "~/Downloads", guest = "/home/user/Downloads", mode = "rw" } ]
//! ```

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::Path;

/// The execution environment an app belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Personality {
    /// Built against srcOS's own libc.
    Native,
    /// ELF binary from another Linux distribution.
    Linux,
    /// Windows PE binary, run by the srcOS NT layer.
    Win32,
    /// macOS bundle, run by Darling.
    Darwin,
    /// Android app, run by Waydroid.
    Android,
}

impl Personality {
    pub fn parse(s: &str) -> Result<Self, ManifestError> {
        Ok(match s {
            "native" => Personality::Native,
            "linux" => Personality::Linux,
            "win32" => Personality::Win32,
            "darwin" => Personality::Darwin,
            "android" => Personality::Android,
            other => {
                return Err(ManifestError::new(format!(
                    "unknown personality `{other}` (expected native|linux|win32|darwin|android)"
                )))
            }
        })
    }

    /// The value stamped on the process and its windows (`_SRCOS_PERSONALITY`).
    pub fn as_str(self) -> &'static str {
        match self {
            Personality::Native => "native",
            Personality::Linux => "linux",
            Personality::Win32 => "win32",
            Personality::Darwin => "darwin",
            Personality::Android => "android",
        }
    }
}

impl fmt::Display for Personality {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindMode {
    Ro,
    Rw,
}

impl BindMode {
    pub fn parse(s: &str) -> Result<Self, ManifestError> {
        match s {
            "ro" => Ok(BindMode::Ro),
            "rw" => Ok(BindMode::Rw),
            other => Err(ManifestError::new(format!(
                "bind mode must be `ro` or `rw`, got `{other}`"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bind {
    pub host: String,
    pub guest: String,
    pub mode: BindMode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fs {
    pub isolate: bool,
    pub root: String,
    /// Lower layers. `sysroot:<distro>:<release>` selects a shared immutable
    /// sysroot; a plain path is used verbatim.
    pub lower: Vec<String>,
    pub bind: Vec<Bind>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Display {
    pub protocol: String,
    pub integrate: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LinuxConf {
    /// Loader path *inside the sysroot* (e.g. `lib64/ld-linux-x86-64.so.2`).
    pub loader: String,
    /// ABI shim profile, e.g. `glibc-2.36`, `musl-1.2`.
    pub shim: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub personality: Personality,
    pub distro: Option<String>,
    pub exec: String,
    pub args: Vec<String>,
    pub fs: Fs,
    pub display: Display,
    pub linux: LinuxConf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestError {
    pub message: String,
}

impl ManifestError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ManifestError {}

impl App {
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, ManifestError> {
        let text = fs::read_to_string(path.as_ref())
            .map_err(|e| ManifestError::new(format!("reading manifest: {e}")))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, ManifestError> {
        let doc = parse_toml_subset(text)?;
        validate_schema(&doc)?;

        let app = doc
            .get("app")
            .ok_or_else(|| ManifestError::new("missing [app] table"))?;

        let id = require_str(app, "app", "id")?;
        if !is_valid_id(&id) {
            return Err(ManifestError::new(format!(
                "app.id `{id}` must be a reverse-DNS identifier (letters, digits, '.', '-', '_')"
            )));
        }
        let name = require_str(app, "app", "name")?;
        let personality = Personality::parse(&require_str(app, "app", "personality")?)?;
        let exec = require_str(app, "app", "exec")?;
        if exec.is_empty() {
            return Err(ManifestError::new("app.exec must not be empty"));
        }
        let distro = opt_str(app, "app", "distro")?;
        let args = opt_str_array(app, "app", "args")?.unwrap_or_default();

        let fs_tbl = doc
            .get("fs")
            .ok_or_else(|| ManifestError::new("missing [fs] table"))?;
        let isolate = opt_bool(fs_tbl, "fs", "isolate")?.unwrap_or(true);
        let root = opt_str(fs_tbl, "fs", "root")?
            .unwrap_or_else(|| format!("~/.srcos/apps/{id}/root"));
        let lower = opt_str_array(fs_tbl, "fs", "lower")?.unwrap_or_default();
        let bind = opt_bind_array(fs_tbl, "fs", "bind")?.unwrap_or_default();

        let display = match doc.get("display") {
            Some(t) => Display {
                protocol: opt_str(t, "display", "protocol")?.unwrap_or_else(|| "wayland".into()),
                integrate: opt_str(t, "display", "integrate")?.unwrap_or_else(|| "kde".into()),
            },
            None => Display {
                protocol: "wayland".into(),
                integrate: "kde".into(),
            },
        };

        let linux = match doc.get("personality.linux") {
            Some(t) => LinuxConf {
                loader: opt_str(t, "personality.linux", "loader")?.unwrap_or_default(),
                shim: opt_str(t, "personality.linux", "shim")?.unwrap_or_default(),
            },
            None => LinuxConf::default(),
        };

        // Conditional requirements.
        if matches!(personality, Personality::Linux) {
            if distro.is_none() && lower.is_empty() {
                return Err(ManifestError::new(
                    "a `linux` app needs `app.distro` or at least one `fs.lower` sysroot",
                ));
            }
            if linux.loader.is_empty() {
                return Err(ManifestError::new(
                    "a `linux` app needs `[personality.linux].loader`",
                ));
            }
        }
        if matches!(personality, Personality::Native) && !lower.is_empty() {
            return Err(ManifestError::new(
                "a `native` app must not stack foreign sysroots",
            ));
        }

        Ok(App {
            id,
            name,
            personality,
            distro,
            exec,
            args,
            fs: Fs {
                isolate,
                root,
                lower,
                bind,
            },
            display,
            linux,
        })
    }
}

impl App {
    /// Render the manifest in the canonical `.srcapp` form.
    ///
    /// `App::parse(&app.to_manifest()) == app` is enforced by a test, so what
    /// `srcos-runtime install` writes is always re-readable by the same parser
    /// (and by the boot-time loader).
    pub fn to_manifest(&self) -> String {
        let mut out = String::new();
        out.push_str("# Generated by srcOS. Edit with `srcos-runtime install --force`.\n");
        out.push_str("[app]\n");
        out.push_str(&format!("id          = {}\n", quote(&self.id)));
        out.push_str(&format!("name        = {}\n", quote(&self.name)));
        out.push_str(&format!(
            "personality = {}\n",
            quote(self.personality.as_str())
        ));
        if let Some(distro) = &self.distro {
            out.push_str(&format!("distro      = {}\n", quote(distro)));
        }
        out.push_str(&format!("exec        = {}\n", quote(&self.exec)));
        if !self.args.is_empty() {
            out.push_str(&format!("args        = {}\n", str_array(&self.args)));
        }

        out.push_str("\n[fs]\n");
        out.push_str(&format!("isolate = {}\n", self.fs.isolate));
        out.push_str(&format!("root    = {}\n", quote(&self.fs.root)));
        if !self.fs.lower.is_empty() {
            out.push_str(&format!("lower   = {}\n", str_array(&self.fs.lower)));
        }
        if !self.fs.bind.is_empty() {
            let binds: Vec<String> = self
                .fs
                .bind
                .iter()
                .map(|b| {
                    format!(
                        "{{ host = {}, guest = {}, mode = {} }}",
                        quote(&b.host),
                        quote(&b.guest),
                        quote(match b.mode {
                            BindMode::Ro => "ro",
                            BindMode::Rw => "rw",
                        })
                    )
                })
                .collect();
            out.push_str(&format!("bind    = [{}]\n", binds.join(", ")));
        }

        out.push_str("\n[display]\n");
        out.push_str(&format!("protocol  = {}\n", quote(&self.display.protocol)));
        out.push_str(&format!("integrate = {}\n", quote(&self.display.integrate)));

        if !self.linux.loader.is_empty() || !self.linux.shim.is_empty() {
            out.push_str("\n[personality.linux]\n");
            if !self.linux.loader.is_empty() {
                out.push_str(&format!("loader = {}\n", quote(&self.linux.loader)));
            }
            if !self.linux.shim.is_empty() {
                out.push_str(&format!("shim   = {}\n", quote(&self.linux.shim)));
            }
        }
        out
    }
}

fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn str_array(items: &[String]) -> String {
    let quoted: Vec<String> = items.iter().map(|s| quote(s)).collect();
    format!("[{}]", quoted.join(", "))
}

/// Reject unknown tables and keys. A typo must fail loudly: silently ignoring
/// `isolate = false` spelled `isloate` would be a security bug.
fn validate_schema(doc: &BTreeMap<String, Table>) -> Result<(), ManifestError> {
    const ALLOWED: &[(&str, &[&str])] = &[
        ("app", &["id", "name", "personality", "distro", "exec", "args"]),
        ("fs", &["isolate", "root", "lower", "bind"]),
        ("display", &["protocol", "integrate"]),
        ("personality.linux", &["loader", "shim"]),
    ];
    for (table, keys) in doc {
        if table.is_empty() {
            if !keys.is_empty() {
                return Err(ManifestError::new(format!(
                    "key `{}` appears before any [table]",
                    keys.keys().next().unwrap()
                )));
            }
            continue;
        }
        let Some((_, allowed)) = ALLOWED.iter().find(|(t, _)| t == table) else {
            return Err(ManifestError::new(format!("unknown table `[{table}]`")));
        };
        for key in keys.keys() {
            if !allowed.contains(&key.as_str()) {
                return Err(ManifestError::new(format!(
                    "unknown key `{key}` in [{table}]"
                )));
            }
        }
    }
    Ok(())
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        && id.contains('.')
}

// ---------------------------------------------------------------------------
// A strict, line-oriented TOML subset.
//
// Supported: `[table]`, `key = "string"`, `key = true|false`, `key = [a, b]`,
// `key = { k = v }`, and `#` comments. Nested tables are flattened with dots.
// Anything else is rejected loudly.
// ---------------------------------------------------------------------------

type Table = BTreeMap<String, Value>;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Value {
    Str(String),
    Bool(bool),
    Int(i64),
    Array(Vec<Value>),
    Inline(Table),
}

impl Value {
    fn as_str(&self, key: &str) -> Result<&str, ManifestError> {
        match self {
            Value::Str(s) => Ok(s),
            _ => Err(ManifestError::new(format!("`{key}` must be a string"))),
        }
    }
    fn as_bool(&self, key: &str) -> Result<bool, ManifestError> {
        match self {
            Value::Bool(b) => Ok(*b),
            _ => Err(ManifestError::new(format!("`{key}` must be true or false"))),
        }
    }
    fn as_array(&self, key: &str) -> Result<&[Value], ManifestError> {
        match self {
            Value::Array(a) => Ok(a),
            _ => Err(ManifestError::new(format!("`{key}` must be an array"))),
        }
    }
}

fn parse_toml_subset(text: &str) -> Result<BTreeMap<String, Table>, ManifestError> {
    let mut doc: BTreeMap<String, Table> = BTreeMap::new();
    let mut current = String::new();
    doc.insert(String::new(), Table::new());

    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0usize;
    while i < lines.len() {
        let lineno = i;
        let line = strip_comment(lines[i]).trim().to_string();
        i += 1;
        if line.is_empty() {
            continue;
        }
        let ctx = |m: String| ManifestError::new(format!("line {}: {m}", lineno + 1));

        if line.starts_with('[') {
            if !line.ends_with(']') || line.len() < 3 {
                return Err(ctx("malformed table header".into()));
            }
            let name = line[1..line.len() - 1].trim();
            if name.is_empty() || !valid_table_name(name) {
                return Err(ctx(format!("invalid table name `{name}`")));
            }
            current = name.to_string();
            doc.entry(current.clone()).or_default();
            continue;
        }

        let (key, rhs) = line
            .split_once('=')
            .ok_or_else(|| ctx("expected `key = value`".into()))?;
        let key = key.trim();
        if !valid_key(key) {
            return Err(ctx(format!("invalid key `{key}`")));
        }
        // A value may span several lines when it is an array or inline table.
        let mut value_text = rhs.trim().to_string();
        while bracket_balance(&value_text) > 0 && i < lines.len() {
            value_text.push(' ');
            value_text.push_str(strip_comment(lines[i]).trim());
            i += 1;
        }
        if bracket_balance(&value_text) != 0 {
            return Err(ctx("unbalanced brackets in value".into()));
        }
        let value = parse_value(&value_text).map_err(|e| ctx(e.message))?;
        doc.get_mut(&current)
            .expect("current table exists")
            .insert(key.to_string(), value);
    }

    Ok(doc)
}

/// Net bracket depth of a value fragment, ignoring brackets inside strings.
fn bracket_balance(s: &str) -> i32 {
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escaped = false;
    for c in s.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_str {
            match c {
                '\\' => escaped = true,
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '[' | '{' => depth += 1,
            ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    depth
}

fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if in_str => escaped = true,
            '"' => in_str = !in_str,
            '#' if !in_str => return &line[..i],
            _ => {}
        }
    }
    line
}

fn valid_table_name(name: &str) -> bool {
    name.split('.')
        .all(|p| valid_key(p) && !p.is_empty())
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn parse_value(s: &str) -> Result<Value, ManifestError> {
    if s.starts_with('"') {
        return parse_string(s).map(Value::Str);
    }
    if s == "true" {
        return Ok(Value::Bool(true));
    }
    if s == "false" {
        return Ok(Value::Bool(false));
    }
    if s.starts_with('[') {
        return parse_array(s).map(Value::Array);
    }
    if s.starts_with('{') {
        return parse_inline_table(s).map(Value::Inline);
    }
    if let Ok(n) = s.parse::<i64>() {
        return Ok(Value::Int(n));
    }
    Err(ManifestError::new(format!("unsupported value `{s}`")))
}

fn parse_string(s: &str) -> Result<String, ManifestError> {
    if !s.starts_with('"') || !s.ends_with('"') || s.len() < 2 {
        return Err(ManifestError::new("unterminated string"));
    }
    let inner = &s[1..s.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some(other) => {
                return Err(ManifestError::new(format!("bad escape `\\{other}`")))
            }
            None => return Err(ManifestError::new("trailing backslash")),
        }
    }
    Ok(out)
}

fn parse_array(s: &str) -> Result<Vec<Value>, ManifestError> {
    let body = balanced_body(s, '[', ']')?;
    let mut out = Vec::new();
    for item in split_top_level(body, ',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        out.push(parse_value(item)?);
    }
    Ok(out)
}

fn parse_inline_table(s: &str) -> Result<Table, ManifestError> {
    let body = balanced_body(s, '{', '}')?;
    let mut table = Table::new();
    for item in split_top_level(body, ',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let (k, v) = item
            .split_once('=')
            .ok_or_else(|| ManifestError::new(format!("inline table entry `{item}` missing `=`")))?;
        let k = k.trim();
        if !valid_key(k) {
            return Err(ManifestError::new(format!("invalid inline key `{k}`")));
        }
        table.insert(k.to_string(), parse_value(v.trim())?);
    }
    Ok(table)
}

fn balanced_body<'a>(s: &'a str, open: char, close: char) -> Result<&'a str, ManifestError> {
    if !s.starts_with(open) || !s.ends_with(close) || s.len() < 2 {
        return Err(ManifestError::new(format!("expected `{open}...{close}`")));
    }
    Ok(&s[open.len_utf8()..s.len() - close.len_utf8()])
}

/// Split on `sep`, ignoring separators inside quotes or nested brackets.
fn split_top_level(s: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escaped = false;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_str {
            match c {
                '\\' => escaped = true,
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '[' | '{' => depth += 1,
            ']' | '}' => depth -= 1,
            c if c == sep && depth == 0 => {
                out.push(&s[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

// ---------------------------------------------------------------------------
// Typed accessors with good error messages.
// ---------------------------------------------------------------------------

fn require_str(t: &Table, table: &str, key: &str) -> Result<String, ManifestError> {
    match t.get(key) {
        Some(v) => v.as_str(&format!("{table}.{key}")).map(str::to_string),
        None => Err(ManifestError::new(format!("missing `{table}.{key}`"))),
    }
}

fn opt_str(t: &Table, table: &str, key: &str) -> Result<Option<String>, ManifestError> {
    match t.get(key) {
        Some(v) => v.as_str(&format!("{table}.{key}")).map(|s| Some(s.to_string())),
        None => Ok(None),
    }
}

fn opt_bool(t: &Table, table: &str, key: &str) -> Result<Option<bool>, ManifestError> {
    match t.get(key) {
        Some(v) => v.as_bool(&format!("{table}.{key}")).map(Some),
        None => Ok(None),
    }
}

fn opt_str_array(t: &Table, table: &str, key: &str) -> Result<Option<Vec<String>>, ManifestError> {
    match t.get(key) {
        None => Ok(None),
        Some(v) => {
            let items = v.as_array(&format!("{table}.{key}"))?;
            let mut out = Vec::with_capacity(items.len());
            for it in items {
                out.push(it.as_str(&format!("{table}.{key}[]"))?.to_string());
            }
            Ok(Some(out))
        }
    }
}

fn opt_bind_array(t: &Table, table: &str, key: &str) -> Result<Option<Vec<Bind>>, ManifestError> {
    match t.get(key) {
        None => Ok(None),
        Some(v) => {
            let items = v.as_array(&format!("{table}.{key}"))?;
            let mut out = Vec::with_capacity(items.len());
            for it in items {
                let Value::Inline(entry) = it else {
                    return Err(ManifestError::new(format!(
                        "`{table}.{key}` entries must be inline tables"
                    )));
                };
                let host = entry
                    .get("host")
                    .ok_or_else(|| ManifestError::new("bind entry missing `host`"))?
                    .as_str("bind.host")?
                    .to_string();
                let guest = entry
                    .get("guest")
                    .ok_or_else(|| ManifestError::new("bind entry missing `guest`"))?
                    .as_str("bind.guest")?
                    .to_string();
                if !guest.starts_with('/') {
                    return Err(ManifestError::new(format!(
                        "bind guest `{guest}` must be an absolute path"
                    )));
                }
                let mode = match entry.get("mode") {
                    Some(m) => BindMode::parse(m.as_str("bind.mode")?)?,
                    None => BindMode::Ro,
                };
                out.push(Bind {
                    host,
                    guest,
                    mode,
                });
            }
            Ok(Some(out))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIREFOX: &str = r#"
# a browser from Debian
[app]
id          = "org.mozilla.firefox"
name        = "Firefox"
personality = "linux"
distro      = "debian:bookworm"
exec        = "usr/lib/firefox/firefox"
args        = ["--new-instance", "-P"]

[fs]
isolate = true
root    = "~/.srcos/apps/org.mozilla.firefox/root"
lower   = ["sysroot:debian:bookworm"]
bind    = [
  { host = "~/Downloads", guest = "/home/user/Downloads", mode = "rw" },
  { host = "~/Pictures",  guest = "/home/user/Pictures",  mode = "ro" },
]

[display]
protocol  = "wayland"
integrate = "kde"

[personality.linux]
loader = "lib64/ld-linux-x86-64.so.2"
shim   = "glibc-2.36"
"#;

    #[test]
    fn parses_a_full_manifest() {
        let app = App::parse(FIREFOX).unwrap();
        assert_eq!(app.id, "org.mozilla.firefox");
        assert_eq!(app.personality, Personality::Linux);
        assert_eq!(app.args, ["--new-instance", "-P"]);
        assert_eq!(app.fs.bind.len(), 2);
        assert_eq!(app.fs.bind[0].mode, BindMode::Rw);
        assert_eq!(app.fs.bind[1].mode, BindMode::Ro);
        assert_eq!(app.linux.shim, "glibc-2.36");
        assert!(app.fs.isolate);
    }

    #[test]
    fn rejects_unknown_personality() {
        let err = App::parse(&FIREFOX.replace("\"linux\"", "\"beos\"")).unwrap_err();
        assert!(err.message.contains("unknown personality"));
    }

    #[test]
    fn rejects_unknown_key() {
        let bad = FIREFOX.replace("isolate = true", "isolate = true\nisloate = false");
        let err = App::parse(&bad).unwrap_err();
        assert!(err.message.contains("unknown key"), "{}", err.message);
        assert!(err.message.contains("isloate"));
    }

    #[test]
    fn requires_loader_for_linux() {
        let bad = FIREFOX.replace("loader = \"lib64/ld-linux-x86-64.so.2\"", "");
        let err = App::parse(&bad).unwrap_err();
        assert!(err.message.contains("loader"));
    }

    #[test]
    fn default_root_is_derived_from_id() {
        let text = FIREFOX.replace(
            "root    = \"~/.srcos/apps/org.mozilla.firefox/root\"",
            "",
        );
        let app = App::parse(&text).unwrap();
        assert_eq!(app.fs.root, "~/.srcos/apps/org.mozilla.firefox/root");
    }

    #[test]
    fn rejects_invalid_id() {
        let bad = FIREFOX.replace("org.mozilla.firefox", "firefox");
        assert!(App::parse(&bad).unwrap_err().message.contains("reverse-DNS"));
    }

    #[test]
    fn comments_do_not_eat_string_hashes() {
        let app = App::parse(&FIREFOX.replace("name        = \"Firefox\"", "name = \"Fire#fox\" # c"))
            .unwrap();
        assert_eq!(app.name, "Fire#fox");
    }

    #[test]
    fn manifest_round_trips() {
        let app = App::parse(FIREFOX).unwrap();
        let again = App::parse(&app.to_manifest()).unwrap();
        assert_eq!(app, again);
    }

    #[test]
    fn manifest_round_trips_with_quoting() {
        let mut app = App::parse(FIREFOX).unwrap();
        app.name = "Quote\" back\\slash\ttab".into();
        app.args = vec!["-a".into(), "".into(), "x y".into()];
        app.fs.bind[0].host = "~/My \"Stuff\"".into();
        let again = App::parse(&app.to_manifest()).unwrap();
        assert_eq!(app, again);
    }

    #[test]
    fn manifest_round_trips_win32() {
        // A personality that carries no Linux loader must not grow one.
        let text = r#"
[app]
id = "com.example.tool"
name = "Tool"
personality = "win32"
exec = "opt/com.example.tool/tool.exe"

[fs]
root = "~/.srcos/apps/com.example.tool/root"

[display]
integrate = "kde"
"#;
        let app = App::parse(text).unwrap();
        let rendered = app.to_manifest();
        assert!(!rendered.contains("[personality.linux]"));
        assert_eq!(app, App::parse(&rendered).unwrap());
    }
}
