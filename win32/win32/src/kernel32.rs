//! `kernel32` bodies.
//!
//! These are the functions a PE actually needs before it can do anything:
//! last-error state, file handles, allocation, the command line and the clock.
//! Everything else in the shim table is still staged.
//!
//! The shim ABI is deliberately dumb: arguments arrive as 64-bit slots and the
//! result goes back in `RAX`. Pointers are trusted here because the caller is
//! a PE running under srcNT, not a Rust caller; every raw access is confined to
//! the buffer the Win32 signature promises.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::{set_last_error, FALSE, INVALID_HANDLE_VALUE, TRUE};

// ---------------------------------------------------------------------------
// Win32 constants
// ---------------------------------------------------------------------------

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_APPEND_DATA: u32 = 0x0000_0004;

const CREATE_NEW: u32 = 1;
const CREATE_ALWAYS: u32 = 2;
const OPEN_EXISTING: u32 = 3;
const OPEN_ALWAYS: u32 = 4;
const TRUNCATE_EXISTING: u32 = 5;

const MEM_RELEASE: u32 = 0x8000;
const MEM_DECOMMIT: u32 = 0x4000;

const ERROR_INVALID_FUNCTION: u32 = 1;
const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INVALID_ADDRESS: u32 = 487;

// ---------------------------------------------------------------------------
// Argument and string helpers
// ---------------------------------------------------------------------------

fn slot(args: &[u64], i: usize) -> u64 {
    args.get(i).copied().unwrap_or(0)
}

/// Read a NUL-terminated UTF-16 string. Returns `None` for a null pointer or
/// an unterminated buffer (the cap keeps a corrupt PE from walking all memory).
pub fn read_wide(ptr: u64) -> Option<String> {
    if ptr == 0 {
        return None;
    }
    let p = ptr as *const u16;
    let mut units = Vec::new();
    for i in 0..32_768usize {
        let u = unsafe { *p.add(i) };
        if u == 0 {
            return Some(String::from_utf16_lossy(&units));
        }
        units.push(u);
    }
    None
}

/// Encode a string as NUL-terminated UTF-16, as Win32 APIs expect.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Map a Windows path to the sandbox's filesystem.
///
/// The Windows personality runs inside the app's private root, so `C:\Windows`
/// is `/Windows` *inside that root*; nothing here can reach the host. Rejecting
/// `..` is defence in depth for the development path where no chroot is active.
pub fn host_path(windows: &str) -> Option<PathBuf> {
    let mut s = windows.replace('\\', "/");
    if s.starts_with("//") {
        // UNC shares have no meaning inside a per-app root.
        return None;
    }
    if s.len() >= 2 && s.as_bytes()[1] == b':' && s.as_bytes()[0].is_ascii_alphabetic() {
        s.replace_range(..2, "");
    }
    if s.is_empty() {
        return None;
    }
    if !s.starts_with('/') {
        s.insert(0, '/');
    }
    if s.split('/').any(|c| c == "..") {
        return None;
    }
    Some(PathBuf::from(s))
}

