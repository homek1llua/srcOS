//! `srcwin` — Win32 API shims for the srcOS Windows personality.
//!
//! The Windows personality is layered:
//!
//! ```text
//!   Win32 program (PE)
//!        │  imports
//!   srcwin  (kernel32/user32/gdi32/… shims)   ← this crate
//!        │  Nt* calls
//!   srcnt   (NT system services)               ← ../ntdll
//!        │  syscalls
//!   srcOS kernel
//! ```
//!
//! This crate fixes the **import surface** and implements the small, complete
//! functions (error state, handle lifetime, time). The bulk of the API is
//! listed with its calling convention and marked staged, so the loader can
//! resolve imports today and bodies can be filled in without moving anything.

pub mod kernel32;
pub mod loader;

pub use loader::{map, LoadError, MappedImage, MappedSection};

use srcnt::status::NtStatus;

// ---------------------------------------------------------------------------
// Win32 base types
// ---------------------------------------------------------------------------

pub type BOOL = i32;
pub type DWORD = u32;
pub type UINT = u32;
pub type LONG = i32;
pub type HANDLE = usize;
pub type LPVOID = usize;
pub type LPCWSTR = usize;
pub type LPWSTR = usize;
pub type HMODULE = usize;
pub type HWND = usize;

pub const TRUE: BOOL = 1;
pub const FALSE: BOOL = 0;
pub const INVALID_HANDLE_VALUE: HANDLE = usize::MAX;

// ---------------------------------------------------------------------------
// Last-error state
// ---------------------------------------------------------------------------

thread_local! {
    static LAST_ERROR: std::cell::Cell<DWORD> = const { std::cell::Cell::new(0) };
}

pub fn get_last_error() -> DWORD {
    LAST_ERROR.with(|c| c.get())
}

pub fn set_last_error(v: DWORD) {
    LAST_ERROR.with(|c| c.set(v))
}

/// Set the Win32 error and return the failing `BOOL`/`HANDLE` value.
#[allow(dead_code)]
fn fail(err: DWORD) -> BOOL {
    set_last_error(err);
    FALSE
}

// ---------------------------------------------------------------------------
// Error model
// ---------------------------------------------------------------------------

/// Win32 `GetLastError` codes used by the implemented subset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Win32Error {
    Success = 0,
    FileNotFound = 2,
    AccessDenied = 5,
    InvalidHandle = 6,
    NotEnoughMemory = 8,
    InvalidParameter = 87,
    CallNotImplemented = 120,
}

impl Win32Error {
    pub fn from_ntstatus(s: NtStatus) -> Self {
        use srcnt::status as st;
        match s {
            st::SUCCESS => Win32Error::Success,
            st::ACCESS_DENIED => Win32Error::AccessDenied,
            st::INVALID_HANDLE => Win32Error::InvalidHandle,
            st::OBJECT_NAME_NOT_FOUND => Win32Error::FileNotFound,
            st::INVALID_PARAMETER => Win32Error::InvalidParameter,
            st::NO_MEMORY => Win32Error::NotEnoughMemory,
            _ => Win32Error::CallNotImplemented,
        }
    }
    pub fn as_dword(self) -> DWORD {
        self as u32
    }
}

// ---------------------------------------------------------------------------
// Import surface
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dll {
    Kernel32,
    User32,
    Gdi32,
    Advapi32,
    Shell32,
    Ole32,
    Ws2_32,
}

impl Dll {
    pub fn from_name(name: &str) -> Option<Dll> {
        let n = name.to_ascii_lowercase();
        let n = n.strip_suffix(".dll").unwrap_or(&n);
        Some(match n {
            "kernel32" | "kernelbase" => Dll::Kernel32,
            "user32" => Dll::User32,
            "gdi32" => Dll::Gdi32,
            "advapi32" => Dll::Advapi32,
            "shell32" => Dll::Shell32,
            "ole32" => Dll::Ole32,
            "ws2_32" => Dll::Ws2_32,
            _ => return None,
        })
    }
}

/// A resolved import. `Staged` names are accepted by the loader and trap with
/// `STATUS_NOT_IMPLEMENTED` if called before a body lands.
#[derive(Debug, Clone, Copy)]
pub enum Shim {
    Implemented(fn(&[u64]) -> u64),
    Staged,
}

#[derive(Debug, Clone, Copy)]
pub struct Export {
    pub dll: Dll,
    pub name: &'static str,
    /// Number of 64-bit argument slots (register + stack) the ABI passes.
    pub args: u8,
    pub shim: Shim,
}

const fn staged(dll: Dll, name: &'static str, args: u8) -> Export {
    Export { dll, name, args, shim: Shim::Staged }
}

const fn implemented(
    dll: Dll,
    name: &'static str,
    args: u8,
    f: fn(&[u64]) -> u64,
) -> Export {
    Export {
        dll,
        name,
        args,
        shim: Shim::Implemented(f),
    }
}

