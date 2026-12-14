//! Hand-written bindings for the Limine boot protocol (base revision 6).
//!
//! Written out rather than pulled from a crate so the kernel has no dependency
//! that needs nightly, and so the exact ABI the kernel relies on is auditable
//! in one file. Layouts match `limine.h` from the v8.x series.
//!
//! All requests live between the start/end markers in the `.limine_requests*`
//! output sections; the linker script keeps them contiguous.

use core::cell::UnsafeCell;

pub const COMMON_MAGIC: [u64; 2] = [0xc7b1dd30df4c8b88, 0x0a82e883a194f07b];

/// Highest base revision this kernel understands.
pub const MAX_BASE_REVISION: u64 = 6;

const BASE_MAGIC_0: u64 = 0xf9562b2d5c95a6c8;
const BASE_MAGIC_1: u64 = 0x6a7b384944536bdc;

// ---------------------------------------------------------------------------
// Protocol plumbing
// ---------------------------------------------------------------------------

#[repr(C)]
pub struct Response<D> {
    revision: u64,
    data: D,
}

impl<D> Response<D> {
    pub fn data(&self) -> &D {
        &self.data
    }
}

#[repr(C)]
pub struct Request<D, R = ()> {
    magic: [u64; 2],
    id: [u64; 2],
    revision: u64,
    /// Filled in by the bootloader. `UnsafeCell` because the kernel only ever
    /// reads it after boot.
    response: UnsafeCell<*mut Response<D>>,
    request: R,
}

unsafe impl<D, R> Sync for Request<D, R> {}
unsafe impl<D, R> Send for Request<D, R> {}

impl<D, R> Request<D, R> {
    /// # Safety
    /// `id` must be the identifier belonging to `Response<D>`.
    pub const unsafe fn new(id: [u64; 2], revision: u64, request: R) -> Self {
        Self {
            magic: COMMON_MAGIC,
            id,
            revision,
            response: UnsafeCell::new(core::ptr::null_mut()),
            request,
        }
    }

    pub fn get(&self) -> Option<&Response<D>> {
        let p = unsafe { core::ptr::read_volatile(self.response.get()) };
        if p.is_null() {
            None
        } else {
            Some(unsafe { &*p })
        }
    }
}

#[repr(C)]
struct BaseRevision {
    magic: [u64; 3],
}

#[derive(Debug, Clone, Copy)]
pub struct BaseRevisionStatus {
    pub supported: bool,
    pub revision: u64,
}

// ---------------------------------------------------------------------------
// Request/response payloads
// ---------------------------------------------------------------------------

#[repr(C)]
pub struct FramebufferData {
    pub count: u64,
    pub framebuffers: *const *const Framebuffer,
}

/// Revision 0 framebuffer description.
#[repr(C)]
pub struct Framebuffer {
    pub address: *mut u8,
    pub width: u64,
    pub height: u64,
    pub pitch: u64,
    pub bpp: u16,
    pub memory_model: u8,
    pub red_mask_size: u8,
    pub red_mask_shift: u8,
    pub green_mask_size: u8,
    pub green_mask_shift: u8,
    pub blue_mask_size: u8,
    pub blue_mask_shift: u8,
    _reserved: [u8; 7],
    pub edid_size: u64,
    pub edid: *const u8,
}

pub const FRAMEBUFFER_RGB: u8 = 1;

#[repr(C)]
pub struct HhdmData {
    pub offset: u64,
}

#[repr(C)]
pub struct MemmapEntry {
    pub base: u64,
    pub length: u64,
    pub kind: u64,
}

pub const MEMMAP_USABLE: u64 = 0;

#[repr(C)]
pub struct MemmapData {
    pub count: u64,
    pub entries: *const *const MemmapEntry,
}

#[repr(C)]
pub struct ModulesData {
    pub count: u64,
    pub modules: *const *const File,
}

/// A file the bootloader loaded (kernel module / initrd archive).
#[repr(C)]
pub struct File {
    pub revision: u64,
    pub address: *mut u8,
    pub size: u64,
    pub path: *const u8,
    pub cmdline: *const u8,
    pub media_type: u32,
    _rest: [u32; 5],
    _uuids: [[u8; 16]; 3],
}

#[repr(C)]
pub struct StackSizeData;

// ---------------------------------------------------------------------------
// The request table
// ---------------------------------------------------------------------------

#[used]
#[link_section = ".limine_requests_start"]
static REQUESTS_START: [u64; 4] = [
    0xf6b8f4b39de7d1ae,
    0xfab91a6940fcb9cf,
    0x785c6ed015d3e316,
    0x181e920a7852b9d9,
];

#[used]
#[link_section = ".limine_requests"]
static BASE_REVISION: BaseRevision = BaseRevision {
    magic: [BASE_MAGIC_0, BASE_MAGIC_1, MAX_BASE_REVISION],
};

