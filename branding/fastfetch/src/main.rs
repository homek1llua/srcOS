//! srcOS system information frontend.
//!
//! Renders the srcOS mark (from `branding/ascii-art.txt`) beside live system
//! information. It is dependency-free and runs on srcOS, any Linux, macOS and
//! Windows, so it doubles as a smoke test for the cross-personality toolchain.

use std::process::ExitCode;

mod info;
mod render;

const EMBEDDED_ART: &str = include_str!("../../../branding/ascii-art.txt");
const VERSION: &str = "0.1.0";
const CODENAME: &str = "Lattice";

struct Options {
    art_path: Option<String>,
    color: bool,
    show_art: bool,
    json: bool,
}

fn main() -> ExitCode {
    let opts = match parse_args() {
        Ok(o) => o,
        Err(msg) => {
            eprintln!("fastfetch: {msg}");
            eprintln!("usage: fastfetch [--art FILE] [--no-art] [--no-color] [--json]");
            return ExitCode::from(2);
        }
    };

    let art = match &opts.art_path {
        Some(path) => match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("fastfetch: cannot read `{path}`: {e}");
                return ExitCode::from(1);
            }
        },
        None => EMBEDDED_ART.to_string(),
    };

    let mut info = info::gather();
    info.insert(
        0,
        (
            "title".into(),
            format!("srcOS {VERSION} \"{CODENAME}\"  ·  one userspace, many ABIs"),
        ),
    );

    if opts.json {
        print!("{}", render::json(&info));
        return ExitCode::SUCCESS;
    }

    let use_color = opts.color && std::env::var_os("NO_COLOR").is_none();
    let out = if opts.show_art {
        render::side_by_side(&art, &info, use_color)
    } else {
        render::plain(&info, use_color)
    };
    print!("{out}");
    ExitCode::SUCCESS
}

fn parse_args() -> Result<Options, String> {
    let mut opts = Options {
        art_path: None,
        color: true,
        show_art: true,
        json: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--art" | "-a" => {
                opts.art_path = Some(args.next().ok_or("--art needs a file path")?);
            }
            "--no-art" => opts.show_art = false,
            "--no-color" => opts.color = false,
            "--json" => opts.json = true,
            "--version" | "-V" => {
                println!("fastfetch {VERSION} (srcOS {CODENAME})");
                std::process::exit(0);
            }
            "--help" | "-h" => {
                println!("usage: fastfetch [--art FILE] [--no-art] [--no-color] [--json]");
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    Ok(opts)
}