/// Approximate the command line Windows tools parse: space-joined, quoted where
/// necessary.
pub fn command_line(args: &[String]) -> String {
    let mut out = String::new();
    for (i, a) in args.iter().enumerate() {
        if i != 0 {
            out.push(' ');
        }
        if a.is_empty() || a.contains([' ', '\t', '"']) {
            out.push('"');
            out.push_str(&a.replace('"', "\\\""));
            out.push('"');
        } else {
            out.push_str(a);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Handles
// ---------------------------------------------------------------------------

enum Kind {
    File(File),
}

struct Table {
    next: usize,
    map: HashMap<usize, Kind>,
}

static TABLE: LazyLock<Mutex<Table>> = LazyLock::new(|| {
    Mutex::new(Table {
        next: 0x100,
        map: HashMap::new(),
    })
});

fn io_error(e: &io::Error) -> u32 {
    match e.kind() {
        io::ErrorKind::NotFound => ERROR_FILE_NOT_FOUND,
        io::ErrorKind::PermissionDenied => ERROR_ACCESS_DENIED,
        io::ErrorKind::InvalidInput => ERROR_INVALID_PARAMETER,
        io::ErrorKind::OutOfMemory => ERROR_NOT_ENOUGH_MEMORY,
        _ => ERROR_INVALID_FUNCTION,
    }
}

fn insert(kind: Kind) -> usize {
    let mut t = TABLE.lock().unwrap();
    let h = t.next;
    t.next += 4;
    t.map.insert(h, kind);
    h
}

fn close(handle: usize) -> bool {
    TABLE.lock().unwrap().map.remove(&handle).is_some()
}

fn with_file<R>(
    handle: usize,
    f: impl FnOnce(&mut File) -> io::Result<R>,
) -> Option<io::Result<R>> {
    let mut t = TABLE.lock().unwrap();
    t.map.get_mut(&handle).map(|Kind::File(file)| f(file))
}

pub fn open_file(path: &PathBuf, access: u32, disposition: u32) -> io::Result<usize> {
    let read = access & GENERIC_READ != 0;
    let write = access & GENERIC_WRITE != 0 || access & FILE_APPEND_DATA != 0;
    let mut opts = OpenOptions::new();
    opts.read(read || !write)
        .write(write)
        .append(access & FILE_APPEND_DATA != 0);

    match disposition {
        CREATE_NEW => {
            opts.create_new(true);
        }
        CREATE_ALWAYS => {
            opts.create(true).truncate(true);
        }
        OPEN_EXISTING => {
            // Neither create nor truncate: `opts` already reflects access.
        }
        OPEN_ALWAYS => {
            opts.create(true);
        }
        TRUNCATE_EXISTING => {
            opts.write(true).truncate(true);
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "bad disposition",
            ))
        }
    };
    opts.open(path).map(|f| insert(Kind::File(f)))
}

fn read_handle(handle: usize, buf: &mut [u8]) -> io::Result<usize> {
    match with_file(handle, |f| f.read(buf)) {
        Some(r) => r,
        None => Err(io::Error::new(io::ErrorKind::InvalidInput, "bad handle")),
    }
}

fn write_handle(handle: usize, buf: &[u8]) -> io::Result<usize> {
    match with_file(handle, |f| f.write_all(buf).map(|_| buf.len())) {
        Some(r) => r,
        None => Err(io::Error::new(io::ErrorKind::InvalidInput, "bad handle")),
    }
}

// ---------------------------------------------------------------------------
// Allocation table for VirtualAlloc/VirtualFree
// ---------------------------------------------------------------------------

struct Allocation {
    ptr: *mut u8,
    layout: std::alloc::Layout,
}

// The raw pointer is only touched while holding the mutex and is never sent
// between processes; this is the shim's own bookkeeping.
unsafe impl Send for Allocation {}

static ALLOCS: LazyLock<Mutex<HashMap<usize, Allocation>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn virtual_alloc(size: usize) -> Option<usize> {
    if size == 0 {
        return None;
    }
    let layout = std::alloc::Layout::from_size_align(size, 4096).ok()?;
    let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
    if ptr.is_null() {
        return None;
    }
    ALLOCS
        .lock()
        .unwrap()
        .insert(ptr as usize, Allocation { ptr, layout });
    Some(ptr as usize)
}

pub fn virtual_free(addr: usize, free_type: u32) -> bool {
    if free_type & MEM_RELEASE != 0 {
        let Some(a) = ALLOCS.lock().unwrap().remove(&addr) else {
            return false;
        };
        unsafe { std::alloc::dealloc(a.ptr, a.layout) };
        return true;
    }
    if free_type & MEM_DECOMMIT != 0 {
        // Zero the pages but keep the reservation, like MEM_DECOMMIT.
        let allocs = ALLOCS.lock().unwrap();
        if let Some(a) = allocs.get(&addr) {
            unsafe { std::ptr::write_bytes(a.ptr, 0, a.layout.size()) };
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Process-wide values
// ---------------------------------------------------------------------------

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

static CMDLINE: LazyLock<Vec<u16>> =
    LazyLock::new(|| wide(&command_line(&std::env::args().collect::<Vec<_>>())));

#[repr(C)]
struct SystemInfo {
    architecture: u16,
    reserved: u16,
    page_size: u32,
    min_app: usize,
    max_app: usize,
    active_mask: usize,
    processors: u32,
    processor_type: u32,
    allocation_granularity: u32,
    processor_mask: usize,
}

const PROCESSOR_ARCHITECTURE_AMD64: u16 = 9;
const PROCESSOR_ARCHITECTURE_ARM64: u16 = 12;

// ---------------------------------------------------------------------------
// Shim entry points
// ---------------------------------------------------------------------------

pub fn get_last_error(_: &[u64]) -> u64 {
    crate::get_last_error() as u64
}

pub fn set_last_error_shim(args: &[u64]) -> u64 {
    set_last_error(slot(args, 0) as u32);
    0
}

pub fn get_tick_count64(_: &[u64]) -> u64 {
    START.elapsed().as_millis() as u64
}

pub fn sleep(args: &[u64]) -> u64 {
    std::thread::sleep(Duration::from_millis(slot(args, 0)));
    0
}

pub fn exit_process(args: &[u64]) -> u64 {
    std::process::exit((slot(args, 0) as u32) as i32)
}

pub fn get_command_line_w(_: &[u64]) -> u64 {
    CMDLINE.as_ptr() as u64
}

pub fn get_module_handle_w(args: &[u64]) -> u64 {
    let name = read_wide(slot(args, 0)).unwrap_or_default();
    if name.is_empty() {
        return 0x0040_0000u64;
    }
    // No module registry yet: the exe plus the DLLs srcwin intercepts are
    // enough for import-time `GetModuleHandleW` probes. Anything else is a
    // genuine "not loaded" answer.
    let base = name
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(&name)
        .to_ascii_lowercase();
    let base = base.strip_suffix(".dll").unwrap_or(&base);
    match base {
        "kernel32" | "kernelbase" | "ntdll" | "user32" | "gdi32" | "advapi32" | "shell32"
        | "ole32" | "ws2_32" => 0x7FFE_0000u64,
        _ => {
            let exe = std::env::current_exe()
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
            if exe.is_some_and(|e| e.eq_ignore_ascii_case(&name)) {
                0x0040_0000u64
            } else {
                set_last_error(ERROR_FILE_NOT_FOUND);
                0u64
            }
        }
    }
}

pub fn get_system_info(args: &[u64]) -> u64 {
    let ptr = slot(args, 0) as *mut SystemInfo;
    if ptr.is_null() {
        set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE as u64;
    }
    let processors = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(1);
    let info = SystemInfo {
        architecture: if cfg!(target_arch = "aarch64") {
            PROCESSOR_ARCHITECTURE_ARM64
        } else {
            PROCESSOR_ARCHITECTURE_AMD64
        },
        reserved: 0,
        page_size: 4096,
        min_app: 0x0001_0000,
        max_app: 0x0000_7FFF_FFFE_FFFF,
        active_mask: if processors >= 64 {
            usize::MAX
        } else {
            (1usize << processors) - 1
        },
        processors,
        processor_type: 8664,
        allocation_granularity: 65536,
        processor_mask: 1,
    };
    unsafe { ptr.write(info) };
    TRUE as u64
}

pub fn create_file_w(args: &[u64]) -> u64 {
    let Some(path) = read_wide(slot(args, 0)) else {
        set_last_error(ERROR_INVALID_PARAMETER);
        return INVALID_HANDLE_VALUE as u64;
    };
    let Some(path) = host_path(&path) else {
        set_last_error(ERROR_INVALID_PARAMETER);
        return INVALID_HANDLE_VALUE as u64;
    };
    let access = slot(args, 1) as u32;
    let disposition = slot(args, 4) as u32;
    match open_file(&path, access, disposition) {
        Ok(h) => h as u64,
        Err(e) => {
            set_last_error(io_error(&e));
            INVALID_HANDLE_VALUE as u64
        }
    }
}

pub fn read_file(args: &[u64]) -> u64 {
    let handle = slot(args, 0) as usize;
    let buf = slot(args, 1);
    let want = slot(args, 2) as usize;
    let got_ptr = slot(args, 3) as *mut u32;
    if buf == 0 && want != 0 {
        set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE as u64;
    }
    if want == 0 {
        if !got_ptr.is_null() {
            unsafe { got_ptr.write(0) };
        }
        return TRUE as u64;
    }
    let slice = unsafe { std::slice::from_raw_parts_mut(buf as *mut u8, want) };
    match read_handle(handle, slice) {
        Ok(n) => {
            if !got_ptr.is_null() {
                unsafe { got_ptr.write(n as u32) };
            }
            TRUE as u64
        }
        Err(e) => {
            set_last_error(if e.kind() == io::ErrorKind::InvalidInput {
                ERROR_INVALID_HANDLE
            } else {
                io_error(&e)
            });
            FALSE as u64
        }
    }
}

pub fn write_file(args: &[u64]) -> u64 {
    let handle = slot(args, 0) as usize;
    let buf = slot(args, 1);
    let want = slot(args, 2) as usize;
    let wrote_ptr = slot(args, 3) as *mut u32;
    if buf == 0 && want != 0 {
        set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE as u64;
    }
    if want == 0 {
        if !wrote_ptr.is_null() {
            unsafe { wrote_ptr.write(0) };
        }
        return TRUE as u64;
    }
    let slice = unsafe { std::slice::from_raw_parts(buf as *const u8, want) };
    match write_handle(handle, slice) {
        Ok(n) => {
            if !wrote_ptr.is_null() {
                unsafe { wrote_ptr.write(n as u32) };
            }
            TRUE as u64
        }
        Err(e) => {
            set_last_error(if e.kind() == io::ErrorKind::InvalidInput {
                ERROR_INVALID_HANDLE
            } else {
                io_error(&e)
            });
            FALSE as u64
        }
    }
}

pub fn close_handle(args: &[u64]) -> u64 {
    if close(slot(args, 0) as usize) {
        TRUE as u64
    } else {
        set_last_error(ERROR_INVALID_HANDLE);
        FALSE as u64
    }
}

pub fn virtual_alloc_shim(args: &[u64]) -> u64 {
    let hint = slot(args, 0);
    let size = slot(args, 1) as usize;
    if hint != 0 {
        // Honouring a fixed address would mean owning the PE's address space;
        // srcNT will do that later. Refusing is better than returning memory
        // somewhere the caller did not ask for.
        set_last_error(ERROR_INVALID_ADDRESS);
        return 0;
    }
    match virtual_alloc(size) {
        Some(p) => p as u64,
        None => {
            set_last_error(ERROR_NOT_ENOUGH_MEMORY);
            0
        }
    }
}

pub fn virtual_free_shim(args: &[u64]) -> u64 {
    if virtual_free(slot(args, 0) as usize, slot(args, 2) as u32) {
        TRUE as u64
    } else {
        set_last_error(ERROR_INVALID_ADDRESS);
        FALSE as u64
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_paths_map_into_the_sandbox() {
        assert_eq!(
            host_path(r"C:\Windows\notepad.exe").unwrap(),
            PathBuf::from("/Windows/notepad.exe")
        );
        assert_eq!(
            host_path(r"Users\tester\file.txt").unwrap(),
            PathBuf::from("/Users/tester/file.txt")
        );
        assert!(host_path(r"..\escape").is_none());
        assert!(host_path(r"\\server\share").is_none());
        assert!(host_path("").is_none());
    }

    #[test]
    fn wide_roundtrip() {
        let w = wide("héllo");
        assert_eq!(w.last(), Some(&0));
        assert_eq!(read_wide(w.as_ptr() as u64).as_deref(), Some("héllo"));
        assert!(read_wide(0).is_none());
    }

    #[test]
    fn command_line_quotes_spaces() {
        let line = command_line(&[
            r"C:\Program Files\App\app.exe".into(),
            "-flag".into(),
            "two words".into(),
        ]);
        assert_eq!(line, r#""C:\Program Files\App\app.exe" -flag "two words""#);
    }

    #[test]
    fn file_handle_lifecycle() {
        let path = std::env::temp_dir().join(format!("srcos-k32-{}.tmp", std::process::id()));
        let handle = open_file(&path, GENERIC_WRITE, CREATE_ALWAYS).unwrap();
        assert_ne!(handle, INVALID_HANDLE_VALUE);

        let data = b"hello from win32";
        let wrote = write_handle(handle, data).unwrap();
        assert_eq!(wrote, data.len());
        assert!(close(handle));

        let handle = open_file(&path, GENERIC_READ, OPEN_EXISTING).unwrap();
        let mut buf = [0u8; 32];
        let n = read_handle(handle, &mut buf).unwrap();
        assert_eq!(&buf[..n], data);
        assert!(close(handle));

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn read_write_through_shim_arguments() {
        let path = std::env::temp_dir().join(format!("srcos-k32-io-{}.tmp", std::process::id()));
        let handle = open_file(&path, GENERIC_WRITE, CREATE_ALWAYS).unwrap();

        let payload = b"shim";
        let mut wrote: u32 = 0;
        let ok = write_file(&[
            handle as u64,
            payload.as_ptr() as u64,
            payload.len() as u64,
            &mut wrote as *mut u32 as u64,
            0,
        ]);
        assert_eq!(ok, TRUE as u64);
        assert_eq!(wrote as usize, payload.len());
        assert!(close(handle));

        let handle = open_file(&path, GENERIC_READ, OPEN_EXISTING).unwrap();
        let mut buf = [0u8; 8];
        let mut got: u32 = 0;
        let ok = read_file(&[
            handle as u64,
            buf.as_mut_ptr() as u64,
            buf.len() as u64,
            &mut got as *mut u32 as u64,
            0,
        ]);
        assert_eq!(ok, TRUE as u64);
        assert_eq!(&buf[..got as usize], payload);
        assert!(close(handle));

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn zero_length_io_is_a_noop() {
        let mut got = 99u32;
        let p = &mut got as *mut u32 as u64;
        assert_eq!(read_file(&[0, 0, 0, p, 0]), TRUE as u64);
        assert_eq!(got, 0);

        let mut wrote = 99u32;
        let p = &mut wrote as *mut u32 as u64;
        assert_eq!(write_file(&[0, 0, 0, p, 0]), TRUE as u64);
        assert_eq!(wrote, 0);
    }

    #[test]
    fn virtual_alloc_roundtrip() {
        let p = virtual_alloc(8192).expect("allocate");
        assert_eq!(p % 4096, 0);
        unsafe { std::ptr::write_bytes(p as *mut u8, 0xAB, 8192) };
        assert_eq!(
            virtual_free_shim(&[p as u64, 0, MEM_RELEASE as u64]),
            TRUE as u64
        );
        assert_eq!(
            virtual_free_shim(&[p as u64, 0, MEM_RELEASE as u64]),
            FALSE as u64
        );
    }

    #[test]
    fn virtual_alloc_refuses_a_fixed_hint() {
        set_last_error(0);
        assert_eq!(virtual_alloc_shim(&[0x1000, 4096, 0x3000, 4]), 0);
        assert_eq!(crate::get_last_error(), ERROR_INVALID_ADDRESS);
    }

    #[test]
    fn system_info_is_filled_in() {
        let mut info = std::mem::MaybeUninit::<SystemInfo>::zeroed();
        assert_eq!(get_system_info(&[info.as_mut_ptr() as u64]), TRUE as u64);
        let info = unsafe { info.assume_init() };
        assert_eq!(info.page_size, 4096);
        assert_eq!(info.allocation_granularity, 65536);
        assert!(info.processors >= 1);
    }

    #[test]
    fn command_line_pointer_is_stable() {
        let a = get_command_line_w(&[]);
        let b = get_command_line_w(&[]);
        assert_eq!(a, b);
        assert!(read_wide(a).is_some());
    }

    #[test]
    fn tick_count_advances() {
        let before = get_tick_count64(&[]);
        sleep(&[2]);
        assert!(get_tick_count64(&[]) >= before);
    }

    #[test]
    fn module_handles_are_pseudo_bases() {
        assert_eq!(get_module_handle_w(&[0]), 0x0040_0000);
        assert_eq!(
            get_module_handle_w(&[wide("KERNEL32.DLL").as_ptr() as u64]),
            0x7FFE_0000
        );
        set_last_error(0);
        assert_eq!(
            get_module_handle_w(&[wide("notloaded.dll").as_ptr() as u64]),
            0
        );
        assert_eq!(crate::get_last_error(), ERROR_FILE_NOT_FOUND);
    }
}