/// The shim table. Sorted by `(dll, name)` for binary search.
pub const EXPORTS: &[Export] = &[
    implemented(Dll::Kernel32, "CloseHandle", 1, kernel32::close_handle),
    implemented(Dll::Kernel32, "CreateFileW", 7, kernel32::create_file_w),
    implemented(Dll::Kernel32, "ExitProcess", 1, kernel32::exit_process),
    implemented(
        Dll::Kernel32,
        "GetCommandLineW",
        0,
        kernel32::get_command_line_w,
    ),
    implemented(Dll::Kernel32, "GetLastError", 0, kernel32::get_last_error),
    implemented(
        Dll::Kernel32,
        "GetModuleHandleW",
        1,
        kernel32::get_module_handle_w,
    ),
    implemented(Dll::Kernel32, "GetSystemInfo", 1, kernel32::get_system_info),
    implemented(
        Dll::Kernel32,
        "GetTickCount64",
        0,
        kernel32::get_tick_count64,
    ),
    implemented(Dll::Kernel32, "ReadFile", 5, kernel32::read_file),
    implemented(
        Dll::Kernel32,
        "SetLastError",
        1,
        kernel32::set_last_error_shim,
    ),
    implemented(Dll::Kernel32, "Sleep", 1, kernel32::sleep),
    implemented(Dll::Kernel32, "VirtualAlloc", 4, kernel32::virtual_alloc_shim),
    implemented(Dll::Kernel32, "VirtualFree", 3, kernel32::virtual_free_shim),
    implemented(Dll::Kernel32, "WriteFile", 5, kernel32::write_file),
    staged(Dll::User32, "CreateWindowExW", 12),
    staged(Dll::User32, "DefWindowProcW", 4),
    staged(Dll::User32, "DispatchMessageW", 1),
    staged(Dll::User32, "GetMessageW", 4),
    staged(Dll::User32, "MessageBoxW", 4),
    staged(Dll::User32, "RegisterClassExW", 1),
    staged(Dll::User32, "ShowWindow", 2),
    staged(Dll::User32, "TranslateMessage", 1),
    staged(Dll::Gdi32, "BitBlt", 9),
    staged(Dll::Gdi32, "CreateCompatibleDC", 1),
    staged(Dll::Gdi32, "DeleteDC", 1),
    staged(Dll::Gdi32, "TextOutW", 5),
    staged(Dll::Advapi32, "RegCloseKey", 1),
    staged(Dll::Advapi32, "RegOpenKeyExW", 5),
    staged(Dll::Advapi32, "RegQueryValueExW", 6),
    staged(Dll::Shell32, "ShellExecuteW", 6),
    staged(Dll::Ole32, "CoInitializeEx", 2),
    staged(Dll::Ole32, "CoUninitialize", 0),
    staged(Dll::Ws2_32, "WSAStartup", 2),
    staged(Dll::Ws2_32, "socket", 3),
];

/// Resolve an import the way the loader will: by DLL and by exported name.
pub fn resolve(dll: &str, name: &str) -> Option<&'static Export> {
    let dll = Dll::from_name(dll)?;
    EXPORTS
        .iter()
        .find(|e| e.dll == dll && e.name == name)
}

/// Total number of functions in the declared surface (implemented + staged).
pub fn surface_size() -> usize {
    EXPORTS.len()
}

/// Coverage report for the `doctor`/CI path: how much of the surface is real.
pub fn coverage() -> (usize, usize) {
    let implemented = EXPORTS
        .iter()
        .filter(|e| matches!(e.shim, Shim::Implemented(_)))
        .count();
    (implemented, EXPORTS.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_common_imports() {
        assert!(resolve("KERNEL32.dll", "CreateFileW").is_some());
        assert!(resolve("user32.dll", "CreateWindowExW").is_some());
        assert!(resolve("kernel32", "NtClose").is_none());
    }

    #[test]
    fn unknown_dll_is_none() {
        assert!(resolve("notreal.dll", "CreateFileW").is_none());
    }

    #[test]
    fn table_is_sorted_for_binary_search() {
        let keys: Vec<(u8, &str)> = EXPORTS
            .iter()
            .map(|e| (e.dll as u8, e.name))
            .collect();
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        assert_eq!(keys, sorted);
    }

    #[test]
    fn last_error_roundtrips() {
        set_last_error(0);
        assert_eq!(get_last_error(), 0);
        assert_eq!(fail(5), FALSE);
        assert_eq!(get_last_error(), 5);
    }

    #[test]
    fn ntstatus_maps_to_win32_errors() {
        use srcnt::status as st;
        assert_eq!(
            Win32Error::from_ntstatus(st::OBJECT_NAME_NOT_FOUND),
            Win32Error::FileNotFound
        );
        assert_eq!(
            Win32Error::from_ntstatus(st::ACCESS_DENIED).as_dword(),
            5
        );
    }

    #[test]
    fn coverage_is_well_formed() {
        let (done, total) = coverage();
        assert!(done <= total);
        assert_eq!(total, surface_size());
        // The kernel32 core is real; the rest of the surface is staged.
        assert!(done >= 14, "kernel32 bodies regressed: {done}/{total}");
    }
}
