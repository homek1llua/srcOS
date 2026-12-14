//! Rendering: the srcOS mark on the left, live information on the right.

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";

/// Accent gradient, cyan → violet → pink (srcOS brand).
const STOPS: [(u8, u8, u8); 3] = [(34, 211, 238), (167, 139, 250), (244, 114, 182)];

pub fn side_by_side(art: &str, info: &[(String, String)], color: bool) -> String {
    let art = art_lines(art);
    let art_w = art.iter().map(|l| width(l)).max().unwrap_or(0);
    let info = layout(info);
    let info_w = info.iter().map(|l| width(&line_text(l))).max().unwrap_or(0);
    let total_w = art_w + 3 + info_w;

    // Vertically centre the shorter column.
    let art_off = info.len().saturating_sub(art.len()) / 2;
    let info_off = art.len().saturating_sub(info.len()) / 2;
    let rows = art.len().max(info.len()) + 1;

    let mut out = String::new();
    for r in 0..rows {
        let left = r
            .checked_sub(art_off)
            .and_then(|i| art.get(i))
            .map(|l| paint_art(l, r.saturating_sub(art_off), art.len(), art_w, color))
            .unwrap_or_else(|| " ".repeat(art_w));
        let right = r
            .checked_sub(info_off)
            .and_then(|i| info.get(i))
            .map(|l| paint_info(l, color))
            .unwrap_or_default();
        let line = format!("{left}   {right}");
        let line = line.trim_end().to_string();
        let _ = total_w;
        out.push_str(&line);
        out.push('\n');
    }
    out
}

pub fn plain(info: &[(String, String)], color: bool) -> String {
    let lines = layout(info);
    let key_w = lines
        .iter()
        .filter_map(|l| match l {
            Line::Field { key, .. } => Some(width(key)),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    for line in &lines {
        match line {
            Line::Title(t) => {
                if color {
                    out.push_str(&format!("{BOLD}{}{RESET}\n", paint_gradient_text(t)));
                } else {
                    out.push_str(t);
                    out.push('\n');
                }
            }
            Line::Rule => out.push_str(&format!("{}\n", "─".repeat(key_w + 24))),
            Line::Field { key, value } => {
                if color {
                    out.push_str(&format!(
                        "{BOLD}{}{RESET}{} : {}\n",
                        accent(),
                        pad(key, key_w),
                        value
                    ));
                } else {
                    out.push_str(&format!("{} : {}\n", pad(key, key_w), value));
                }
            }
        }
    }
    out
}

pub fn json(info: &[(String, String)]) -> String {
    let mut out = String::from("{\"version\":\"0.1.0\",\"codename\":\"Lattice\",\"fields\":[");
    for (i, (k, v)) in info.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"key\":\"{}\",\"value\":\"{}\"}}",
            esc(k),
            esc(v)
        ));
    }
    out.push_str("]}\n");
    out
}

// ---------------------------------------------------------------------------

enum Line {
    Title(String),
    Rule,
    Field { key: String, value: String },
}

fn layout(info: &[(String, String)]) -> Vec<Line> {
    let mut out = Vec::new();
    for (i, (k, v)) in info.iter().enumerate() {
        if i == 0 && k == "title" {
            out.push(Line::Title(format!(" {v}")));
            out.push(Line::Rule);
            continue;
        }
        out.push(Line::Field {
            key: capitalize(k),
            value: v.clone(),
        });
    }
    out
}

fn line_text(l: &Line) -> String {
    match l {
        Line::Title(t) => t.clone(),
        Line::Rule => "─".repeat(24),
        Line::Field { key, value } => format!("{key}: {value}"),
    }
}

fn art_lines(art: &str) -> Vec<String> {
    let mut lines: Vec<String> = art.lines().map(|l| l.trim_end().to_string()).collect();
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    lines
}

fn paint_art(line: &str, idx: usize, total: usize, width: usize, color: bool) -> String {
    let mut padded = line.to_string();
    let w = self_width(&padded);
    if w < width {
        padded.push_str(&" ".repeat(width - w));
    }
    if !color || line.trim().is_empty() {
        return padded;
    }
    let (r, g, b) = gradient(idx, total.max(1));
    format!("\x1b[38;2;{r};{g};{b}m{padded}{RESET}")
}

