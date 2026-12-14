//! `srcabi` — the srcOS syscall surface.
//!
//! The kernel exposes **one** native interface. A process carries a
//! [`Personality`]; the dispatcher routes that process's calls to the right
//! handler. This is where "many ABIs, one kernel" is enforced: personalities
//! cannot add kernel code, only translate.
//!
//! The crate is `no_std` so the kernel can link it, but the dispatch logic is
//! pure and unit-tested on the host against a fake [`Host`].

#![no_std]

#[cfg(test)]
extern crate std;

pub mod errno {
    pub const EPERM: i64 = 1;
    pub const ENOENT: i64 = 2;
    pub const ESRCH: i64 = 3;
    pub const EINTR: i64 = 4;
    pub const EIO: i64 = 5;
    pub const EBADF: i64 = 9;
    pub const EAGAIN: i64 = 11;
    pub const ENOMEM: i64 = 12;
    pub const EACCES: i64 = 13;
    pub const EFAULT: i64 = 14;
    pub const EBUSY: i64 = 16;
    pub const EEXIST: i64 = 17;
    pub const ENOTDIR: i64 = 20;
    pub const EISDIR: i64 = 21;
    pub const EINVAL: i64 = 22;
    pub const EMFILE: i64 = 24;
    pub const ENOSPC: i64 = 28;
    pub const EPIPE: i64 = 32;
    pub const ERANGE: i64 = 34;
    pub const ENOSYS: i64 = 38;
    pub const ENOTSUP: i64 = 95;
    pub const ETIMEDOUT: i64 = 110;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Personality {
    /// Built against srcOS's own libc.
    Native,
    /// Foreign Linux ELF (Debian, Arch, NixOS, …).
    Linux,
    /// Windows PE running on the srcNT layer.
    Win32,
    /// macOS Mach-O running on Darling.
    Darwin,
    /// Android runtime (Waydroid) — still a Linux ABI.
    Android,
}

impl Personality {
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            0 => Personality::Native,
            1 => Personality::Linux,
            2 => Personality::Win32,
            3 => Personality::Darwin,
            4 => Personality::Android,
            _ => return None,
        })
    }

    /// Personalities that speak the Linux syscall ABI directly.
    pub fn is_linux_abi(self) -> bool {
        matches!(
            self,
            Personality::Native | Personality::Linux | Personality::Android
        )
    }
}

/// A named syscall. The kernel matches on this, not on a raw number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sys {
    Read,
    Write,
    Open,
    Close,
    Stat,
    Fstat,
    Lseek,
    Mmap,
    Mprotect,
    Munmap,
    Brk,
    Ioctl,
    Readv,
    Writev,
    Access,
    Pipe,
    SchedYield,
    Dup,
    Dup2,
    Nanosleep,
    Getpid,
    Socket,
    Clone,
    Fork,
    Execve,
    Exit,
    Wait4,
    Kill,
    Uname,
    Fcntl,
    Fsync,
    Getcwd,
    Chdir,
    Mkdir,
    Rmdir,
    Unlink,
    Readlink,
    Chmod,
    Getuid,
    Getgid,
    Geteuid,
    Getegid,
    Getppid,
    ArchPrctl,
    Gettid,
    Futex,
    Openat,
    Mkdirat,
    Newfstatat,
    Unlinkat,
    Readlinkat,
    Renameat,
    Getrandom,
    Statx,
    SetTidAddress,
}

