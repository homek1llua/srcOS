//! srcOS kernel entry point.
//!
//! This is the freestanding side of the design in `docs/architecture.md`: a
//! `no_std` x86_64 kernel that boots under Limine, owns one syscall surface,
//! and tags every process with one of five ABI personalities. The syscall
//! dispatch logic itself lives in `srcabi`, which is also unit-tested on the
//! host, so the rules are verified even though this binary cannot be run here.

#![no_std]
#![no_main]

mod fb;
mod limine;
mod serial;

use core::panic::PanicInfo;
use srcabi::{detect, Personality};

macro_rules! kprint {
    ($($arg:tt)*) => {{
        use core::fmt::Write as _;
        let _ = write!($crate::serial::Out, $($arg)*);
    }};
}

macro_rules! kprintln {
    () => {
        kprint!("\n")
    };
    ($($arg:tt)*) => {{
        use core::fmt::Write as _;
        let _ = writeln!($crate::serial::Out, $($arg)*);
    }};
}

core::arch::global_asm!(
    r#"
    .section .text.entry, "ax"
    .global _start
    .type _start, @function
_start:
    and rsp, -16
    xor rbp, rbp
    call kmain
.Lhalt:
    cli
    hlt
    jmp .Lhalt
    .size _start, . - _start
    "#
);

/// `(personality, name, how it is hosted)`
const PERSONALITIES: [(Personality, &str, &str); 5] = [
    (Personality::Native, "native", "srcOS libc: srcld + libsrc"),
    (
        Personality::Linux,
        "linux",
        "own ELF loader + distro sysroots",
    ),
    (Personality::Win32, "win32", "srcNT + srcwin, no Wine"),
    (Personality::Darwin, "darwin", "Darling userspace"),
    (Personality::Android, "android", "Waydroid, Linux ABI"),
];

fn name(p: Personality) -> &'static str {
    match p {
        Personality::Native => "native",
        Personality::Linux => "linux",
        Personality::Win32 => "win32",
        Personality::Darwin => "darwin",
        Personality::Android => "android",
    }
}

fn halt() -> ! {
    loop {
        unsafe { core::arch::asm!("cli; hlt", options(nomem, nostack)) };
    }
}

#[no_mangle]
pub extern "C" fn kmain() -> ! {
    serial::init();

    kprintln!();
    kprintln!("srcOS 0.1.0 \"Lattice\" - kernel");
    kprintln!("===========================");

    let base = limine::base_revision();
    if base.supported {
        kprintln!(
            "limine        protocol ok (base revision {})",
            base.revision
        );
    } else {
        kprintln!(
            "limine        UNSUPPORTED bootloader revision {}",
            base.revision
        );
    }
    kprintln!(
        "stack         {}",
        if limine::stack_size_supported() {
            "256 KiB, requested through the protocol"
        } else {
            "bootloader default"
        }
    );

    let hhdm = limine::hhdm_offset();
    if hhdm != 0 {
        kprintln!("hhdm          0x{hhdm:016x}");
    }

    let (usable, total, regions) = limine::memory_summary();
    kprintln!(
        "memory        {} MiB usable of {} MiB, {} regions",
        usable >> 20,
        total >> 20,
        regions
    );

    match limine::framebuffer() {
        Some(framebuffer) => {
            kprintln!(
                "framebuffer   {}x{} @ {} bpp, pitch {}",
                framebuffer.width,
                framebuffer.height,
                framebuffer.bpp,
                framebuffer.pitch
            );
            match fb::paint(framebuffer) {
                Ok(()) => kprintln!("display       gradient + personality band painted"),
                Err(e) => kprintln!("display       skipped: {e}"),
            }
        }
        None => kprintln!("framebuffer   none (headless boot)"),
    }

    kprintln!();
    kprintln!("personalities (one kernel, five ABIs):");
    for (p, label, host) in PERSONALITIES {
        kprintln!(
            "  {label:<8} {:<38} is_linux_abi={}",
            host,
            p.is_linux_abi()
        );
    }

    let modules = limine::modules();
    kprintln!();
    kprintln!("boot modules  {}", modules.len());
    for &module in modules {
        if module.is_null() {
            continue;
        }
        let file = unsafe { &*module };
        let path = limine::file_path(file);
        let bytes = limine::file_bytes(file);
        match detect::detect(path, bytes) {
            Some((p, evidence)) => kprintln!(
                "  {path:<30} -> {:<8} ({}), {} bytes",
                name(p),
                evidence.as_str(),
                bytes.len()
            ),
            None => kprintln!(
                "  {path:<30} -> not executable or a manifest, {} bytes",
                bytes.len()
            ),
        }
    }

    kprintln!();
    kprintln!("handoff       kernel ready for /sbin/init");
    halt();
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    kprintln!();
    kprintln!("*** kernel panic ***");
    kprintln!("{info}");
    halt();
}