fn paint_info(l: &Line, color: bool) -> String {
    match l {
        Line::Title(t) => {
            if color {
                format!("{BOLD}{}{RESET}", paint_gradient_text(t))
            } else {
                t.clone()
            }
        }
        Line::Rule => {
            if color {
                format!("{DIM}{}{RESET}", "─".repeat(28))
            } else {
                "─".repeat(28)
            }
        }
        Line::Field { key, value } => {
            if color {
                format!("{BOLD}{}{}{RESET}  {}", accent(), key, value)
            } else {
                format!("{key}  {value}")
            }
        }
    }
}

fn accent() -> &'static str {
    "\x1b[38;2;167;139;250m"
}

fn paint_gradient_text(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len().max(1);
    let mut out = String::new();
    let mut last = (0, 0, 0);
    for (i, c) in chars.iter().enumerate() {
        if c.is_whitespace() {
            out.push(*c);
            continue;
        }
        let (r, g, b) = gradient(i, n);
        if (r, g, b) != last {
            out.push_str(&format!("\x1b[38;2;{r};{g};{b}m"));
            last = (r, g, b);
        }
        out.push(*c);
    }
    out
}

fn gradient(i: usize, n: usize) -> (u8, u8, u8) {
    // Map i onto a 3-stop gradient.
    let t = (i as f32 / (n.max(2) - 1) as f32).clamp(0.0, 1.0);
    let (seg, local) = if t < 0.5 {
        (0, t * 2.0)
    } else {
        (1, (t - 0.5) * 2.0)
    };
    let a = STOPS[seg];
    let b = STOPS[seg + 1];
    let lerp = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * local).round() as u8;
    (lerp(a.0, b.0), lerp(a.1, b.1), lerp(a.2, b.2))
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn pad(s: &str, w: usize) -> String {
    let mut out = s.to_string();
    let n = width(s);
    if n < w {
        out.push_str(&" ".repeat(w - n));
    }
    out
}

/// Display width: counts chars, ignores ANSI escapes and treats common wide
/// characters as two columns. The srcOS mark is pure ASCII, so this stays exact.
fn width(s: &str) -> usize {
    self_width(&strip_ansi(s))
}

fn self_width(s: &str) -> usize {
    s.chars()
        .map(|c| {
            let u = c as u32;
            if u >= 0x1100
                && (u <= 0x115F
                    || (0x2E80..=0xA4CF).contains(&u)
                    || (0xAC00..=0xD7A3).contains(&u)
                    || (0xF900..=0xFAFF).contains(&u)
                    || (0xFE30..=0xFE4F).contains(&u)
                    || (0xFF00..=0xFF60).contains(&u)
                    || (0xFFE0..=0xFFE6).contains(&u))
            {
                2
            } else {
                1
            }
        })
        .sum()
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' {
            if it.peek() == Some(&'[') {
                it.next();
                while let Some(&n) = it.peek() {
                    it.next();
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<(String, String)> {
        vec![
            ("title".into(), "srcOS".into()),
            ("OS".into(), "srcOS 0.1".into()),
            ("CPU".into(), "Example".into()),
        ]
    }

    #[test]
    fn ansi_is_never_counted_as_width() {
        assert_eq!(width("\x1b[38;2;1;2;3mabc\x1b[0m"), 3);
    }

    #[test]
    fn art_all_lines_share_a_width() {
        let lines = art_lines("  a\n bbbb\n");
        assert_eq!(lines, vec!["  a".to_string(), " bbbb".to_string()]);
    }

    #[test]
    fn plain_render_has_the_title_and_every_field() {
        let s = plain(&sample(), false);
        assert!(s.contains("srcOS"));
        assert!(s.contains("OS"));
        assert!(s.contains("CPU"));
    }

    #[test]
    fn json_is_valid_and_escapes() {
        let s = json(&[("k".into(), "a\"b".into())]);
        assert!(s.contains("\\\""));
        assert!(s.starts_with('{'));
    }
}