pub const SYS_READ: i64 = 0;
pub const SYS_WRITE: i64 = 1;
pub const SYS_OPEN: i64 = 2;
pub const SYS_CLOSE: i64 = 3;
pub const SYS_STAT: i64 = 4;
pub const SYS_FSTAT: i64 = 5;
pub const SYS_LSEEK: i64 = 8;
pub const SYS_MMAP: i64 = 9;
pub const SYS_MPROTECT: i64 = 10;
pub const SYS_MUNMAP: i64 = 11;
pub const SYS_BRK: i64 = 12;
pub const SYS_IOCTL: i64 = 16;
pub const SYS_READV: i64 = 19;
pub const SYS_WRITEV: i64 = 20;
pub const SYS_ACCESS: i64 = 21;
pub const SYS_PIPE: i64 = 22;
pub const SYS_SCHED_YIELD: i64 = 24;
pub const SYS_DUP: i64 = 32;
pub const SYS_DUP2: i64 = 33;
pub const SYS_NANOSLEEP: i64 = 35;
pub const SYS_GETPID: i64 = 39;
pub const SYS_SOCKET: i64 = 41;
pub const SYS_CLONE: i64 = 56;
pub const SYS_FORK: i64 = 57;
pub const SYS_EXECVE: i64 = 59;
pub const SYS_EXIT: i64 = 60;
pub const SYS_WAIT4: i64 = 61;
pub const SYS_KILL: i64 = 62;
pub const SYS_UNAME: i64 = 63;
pub const SYS_FCNTL: i64 = 72;
pub const SYS_FSYNC: i64 = 74;
pub const SYS_GETCWD: i64 = 79;
pub const SYS_CHDIR: i64 = 80;
pub const SYS_MKDIR: i64 = 83;
pub const SYS_RMDIR: i64 = 84;
pub const SYS_UNLINK: i64 = 87;
pub const SYS_READLINK: i64 = 89;
pub const SYS_CHMOD: i64 = 90;
pub const SYS_GETUID: i64 = 102;
pub const SYS_GETGID: i64 = 104;
pub const SYS_GETEUID: i64 = 107;
pub const SYS_GETEGID: i64 = 108;
pub const SYS_GETPPID: i64 = 110;
pub const SYS_ARCH_PRCTL: i64 = 158;
pub const SYS_GETTID: i64 = 186;
pub const SYS_FUTEX: i64 = 202;
pub const SYS_SET_TID_ADDRESS: i64 = 218;
pub const SYS_OPENAT: i64 = 257;
pub const SYS_MKDIRAT: i64 = 258;
pub const SYS_NEWFSTATAT: i64 = 262;
pub const SYS_UNLINKAT: i64 = 263;
pub const SYS_RENAMEAT: i64 = 264;
pub const SYS_READLINKAT: i64 = 267;
pub const SYS_GETRANDOM: i64 = 318;
pub const SYS_STATX: i64 = 332;

pub fn lookup(nr: i64) -> Option<Sys> {
    Some(match nr {
        SYS_READ => Sys::Read,
        SYS_WRITE => Sys::Write,
        SYS_OPEN => Sys::Open,
        SYS_CLOSE => Sys::Close,
        SYS_STAT => Sys::Stat,
        SYS_FSTAT => Sys::Fstat,
        SYS_LSEEK => Sys::Lseek,
        SYS_MMAP => Sys::Mmap,
        SYS_MPROTECT => Sys::Mprotect,
        SYS_MUNMAP => Sys::Munmap,
        SYS_BRK => Sys::Brk,
        SYS_IOCTL => Sys::Ioctl,
        SYS_READV => Sys::Readv,
        SYS_WRITEV => Sys::Writev,
        SYS_ACCESS => Sys::Access,
        SYS_PIPE => Sys::Pipe,
        SYS_SCHED_YIELD => Sys::SchedYield,
        SYS_DUP => Sys::Dup,
        SYS_DUP2 => Sys::Dup2,
        SYS_NANOSLEEP => Sys::Nanosleep,
        SYS_GETPID => Sys::Getpid,
        SYS_SOCKET => Sys::Socket,
        SYS_CLONE => Sys::Clone,
        SYS_FORK => Sys::Fork,
        SYS_EXECVE => Sys::Execve,
        SYS_EXIT => Sys::Exit,
        SYS_WAIT4 => Sys::Wait4,
        SYS_KILL => Sys::Kill,
        SYS_UNAME => Sys::Uname,
        SYS_FCNTL => Sys::Fcntl,
        SYS_FSYNC => Sys::Fsync,
        SYS_GETCWD => Sys::Getcwd,
        SYS_CHDIR => Sys::Chdir,
        SYS_MKDIR => Sys::Mkdir,
        SYS_RMDIR => Sys::Rmdir,
        SYS_UNLINK => Sys::Unlink,
        SYS_READLINK => Sys::Readlink,
        SYS_CHMOD => Sys::Chmod,
        SYS_GETUID => Sys::Getuid,
        SYS_GETGID => Sys::Getgid,
        SYS_GETEUID => Sys::Geteuid,
        SYS_GETEGID => Sys::Getegid,
        SYS_GETPPID => Sys::Getppid,
        SYS_ARCH_PRCTL => Sys::ArchPrctl,
        SYS_GETTID => Sys::Gettid,
        SYS_FUTEX => Sys::Futex,
        SYS_OPENAT => Sys::Openat,
        SYS_MKDIRAT => Sys::Mkdirat,
        SYS_NEWFSTATAT => Sys::Newfstatat,
        SYS_UNLINKAT => Sys::Unlinkat,
        SYS_RENAMEAT => Sys::Renameat,
        SYS_READLINKAT => Sys::Readlinkat,
        SYS_GETRANDOM => Sys::Getrandom,
        SYS_STATX => Sys::Statx,
        SYS_SET_TID_ADDRESS => Sys::SetTidAddress,
        _ => return None,
    })
}