#[used]
#[link_section = ".limine_requests"]
static STACK_SIZE: Request<StackSizeData, u64> =
    unsafe { Request::new([0x224ef0460a8e8926, 0xe1cb0fc25f46ea3d], 0, 256 * 1024) };

#[used]
#[link_section = ".limine_requests"]
static HHDM: Request<HhdmData> =
    unsafe { Request::new([0x48dcf1cb8ad2b852, 0x63984e959a98244b], 0, ()) };

#[used]
#[link_section = ".limine_requests"]
static FRAMEBUFFER: Request<FramebufferData> =
    unsafe { Request::new([0x9d5827dcd881dd75, 0xa3148604f6fab11b], 0, ()) };

#[used]
#[link_section = ".limine_requests"]
static MEMMAP: Request<MemmapData> =
    unsafe { Request::new([0x67cf3d9d378a806f, 0xe304acdfc50c3c62], 0, ()) };

#[used]
#[link_section = ".limine_requests"]
static MODULES: Request<ModulesData> =
    unsafe { Request::new([0x3e7e279702be32af, 0xca1c4f3bd1280cee], 0, ()) };

#[used]
#[link_section = ".limine_requests_end"]
static REQUESTS_END: [u64; 2] = [0xadc0e0531bb10d03, 0x9572709f31764c62];

// ---------------------------------------------------------------------------
// Accessors
// ---------------------------------------------------------------------------

pub fn base_revision() -> BaseRevisionStatus {
    // The bootloader rewrites [2] to 0 on success. On failure it writes the
    // actual revision into [1] and corrupts its magic.
    let w1 = unsafe { core::ptr::read_volatile(&BASE_REVISION.magic[1]) };
    let w2 = unsafe { core::ptr::read_volatile(&BASE_REVISION.magic[2]) };
    if w1 != BASE_MAGIC_1 {
        BaseRevisionStatus {
            supported: false,
            revision: w1,
        }
    } else if w2 == 0 {
        BaseRevisionStatus {
            supported: true,
            revision: MAX_BASE_REVISION,
        }
    } else {
        BaseRevisionStatus {
            supported: false,
            revision: w2,
        }
    }
}

pub fn stack_size_supported() -> bool {
    STACK_SIZE.get().is_some()
}

pub fn hhdm_offset() -> u64 {
    HHDM.get().map(|r| r.data().offset).unwrap_or(0)
}

pub fn framebuffer() -> Option<&'static Framebuffer> {
    let r = FRAMEBUFFER.get()?;
    let data = r.data();
    if data.count == 0 || data.framebuffers.is_null() {
        return None;
    }
    let first = unsafe { core::ptr::read_volatile(data.framebuffers) };
    if first.is_null() {
        None
    } else {
        Some(unsafe { &*first })
    }
}

/// Iterate the memory map. Returns `(usable bytes, total bytes, regions)`.
pub fn memory_summary() -> (u64, u64, usize) {
    let Some(r) = MEMMAP.get() else {
        return (0, 0, 0);
    };
    let data = r.data();
    if data.entries.is_null() {
        return (0, 0, 0);
    }
    let mut usable = 0u64;
    let mut total = 0u64;
    for i in 0..data.count as usize {
        let entry = unsafe { core::ptr::read_volatile(data.entries.add(i)) };
        if entry.is_null() {
            continue;
        }
        let e = unsafe { &*entry };
        total = total.saturating_add(e.length);
        if e.kind == MEMMAP_USABLE {
            usable = usable.saturating_add(e.length);
        }
    }
    (usable, total, data.count as usize)
}

pub fn modules() -> &'static [*const File] {
    let Some(r) = MODULES.get() else {
        return &[];
    };
    let data = r.data();
    if data.modules.is_null() || data.count == 0 {
        return &[];
    }
    unsafe { core::slice::from_raw_parts(data.modules, data.count as usize) }
}

pub fn file_path(file: &File) -> &'static str {
    if file.path.is_null() {
        return "<unnamed>";
    }
    unsafe { core::ffi::CStr::from_ptr(file.path as *const core::ffi::c_char) }
        .to_str()
        .unwrap_or("<non-utf8>")
}

pub fn file_bytes(file: &File) -> &'static [u8] {
    if file.address.is_null() || file.size == 0 {
        return &[];
    }
    unsafe { core::slice::from_raw_parts(file.address, file.size as usize) }
}

// Layout sanity: every request is four u64s of magic+id, a revision, and a
// pointer. If this ever changes, Limine will not find us, so fail the build.
const _: () = assert!(core::mem::size_of::<Request<(), ()>>() == 48);
const _: () = assert!(core::mem::size_of::<Response<()>>() == 8);
const _: () = assert!(core::mem::size_of::<Framebuffer>() == 64);
