//! `pe` command line: inspect a Windows module the way srcNT will load it.

use std::process::ExitCode;

use pe::{Import, Machine, Pe, Subsystem};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        usage();
        return ExitCode::from(2);
    }
    let mut flags: Vec<&str> = Vec::new();
    let mut files: Vec<&str> = Vec::new();
    for a in &args {
        if a.starts_with('-') {
            flags.push(a);
        } else {
            files.push(a);
        }
    }
    let (command, path) = match files.as_slice() {
        [one] => ("inspect", *one),
        [cmd, file, ..] => (*cmd, *file),
        [] => {
            usage();
            return ExitCode::from(2);
        }
    };
    let path = path.to_string();
    let path = path.as_str();

    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("pe: cannot read `{path}`: {e}");
            return ExitCode::from(1);
        }
    };
    let pe = match Pe::parse(&bytes) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("pe: `{path}`: {e}");
            return ExitCode::from(1);
        }
    };

    let quiet = flags.contains(&"--count") || flags.contains(&"-q");

    match command {
        "inspect" | "info" => inspect(path, &pe),
        "imports" | "deps" => imports(&pe, quiet),
        "exports" => exports(&pe, quiet),
        "check" => return check(&pe),
        other => {
            eprintln!("pe: unknown command `{other}`");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

fn usage() {
    println!(
        "pe — PE/COFF inspector for the srcOS Windows personality

usage:
  pe inspect  <file.exe|dll>
  pe imports  <file> [--count]
  pe exports  <file> [--count]
  pe check    <file>          exit 0 if srcNT can load it"
    );
}

fn inspect(path: &str, p: &Pe) {
    println!("{path}");
    println!(
        "  format        PE{} ({})",
        if p.is_64 { "32+" } else { "32" },
        p.machine.name()
    );
    println!(
        "  kind          {}",
        if p.dll { "DLL" } else { "executable" }
    );
    println!("  subsystem     {}", p.subsystem.name());
    println!("  entry point   0x{:08x}", p.entry_point);
    println!("  image base    0x{:x}", p.image_base);
    println!("  image size    0x{:x} bytes", p.size_of_image);
    println!(
        "  alignment     section 0x{:x} / file 0x{:x}",
        p.section_alignment, p.file_alignment
    );
    println!(
        "  hardening     {}{}{}",
        if p.aslr { "ASLR " } else { "" },
        if p.nx_compat { "NX " } else { "" },
        if p.has_relocations { "RELOC" } else { "" }
    );
    if p.is_dotnet {
        println!("  managed       yes (.NET)");
    }
    if p.has_delay_imports {
        println!("  delay imports yes");
    }
    println!(
        "  imports       {} DLL(s), {} symbol(s)",
        p.imports.len(),
        p.imports.iter().map(|d| d.functions.len()).sum::<usize>()
    );
    println!("  exports       {}", p.exports.len());

    println!("\n  sections:");
    for s in &p.sections {
        println!(
            "    {:<9} {:<6} va=0x{:08x} vsz=0x{:06x} raw=0x{:06x} off=0x{:06x}",
            s.name,
            s.permits(),
            s.virtual_address,
            s.virtual_size,
            s.raw_size,
            s.raw_offset
        );
    }
    println!("\n  data directories:");
    const NAMES: [&str; 16] = [
        "EXPORT",
        "IMPORT",
        "RESOURCE",
        "EXCEPTION",
        "SECURITY",
        "BASERELOC",
        "DEBUG",
        "ARCHITECTURE",
        "GLOBALPTR",
        "TLS",
        "LOAD_CONFIG",
        "BOUND_IMPORT",
        "IAT",
        "DELAY_IMPORT",
        "CLR",
        "RESERVED",
    ];
    for (i, d) in p.data_dirs.iter().enumerate() {
        if d.virtual_address != 0 || d.size != 0 {
            println!(
                "    {:<13} rva=0x{:08x} size=0x{:x}",
                NAMES[i], d.virtual_address, d.size
            );
        }
    }
}

fn imports(p: &Pe, quiet: bool) {
    for dll in &p.imports {
        if quiet {
            println!("{:<32} {}", dll.name, dll.functions.len());
        } else {
            println!("{} ({}):", dll.name, dll.functions.len());
            for f in &dll.functions {
                match f {
                    Import::ByName { hint, name } => println!("  {name}  (hint {hint})"),
                    Import::ByOrdinal(o) => println!("  #{o}"),
                }
            }
        }
    }
}

fn exports(p: &Pe, quiet: bool) {
    for e in &p.exports {
        if quiet {
            println!("{}", e.name);
        } else {
            println!("  {:>5}  0x{:08x}  {}", e.ordinal, e.rva, e.name);
        }
    }
}

fn check(p: &Pe) -> ExitCode {
    let mut problems = Vec::new();
    if !matches!(p.machine, Machine::Amd64 | Machine::I386 | Machine::Arm64) {
        problems.push("unsupported architecture");
    }
    if !matches!(
        p.subsystem,
        Subsystem::WindowsGui | Subsystem::WindowsConsole
    ) {
        problems.push("not a user-mode GUI/console image");
    }
    if !p.nx_compat {
        problems.push("not NX-compatible");
    }
    if problems.is_empty() {
        println!("loadable: {} {}", p.machine.name(), p.subsystem.name());
        ExitCode::SUCCESS
    } else {
        for p in problems {
            eprintln!("not loadable: {p}");
        }
        ExitCode::from(1)
    }
}
