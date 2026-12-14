//! `srcnt` — the NT system-service surface.
//!
//! srcOS does not emulate Windows by running Wine. The Windows personality owns
//! an independent implementation of the `Nt*`/`Zw*` interface. This crate is the
//! *dispatch core*: it names each service, records its ABI, and maps it onto a
//! srcOS kernel operation.
//!
//! Service bodies are staged. The point of this file is that the **interface is
//! fixed and testable** before any body exists, so PE import resolution and the
//! Win32 layer can be developed against it.

/// `NTSTATUS` severity codes.
pub mod status {
    pub type NtStatus = i32;
    pub const SUCCESS: NtStatus = 0;
    pub const PENDING: NtStatus = 0x0000_0103;
    pub const INVALID_HANDLE: NtStatus = 0xC000_0008u32 as i32;
    pub const ACCESS_DENIED: NtStatus = 0xC000_0022u32 as i32;
    pub const OBJECT_NAME_NOT_FOUND: NtStatus = 0xC000_0034u32 as i32;
    pub const NOT_IMPLEMENTED: NtStatus = 0xC000_0002u32 as i32;
    pub const INVALID_PARAMETER: NtStatus = 0xC000_000Du32 as i32;
    pub const NO_MEMORY: NtStatus = 0xC000_0017u32 as i32;

    pub fn is_success(s: NtStatus) -> bool {
        s >= 0
    }
    pub fn name(s: NtStatus) -> &'static str {
        match s {
            SUCCESS => "STATUS_SUCCESS",
            PENDING => "STATUS_PENDING",
            INVALID_HANDLE => "STATUS_INVALID_HANDLE",
            ACCESS_DENIED => "STATUS_ACCESS_DENIED",
            OBJECT_NAME_NOT_FOUND => "STATUS_OBJECT_NAME_NOT_FOUND",
            NOT_IMPLEMENTED => "STATUS_NOT_IMPLEMENTED",
            INVALID_PARAMETER => "STATUS_INVALID_PARAMETER",
            NO_MEMORY => "STATUS_NO_MEMORY",
            _ => "STATUS_UNKNOWN",
        }
    }
}

use status::NtStatus;

/// The srcOS kernel operation an NT service lowers onto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelOp {
    Open,
    Close,
    Read,
    Write,
    Seek,
    Stat,
    Mmap,
    Munmap,
    Clone,
    Exec,
    Exit,
    FutexWait,
    FutexWake,
    ClockGetTime,
    Random,
    Socket,
    Unimplemented,
}

/// One NT system service, as the loader/dispatcher sees it.
#[derive(Debug, Clone, Copy)]
pub struct Service {
    pub number: u32,
    pub name: &'static str,
    pub argc: u8,
    pub op: KernelOp,
}

/// A representative slice of the x64 NT service table. Numbers follow the
/// public Windows 10/11 x64 ordering for these entries, so a binary's
/// `mov eax, <n>; syscall` lands on the right description.
pub const SERVICES: &[Service] = &[
    Service {
        number: 0x001,
        name: "NtAccessCheck",
        argc: 8,
        op: KernelOp::Unimplemented,
    },
    Service {
        number: 0x002,
        name: "NtWorkerFactoryWorkerReady",
        argc: 2,
        op: KernelOp::Unimplemented,
    },
    Service {
        number: 0x006,
        name: "NtAllocateVirtualMemory",
        argc: 6,
        op: KernelOp::Mmap,
    },
    Service {
        number: 0x008,
        name: "NtAlpcSendWaitReceivePort",
        argc: 8,
        op: KernelOp::Unimplemented,
    },
    Service {
        number: 0x00b,
        name: "NtCancelIoFile",
        argc: 2,
        op: KernelOp::Unimplemented,
    },
    Service {
        number: 0x00c,
        name: "NtCancelIoFileEx",
        argc: 3,
        op: KernelOp::Unimplemented,
    },
    Service {
        number: 0x00d,
        name: "NtCancelSynchronousIoFile",
        argc: 3,
        op: KernelOp::Unimplemented,
    },
    Service {
        number: 0x012,
        name: "NtClose",
        argc: 1,
        op: KernelOp::Close,
    },
    Service {
        number: 0x017,
        name: "NtCreateFile",
        argc: 11,
        op: KernelOp::Open,
    },
    Service {
        number: 0x01a,
        name: "NtCreateKey",
        argc: 7,
        op: KernelOp::Open,
    },
    Service {
        number: 0x02a,
        name: "NtCreateSection",
        argc: 7,
        op: KernelOp::Mmap,
    },
    Service {
        number: 0x033,
        name: "NtCreateUserProcess",
        argc: 11,
        op: KernelOp::Clone,
    },
    Service {
        number: 0x036,
        name: "NtDelayExecution",
        argc: 2,
        op: KernelOp::ClockGetTime,
    },
    Service {
        number: 0x037,
        name: "NtDeleteFile",
        argc: 1,
        op: KernelOp::Unimplemented,
    },
    Service {
        number: 0x039,
        name: "NtDeviceIoControlFile",
        argc: 10,
        op: KernelOp::Unimplemented,
    },
    Service {
        number: 0x03e,
        name: "NtDuplicateObject",
        argc: 7,
        op: KernelOp::Close,
    },
    Service {
        number: 0x040,
        name: "NtEnumerateKey",
        argc: 6,
        op: KernelOp::Unimplemented,
    },
    Service {
        number: 0x043,
        name: "NtEnumerateValueKey",
        argc: 6,
        op: KernelOp::Unimplemented,
    },
    Service {
        number: 0x04f,
        name: "NtFsControlFile",
        argc: 10,
        op: KernelOp::Unimplemented,
    },
    Service {
        number: 0x055,
        name: "NtFreeVirtualMemory",
        argc: 4,
        op: KernelOp::Munmap,
    },
    Service {
        number: 0x05e,
        name: "NtGetContextThread",
        argc: 2,
        op: KernelOp::Unimplemented,
    },
    Service {
        number: 0x063,
        name: "NtWaitForSingleObject",
        argc: 3,
        op: KernelOp::FutexWait,
    },
    Service {
        number: 0x064,
        name: "NtWaitForMultipleObjects",
        argc: 5,
        op: KernelOp::FutexWait,
    },
    Service {
        number: 0x067,
        name: "NtMapViewOfSection",
        argc: 10,
        op: KernelOp::Mmap,
    },
    Service {
        number: 0x072,
        name: "NtNotifyChangeKey",
        argc: 10,
        op: KernelOp::Unimplemented,
    },
    Service {
        number: 0x075,
        name: "NtOpenFile",
        argc: 6,
        op: KernelOp::Open,
    },
    Service {
        number: 0x078,
        name: "NtOpenKey",
        argc: 3,
        op: KernelOp::Open,
    },
    Service {
        number: 0x08c,
        name: "NtQueryDirectoryFile",
        argc: 11,
        op: KernelOp::Read,
    },
    Service {
        number: 0x08e,
        name: "NtQueryInformationFile",
        argc: 5,
        op: KernelOp::Stat,
    },
    Service {
        number: 0x093,
        name: "NtQuerySystemInformation",
        argc: 4,
        op: KernelOp::Stat,
    },
    Service {
        number: 0x097,
        name: "NtQueryVirtualMemory",
        argc: 6,
        op: KernelOp::Stat,
    },
    Service {
        number: 0x0a2,
        name: "NtReadFile",
        argc: 9,
        op: KernelOp::Read,
    },
    Service {
        number: 0x0b1,
        name: "NtResumeThread",
        argc: 2,
        op: KernelOp::Unimplemented,
    },
    Service {
        number: 0x0b4,
        name: "NtSetContextThread",
        argc: 2,
        op: KernelOp::Unimplemented,
    },
    Service {
        number: 0x0c5,
        name: "NtTerminateProcess",
        argc: 2,
        op: KernelOp::Exit,
    },
    Service {
        number: 0x0c6,
        name: "NtTerminateThread",
        argc: 2,
        op: KernelOp::Exit,
    },
    Service {
        number: 0x0cc,
        name: "NtUnmapViewOfSection",
        argc: 2,
        op: KernelOp::Munmap,
    },
    Service {
        number: 0x0e0,
        name: "NtWriteFile",
        argc: 9,
        op: KernelOp::Write,
    },
    Service {
        number: 0x0e4,
        name: "NtYieldExecution",
        argc: 0,
        op: KernelOp::Unimplemented,
    },
];