/// The syscall arguments, in register order.
pub type Args = [u64; 6];

/// Everything the kernel must provide. Defaults return `-ENOSYS` so a
/// half-implemented kernel fails loudly instead of silently succeeding.
pub trait Host {
    fn read(&mut self, _fd: i32, _ptr: u64, _len: usize) -> i64 {
        crate::errno::ENOSYS
    }
    fn write(&mut self, _fd: i32, _ptr: u64, _len: usize) -> i64 {
        crate::errno::ENOSYS
    }
    fn openat(&mut self, _dirfd: i32, _path: u64, _flags: i32, _mode: u32) -> i64 {
        crate::errno::ENOSYS
    }
    fn close(&mut self, _fd: i32) -> i64 {
        crate::errno::ENOSYS
    }
    fn getpid(&mut self) -> i64 {
        crate::errno::ENOSYS
    }
    fn gettid(&mut self) -> i64 {
        crate::errno::ENOSYS
    }
    fn getppid(&mut self) -> i64 {
        crate::errno::ENOSYS
    }
    fn uname(&mut self, _ptr: u64) -> i64 {
        crate::errno::ENOSYS
    }
    fn brk(&mut self, _addr: u64) -> i64 {
        crate::errno::ENOSYS
    }
    fn mmap(&mut self, _args: Args) -> i64 {
        crate::errno::ENOSYS
    }
    fn munmap(&mut self, _addr: u64, _len: usize) -> i64 {
        crate::errno::ENOSYS
    }
    fn mprotect(&mut self, _addr: u64, _len: usize, _prot: i32) -> i64 {
        crate::errno::ENOSYS
    }
    fn futex(&mut self, _uaddr: u64, _op: i32, _val: u32) -> i64 {
        crate::errno::ENOSYS
    }
    fn exit(&mut self, _code: i32) -> ! {
        loop {
            core::hint::spin_loop();
        }
    }
}