pub fn by_number(number: u32) -> Option<&'static Service> {
    SERVICES.iter().find(|s| s.number == number)
}

pub fn by_name(name: &str) -> Option<&'static Service> {
    SERVICES.iter().find(|s| s.name == name)
}

/// Result of dispatching a raw `syscall` trap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dispatch {
    Handled(NtStatus),
    /// Service is known but has no body yet in this build.
    Staged(&'static str),
    /// Number is not in the table.
    Unknown(u32),
}

/// Dispatch a raw NT service call. `_args` are the register arguments
/// (rcx, rdx, r8, r9 + stack), kept as `u64` to model the ABI exactly.
pub fn dispatch(number: u32, args: &[u64]) -> Dispatch {
    let Some(svc) = by_number(number) else {
        return Dispatch::Unknown(number);
    };
    if args.len() < svc.argc as usize {
        return Dispatch::Handled(status::INVALID_PARAMETER);
    }
    match svc.op {
        KernelOp::Unimplemented => Dispatch::Staged(svc.name),
        _ => Dispatch::Staged(svc.name),
    }
}

/// Convert a srcOS kernel error into an NTSTATUS. The mapping is intentionally
/// total so no path can fabricate a success.
pub fn from_kernel_errno(errno: i32) -> NtStatus {
    match errno {
        0 => status::SUCCESS,
        1 | 13 => status::ACCESS_DENIED,    // EPERM, EACCES
        2 => status::OBJECT_NAME_NOT_FOUND, // ENOENT
        9 => status::INVALID_HANDLE,        // EBADF
        12 => status::NO_MEMORY,            // ENOMEM
        22 => status::INVALID_PARAMETER,    // EINVAL
        _ => status::NOT_IMPLEMENTED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_sorted_and_unique() {
        let mut numbers: Vec<u32> = SERVICES.iter().map(|s| s.number).collect();
        let len = numbers.len();
        numbers.dedup();
        assert_eq!(numbers.len(), len, "duplicate NT service number");
        let mut sorted = numbers.clone();
        sorted.sort_unstable();
        assert_eq!(numbers, sorted, "service table must be sorted");
    }

    #[test]
    fn names_resolve_both_ways() {
        let close = by_name("NtClose").unwrap();
        assert_eq!(by_number(close.number).unwrap().name, "NtClose");
        assert_eq!(close.op, KernelOp::Close);
    }

    #[test]
    fn unknown_and_staged_are_distinct() {
        assert!(matches!(dispatch(0xffff, &[]), Dispatch::Unknown(_)));
        assert!(matches!(dispatch(0x012, &[1]), Dispatch::Staged("NtClose")));
    }

    #[test]
    fn status_mapping_is_total() {
        assert_eq!(from_kernel_errno(2), status::OBJECT_NAME_NOT_FOUND);
        assert_eq!(from_kernel_errno(9999), status::NOT_IMPLEMENTED);
        assert!(status::is_success(status::SUCCESS));
        assert!(!status::is_success(status::ACCESS_DENIED));
    }
}