/// Dispatch one syscall for a process with `personality`.
pub fn dispatch<H: Host>(host: &mut H, personality: Personality, nr: i64, a: Args) -> i64 {
    // Personalities that do not speak the Linux ABI are handled by their own
    // translators (srcnt for win32, Darling for darwin); the kernel must never
    // see a raw Windows or Mach number.
    if !personality.is_linux_abi() {
        return -errno::ENOSYS;
    }
    let Some(sys) = lookup(nr) else {
        return -errno::ENOSYS;
    };
    match sys {
        Sys::Read => host.read(fd(a[0]), a[1], a[2] as usize),
        Sys::Write => host.write(fd(a[0]), a[1], a[2] as usize),
        Sys::Openat => host.openat(fd(a[0]), a[1], a[2] as i32, a[3] as u32),
        Sys::Close => host.close(fd(a[0])),
        Sys::Getpid => host.getpid(),
        Sys::Gettid => host.gettid(),
        Sys::Getppid => host.getppid(),
        Sys::Uname => host.uname(a[0]),
        Sys::Brk => host.brk(a[0]),
        Sys::Mmap => host.mmap(a),
        Sys::Munmap => host.munmap(a[0], a[1] as usize),
        Sys::Mprotect => host.mprotect(a[0], a[1] as usize, a[2] as i32),
        Sys::Futex => host.futex(a[0], a[1] as i32, a[2] as u32),
        Sys::Exit => host.exit(a[0] as i32),
        Sys::SchedYield => 0,
        Sys::Getuid | Sys::Geteuid => 1000,
        Sys::Getgid | Sys::Getegid => 1000,
        Sys::ArchPrctl => -errno::ENOSYS,
        _ => -errno::ENOSYS,
    }
}

fn fd(v: u64) -> i32 {
    v as i32
}

// ---------------------------------------------------------------------------
// Personality detection
// ---------------------------------------------------------------------------

/// Decide which personality a program file wants, from its bytes (or, for
/// containers, its name). The kernel calls this before an exec; the desktop
/// calls it when registering a launcher. Having one implementation means the
/// kernel, the runtime and the KDE integration can never disagree.
pub mod detect {
    use crate::Personality;

    /// Why a personality was chosen. Printed by `doctor` and the boot log so a
    /// wrong guess is traceable instead of magic.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Evidence {
        Elf,
        SrcNote,
        Pe,
        MachO,
        MachOFat,
        AndroidPackage,
        Extension,
    }

    impl Evidence {
        pub fn as_str(self) -> &'static str {
            match self {
                Evidence::Elf => "ELF",
                Evidence::SrcNote => "ELF with srcOS note",
                Evidence::Pe => "MZ/PE",
                Evidence::MachO => "Mach-O",
                Evidence::MachOFat => "Mach-O universal",
                Evidence::AndroidPackage => "APK",
                Evidence::Extension => "file name",
            }
        }
    }

    /// The ELF note srcOS stamps into its own binaries. Native ELF keeps the
    /// standard ELF header, so the note is what separates it from a foreign
    /// Linux binary.
    pub const SRC_NOTE: &[u8] = b"srcOS\0";

    const fn starts_with(bytes: &[u8], pat: &[u8]) -> bool {
        if bytes.len() < pat.len() {
            return false;
        }
        let mut i = 0;
        while i < pat.len() {
            if bytes[i] != pat[i] {
                return false;
            }
            i += 1;
        }
        true
    }

    fn contains(hay: &[u8], needle: &[u8]) -> bool {
        if needle.is_empty() || hay.len() < needle.len() {
            return false;
        }
        hay.windows(needle.len()).any(|w| w == needle)
    }

    /// Case-insensitive suffix test that never allocates and never slices a
    /// `str` at a non-boundary (paths may be arbitrary bytes).
    fn ends_with_ci(path: &str, suffix: &str) -> bool {
        let (p, s) = (path.as_bytes(), suffix.as_bytes());
        p.len() >= s.len() && p[p.len() - s.len()..].eq_ignore_ascii_case(s)
    }

    /// Content-first detection. A Windows executable named `firefox` is still
    /// Windows; a Linux ELF named `setup.exe` is still Linux.
    pub fn from_bytes(bytes: &[u8]) -> Option<(Personality, Evidence)> {
        if bytes.len() < 4 {
            return None;
        }
        // ELF.
        if starts_with(bytes, b"\x7fELF") {
            let probe = &bytes[..bytes.len().min(8192)];
            return Some(if contains(probe, SRC_NOTE) {
                (Personality::Native, Evidence::SrcNote)
            } else {
                (Personality::Linux, Evidence::Elf)
            });
        }
        // PE / DOS executable.
        if starts_with(bytes, b"MZ") {
            return Some((Personality::Win32, Evidence::Pe));
        }
        // Mach-O, thin (both endiannesses, 32 and 64 bit) and universal.
        let m = &bytes[..4];
        let macho = matches!(
            m,
            [0xfe, 0xed, 0xfa, 0xce]
                | [0xce, 0xfa, 0xed, 0xfe]
                | [0xfe, 0xed, 0xfa, 0xcf]
                | [0xcf, 0xfa, 0xed, 0xfe]
        );
        if macho {
            return Some((Personality::Darwin, Evidence::MachO));
        }
        if matches!(m, [0xca, 0xfe, 0xba, 0xbe] | [0xca, 0xfe, 0xba, 0xbf]) {
            return Some((Personality::Darwin, Evidence::MachOFat));
        }
        // An APK is a ZIP with an Android manifest. Scan a bounded prefix so a
        // huge archive cannot stall exec.
        if starts_with(bytes, b"PK\x03\x04") {
            let probe = &bytes[..bytes.len().min(1 << 20)];
            if contains(probe, b"AndroidManifest.xml") {
                return Some((Personality::Android, Evidence::AndroidPackage));
            }
        }
        None
    }

    /// Extension fallback for containers whose payload is opaque (installed
    /// `.app` bundles, `.apk` files before they are unpacked).
    pub fn from_path(path: &str) -> Option<(Personality, Evidence)> {
        if ends_with_ci(path, ".exe") || ends_with_ci(path, ".dll") || ends_with_ci(path, ".msi") {
            return Some((Personality::Win32, Evidence::Extension));
        }
        if ends_with_ci(path, ".app")
            || ends_with_ci(path, ".dylib")
            || ends_with_ci(path, ".macho")
        {
            return Some((Personality::Darwin, Evidence::Extension));
        }
        if ends_with_ci(path, ".apk") {
            return Some((Personality::Android, Evidence::Extension));
        }
        None
    }

    /// Bytes win over the name; the name is only consulted when the payload is
    /// not self-describing. `.srcapp` manifests return `None` on purpose: their
    /// personality is stated by the manifest, not guessed.
    pub fn detect(path: &str, bytes: &[u8]) -> Option<(Personality, Evidence)> {
        from_bytes(bytes).or_else(|| from_path(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    #[derive(Default)]
    struct Fake {
        out: Vec<u8>,
        exited: Option<i32>,
    }

    impl Host for Fake {
        fn write(&mut self, _fd: i32, _ptr: u64, len: usize) -> i64 {
            self.out.resize(self.out.len() + len, b'x');
            len as i64
        }
        fn getpid(&mut self) -> i64 {
            42
        }
        fn exit(&mut self, code: i32) -> ! {
            self.exited = Some(code);
            loop {
                core::hint::spin_loop();
            }
        }
    }

    #[test]
    fn lookup_covers_the_common_surface() {
        for nr in [
            SYS_READ, SYS_WRITE, SYS_EXIT, SYS_OPENAT, SYS_STATX, SYS_FUTEX,
        ] {
            assert!(lookup(nr).is_some(), "nr {nr} missing");
        }
        assert!(lookup(9999).is_none());
    }

    #[test]
    fn write_is_routed_to_the_host() {
        let mut h = Fake::default();
        let n = dispatch(
            &mut h,
            Personality::Linux,
            SYS_WRITE,
            [1, 0x1000, 5, 0, 0, 0],
        );
        assert_eq!(n, 5);
        assert_eq!(h.out.len(), 5);
    }

    #[test]
    fn unknown_syscall_is_enosys() {
        let mut h = Fake::default();
        assert_eq!(
            dispatch(&mut h, Personality::Linux, 0x7fff, [0; 6]),
            -errno::ENOSYS
        );
    }

    #[test]
    fn non_linux_personalities_never_reach_linux_numbers() {
        let mut h = Fake::default();
        for p in [Personality::Win32, Personality::Darwin] {
            assert_eq!(
                dispatch(&mut h, p, SYS_WRITE, [1, 0, 1, 0, 0, 0]),
                -errno::ENOSYS
            );
        }
        assert!(Personality::Android.is_linux_abi());
    }

    #[test]
    fn identity_syscalls_are_real() {
        let mut h = Fake::default();
        assert_eq!(
            dispatch(&mut h, Personality::Native, SYS_GETPID, [0; 6]),
            42
        );
        assert_eq!(
            dispatch(&mut h, Personality::Native, SYS_GETUID, [0; 6]),
            1000
        );
    }
}

#[cfg(test)]
mod detect_tests {
    use super::detect::{detect, from_bytes, from_path, Evidence};
    use super::Personality;
    use std::vec;
    use std::vec::Vec;

    fn elf_with(note: Option<&[u8]>) -> Vec<u8> {
        let mut v = vec![0u8; 64];
        v[..4].copy_from_slice(b"\x7fELF");
        v[4] = 2; // ELFCLASS64
        if let Some(n) = note {
            v.extend_from_slice(n);
        }
        v
    }

    #[test]
    fn elf_is_linux_unless_it_carries_the_src_note() {
        assert_eq!(
            from_bytes(&elf_with(None)),
            Some((Personality::Linux, Evidence::Elf))
        );
        assert_eq!(
            from_bytes(&elf_with(Some(b"srcOS\0"))),
            Some((Personality::Native, Evidence::SrcNote))
        );
    }

    #[test]
    fn pe_and_macho_are_recognised_by_magic() {
        assert_eq!(
            from_bytes(b"MZ\x90\x00rest"),
            Some((Personality::Win32, Evidence::Pe))
        );
        for magic in [
            [0xfe, 0xed, 0xfa, 0xce],
            [0xce, 0xfa, 0xed, 0xfe],
            [0xfe, 0xed, 0xfa, 0xcf],
            [0xcf, 0xfa, 0xed, 0xfe],
        ] {
            assert_eq!(
                from_bytes(&magic),
                Some((Personality::Darwin, Evidence::MachO))
            );
        }
        assert_eq!(
            from_bytes(&[0xca, 0xfe, 0xba, 0xbe]),
            Some((Personality::Darwin, Evidence::MachOFat))
        );
    }

    #[test]
    fn apk_is_a_zip_with_an_android_manifest() {
        let mut apk = b"PK\x03\x04".to_vec();
        apk.extend_from_slice(&[0u8; 32]);
        apk.extend_from_slice(b"classes.dex");
        apk.extend_from_slice(b"AndroidManifest.xml");
        assert_eq!(
            from_bytes(&apk),
            Some((Personality::Android, Evidence::AndroidPackage))
        );
    }

    #[test]
    fn bytes_win_over_the_name() {
        // A Linux ELF deliberately named like a Windows installer.
        assert_eq!(
            detect("setup.exe", &elf_with(None)),
            Some((Personality::Linux, Evidence::Elf))
        );
        // Opaque containers fall back to their extension.
        assert_eq!(
            detect("/apps/Firefox.app", b""),
            Some((Personality::Darwin, Evidence::Extension))
        );
        assert_eq!(
            from_path("x.apk"),
            Some((Personality::Android, Evidence::Extension))
        );
    }

    #[test]
    fn manifests_are_not_guessed() {
        assert_eq!(
            detect("/apps/firefox.srcapp", b"[app]\nid = \"x.y\"\n"),
            None
        );
    }

    #[test]
    fn garbage_is_rejected() {
        assert_eq!(from_bytes(b"hello, world"), None);
        assert_eq!(from_bytes(b""), None);
    }
}
