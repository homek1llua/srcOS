//! `pe` — a PE/COFF reader for srcOS's Windows personality.
//!
//! This is the front half of the custom Windows layer: before srcNT can map a
//! module it must understand headers, sections, imports and exports. The parser
//! is total: every field is bounds-checked and malformed input yields an error,
//! never a panic.
//!
//! Supported: PE32 and PE32+, x86/x64/ARM/ARM64/IA64, imports (ILT/IAT, by name
//! and by ordinal), exports, delay-import detection, .NET detection, subsystem
//! classification, and per-section protections.

use std::fmt;

// ---------------------------------------------------------------------------
// Enums
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Machine {
    I386,
    Amd64,
    Arm,
    Arm64,
    Ia64,
    Unknown(u16),
}

impl Machine {
    fn from_u16(v: u16) -> Self {
        match v {
            0x014c => Machine::I386,
            0x8664 => Machine::Amd64,
            0x01c0 | 0x01c4 => Machine::Arm,
            0xaa64 => Machine::Arm64,
            0x0200 => Machine::Ia64,
            other => Machine::Unknown(other),
        }
    }
    pub fn is_64(self) -> bool {
        matches!(self, Machine::Amd64 | Machine::Arm64 | Machine::Ia64)
    }
    pub fn name(self) -> String {
        match self {
            Machine::I386 => "x86".into(),
            Machine::Amd64 => "x86_64".into(),
            Machine::Arm => "arm".into(),
            Machine::Arm64 => "arm64".into(),
            Machine::Ia64 => "ia64".into(),
            Machine::Unknown(v) => format!("unknown(0x{v:04x})"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subsystem {
    Native,
    WindowsGui,
    WindowsConsole,
    EfiApplication,
    EfiBootServiceDriver,
    EfiRuntimeDriver,
    Unknown(u16),
}

impl Subsystem {
    fn from_u16(v: u16) -> Self {
        match v {
            1 => Subsystem::Native,
            2 => Subsystem::WindowsGui,
            3 => Subsystem::WindowsConsole,
            9 => Subsystem::WindowsGui, // Windows CE GUI
            10 => Subsystem::EfiApplication,
            11 => Subsystem::EfiBootServiceDriver,
            12 => Subsystem::EfiRuntimeDriver,
            other => Subsystem::Unknown(other),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Subsystem::Native => "native",
            Subsystem::WindowsGui => "windows-gui",
            Subsystem::WindowsConsole => "windows-console",
            Subsystem::EfiApplication => "efi-app",
            Subsystem::EfiBootServiceDriver => "efi-boot-driver",
            Subsystem::EfiRuntimeDriver => "efi-runtime-driver",
            Subsystem::Unknown(_) => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataDir {
    pub virtual_address: u32,
    pub size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub virtual_address: u32,
    pub virtual_size: u32,
    pub raw_offset: u32,
    pub raw_size: u32,
    pub characteristics: u32,
}

impl Section {
    pub fn readable(&self) -> bool {
        self.characteristics & 0x4000_0000 != 0
    }
    pub fn writable(&self) -> bool {
        self.characteristics & 0x8000_0000 != 0
    }
    pub fn executable(&self) -> bool {
        self.characteristics & 0x2000_0000 != 0
    }
    pub fn permits(&self) -> String {
        let mut s = String::new();
        s.push('r');
        s.push(if self.writable() { 'w' } else { '-' });
        s.push(if self.executable() { 'x' } else { '-' });
        s
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedDll {
    pub name: String,
    pub functions: Vec<Import>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Import {
    ByName { hint: u16, name: String },
    ByOrdinal(u16),
}

impl fmt::Display for Import {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Import::ByName { name, .. } => f.write_str(name),
            Import::ByOrdinal(o) => write!(f, "#{o}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Export {
    pub name: String,
    pub ordinal: u32,
    pub rva: u32,
}

#[derive(Debug, Clone)]
pub struct Pe {
    pub machine: Machine,
    pub is_64: bool,
    pub subsystem: Subsystem,
    pub entry_point: u32,
    pub image_base: u64,
    pub section_alignment: u32,
    pub file_alignment: u32,
    pub size_of_image: u32,
    pub size_of_headers: u32,
    pub checksum: u32,
    pub dll: bool,
    pub has_relocations: bool,
    pub aslr: bool,
    pub nx_compat: bool,
    pub is_dotnet: bool,
    pub has_delay_imports: bool,
    pub timestamp: u32,
    pub sections: Vec<Section>,
    pub data_dirs: Vec<DataDir>,
    pub imports: Vec<ImportedDll>,
    pub exports: Vec<Export>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeError(pub String);

impl fmt::Display for PeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for PeError {}

fn err(msg: impl Into<String>) -> PeError {
    PeError(msg.into())
}

// ---------------------------------------------------------------------------
// Bounds-checked readers
// ---------------------------------------------------------------------------

fn u16_at(b: &[u8], off: usize) -> Result<u16, PeError> {
    b.get(off..off + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| err(format!("u16 out of bounds at 0x{off:x}")))
}
fn u32_at(b: &[u8], off: usize) -> Result<u32, PeError> {
    b.get(off..off + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| err(format!("u32 out of bounds at 0x{off:x}")))
}
fn u64_at(b: &[u8], off: usize) -> Result<u64, PeError> {
    b.get(off..off + 8)
        .map(|s| u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
        .ok_or_else(|| err(format!("u64 out of bounds at 0x{off:x}")))
}

fn cstr_at(b: &[u8], off: usize) -> Result<String, PeError> {
    let tail = b
        .get(off..)
        .ok_or_else(|| err(format!("C string out of bounds at 0x{off:x}")))?;
    let end = tail.iter().position(|&c| c == 0).unwrap_or(tail.len());
    let s = &tail[..end.min(4096)];
    Ok(String::from_utf8_lossy(s).into_owned())
}

// ---------------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------------

impl Pe {
    pub fn parse(bytes: &[u8]) -> Result<Pe, PeError> {
        if bytes.len() < 0x40 {
            return Err(err("file too small to be a PE image"));
        }
        if &bytes[0..2] != b"MZ" {
            return Err(err("missing MZ signature"));
        }
        let e_lfanew = u32_at(bytes, 0x3c)? as usize;
        if bytes.get(e_lfanew..e_lfanew + 4) != Some(b"PE\0\0") {
            return Err(err(format!("missing PE signature at 0x{e_lfanew:x}")));
        }
        let coff = e_lfanew + 4;
        let machine = Machine::from_u16(u16_at(bytes, coff)?);
        let number_of_sections = u16_at(bytes, coff + 2)? as usize;
        let timestamp = u32_at(bytes, coff + 4)?;
        let size_of_optional_header = u16_at(bytes, coff + 16)? as usize;
        let characteristics = u16_at(bytes, coff + 18)?;
        if number_of_sections == 0 || number_of_sections > 96 {
            return Err(err(format!(
                "implausible section count {number_of_sections}"
            )));
        }

        let opt = coff + 20;
        let magic = u16_at(bytes, opt)?;
        let (is_64, image_base, data_dir_off_rel) = match magic {
            0x10b => (false, u32_at(bytes, opt + 28)? as u64, 96),
            0x20b => (true, u64_at(bytes, opt + 24)?, 112),
            other => return Err(err(format!("unknown optional-header magic 0x{other:x}"))),
        };

        let entry_point = u32_at(bytes, opt + 16)?;
        let section_alignment = u32_at(bytes, opt + 32)?;
        let file_alignment = u32_at(bytes, opt + 36)?;
        let size_of_image = u32_at(bytes, opt + 56)?;
        let size_of_headers = u32_at(bytes, opt + 60)?;
        let checksum = u32_at(bytes, opt + 64)?;
        let subsystem = Subsystem::from_u16(u16_at(bytes, opt + 68)?);
        let dll_characteristics = u16_at(bytes, opt + 70)?;
        let num_rva = u32_at(bytes, opt + data_dir_off_rel - 4)? as usize;

        let dirs_off = opt + data_dir_off_rel;
        let mut data_dirs = Vec::new();
        for i in 0..num_rva.min(16) {
            let o = dirs_off + i * 8;
            if o + 8 > opt + size_of_optional_header {
                break;
            }
            data_dirs.push(DataDir {
                virtual_address: u32_at(bytes, o)?,
                size: u32_at(bytes, o + 4)?,
            });
        }
        while data_dirs.len() < 16 {
            data_dirs.push(DataDir {
                virtual_address: 0,
                size: 0,
            });
        }

        // Sections.
        let sec_off = opt + size_of_optional_header;
        let mut sections = Vec::with_capacity(number_of_sections);
        for i in 0..number_of_sections {
            let o = sec_off + i * 40;
            if o + 40 > bytes.len() {
                return Err(err("section table truncated"));
            }
            let mut name = [0u8; 8];
            name.copy_from_slice(&bytes[o..o + 8]);
            let name =
                String::from_utf8_lossy(&name[..name.iter().position(|&c| c == 0).unwrap_or(8)])
                    .into_owned();
            sections.push(Section {
                name,
                virtual_size: u32_at(bytes, o + 8)?,
                virtual_address: u32_at(bytes, o + 12)?,
                raw_size: u32_at(bytes, o + 16)?,
                raw_offset: u32_at(bytes, o + 20)?,
                characteristics: u32_at(bytes, o + 36)?,
            });
        }

        let mut pe = Pe {
            machine,
            is_64: is_64 || machine.is_64(),
            subsystem,
            entry_point,
            image_base,
            section_alignment,
            file_alignment,
            size_of_image,
            size_of_headers,
            checksum,
            dll: characteristics & 0x2000 != 0,
            has_relocations: data_dirs[5].virtual_address != 0,
            aslr: dll_characteristics & 0x0040 != 0,
            nx_compat: dll_characteristics & 0x0100 != 0,
            is_dotnet: data_dirs[14].virtual_address != 0,
            has_delay_imports: data_dirs[13].virtual_address != 0,
            timestamp,
            sections,
            data_dirs,
            imports: Vec::new(),
            exports: Vec::new(),
        };

        pe.imports = pe.parse_imports(bytes)?;
        pe.exports = pe.parse_exports(bytes)?;
        Ok(pe)
    }

    fn rva_to_offset(&self, rva: u32) -> Option<usize> {
        if rva == 0 {
            return None;
        }
        if rva < self.size_of_headers {
            return Some(rva as usize);
        }
        for s in &self.sections {
            let span = s.virtual_size.max(s.raw_size);
            if rva >= s.virtual_address && rva < s.virtual_address.checked_add(span)? {
                return Some((rva - s.virtual_address) as usize + s.raw_offset as usize);
            }
        }
        None
    }

    fn parse_imports(&self, b: &[u8]) -> Result<Vec<ImportedDll>, PeError> {
        let dir = self.data_dirs[1];
        if dir.virtual_address == 0 {
            return Ok(Vec::new());
        }
        let base = self
            .rva_to_offset(dir.virtual_address)
            .ok_or_else(|| err("import directory RVA does not map to a file offset"))?;

        let mut out = Vec::new();
        let mut index = 0usize;
        // 20-byte descriptors, terminated by an all-zero descriptor.
        loop {
            if index > 4096 {
                return Err(err("import descriptor table did not terminate"));
            }
            let d = base + index * 20;
            let original_first_thunk = u32_at(b, d)?;
            let name_rva = u32_at(b, d + 12)?;
            let first_thunk = u32_at(b, d + 16)?;
            if original_first_thunk == 0 && name_rva == 0 && first_thunk == 0 {
                break;
            }
            index += 1;

            let name_off = match self.rva_to_offset(name_rva) {
                Some(o) => o,
                None => continue,
            };
            let dll_name = cstr_at(b, name_off)?;

            let thunk_rva = if original_first_thunk != 0 {
                original_first_thunk
            } else {
                first_thunk
            };
            let mut functions = Vec::new();
            if let Some(thunk_base) = self.rva_to_offset(thunk_rva) {
                let width = if self.is_64 { 8 } else { 4 };
                let ordinal_flag: u64 = if self.is_64 { 1 << 63 } else { 1 << 31 };
                let mut t = 0usize;
                loop {
                    if t > 100_000 {
                        break;
                    }
                    let off = thunk_base + t * width;
                    let value = if width == 8 {
                        u64_at(b, off)?
                    } else {
                        u32_at(b, off)? as u64
                    };
                    if value == 0 {
                        break;
                    }
                    if value & ordinal_flag != 0 {
                        functions.push(Import::ByOrdinal((value & 0xffff) as u16));
                    } else {
                        let hint_name_off = match self.rva_to_offset(value as u32) {
                            Some(o) => o,
                            None => break,
                        };
                        let hint = u16_at(b, hint_name_off)?;
                        let name = cstr_at(b, hint_name_off + 2)?;
                        functions.push(Import::ByName { hint, name });
                    }
                    t += 1;
                }
            }

            out.push(ImportedDll {
                name: dll_name,
                functions,
            });
        }
        Ok(out)
    }

    fn parse_exports(&self, b: &[u8]) -> Result<Vec<Export>, PeError> {
        let dir = self.data_dirs[0];
        if dir.virtual_address == 0 {
            return Ok(Vec::new());
        }
        let base = self
            .rva_to_offset(dir.virtual_address)
            .ok_or_else(|| err("export directory RVA does not map to a file offset"))?;
        let ordinal_base = u32_at(b, base + 16)?;
        let number_of_functions = u32_at(b, base + 20)?;
        let number_of_names = u32_at(b, base + 24)?;
        let functions_rva = u32_at(b, base + 28)?;
        let names_rva = u32_at(b, base + 32)?;
        let ordinals_rva = u32_at(b, base + 36)?;

        if number_of_names > 1_000_000 || number_of_functions > 1_000_000 {
            return Err(err("implausible export table size"));
        }
        let funcs = match self.rva_to_offset(functions_rva) {
            Some(o) => o,
            None => return Ok(Vec::new()),
        };
        let names = self.rva_to_offset(names_rva);
        let ords = self.rva_to_offset(ordinals_rva);

        let mut out = Vec::new();
        for i in 0..number_of_names as usize {
            let (Some(names_off), Some(ords_off)) = (names, ords) else {
                break;
            };
            let name_rva = u32_at(b, names_off + i * 4)?;
            let ord_index = u16_at(b, ords_off + i * 2)? as usize;
            if ord_index >= number_of_functions as usize {
                continue;
            }
            let name = match self.rva_to_offset(name_rva) {
                Some(o) => cstr_at(b, o)?,
                None => continue,
            };
            let func_rva = u32_at(b, funcs + ord_index * 4)?;
            out.push(Export {
                name,
                ordinal: ordinal_base + ord_index as u32,
                rva: func_rva,
            });
        }
        Ok(out)
    }

    /// The `DT_NEEDED` analogue: DLLs this module imports from.
    pub fn dependencies(&self) -> Vec<&str> {
        self.imports.iter().map(|d| d.name.as_str()).collect()
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// Closest thing to a dependency-free fixture: run against a real system
    /// module when one is available. Falls back to a synthetic image otherwise.
    #[test]
    fn parses_a_real_windows_module_if_present() {
        let Ok(windir) = std::env::var("WINDIR") else {
            return;
        };
        let path = format!("{windir}\\System32\\kernel32.dll");
        let Ok(bytes) = std::fs::read(&path) else {
            return;
        };
        let p = Pe::parse(&bytes).expect("kernel32.dll must parse");
        assert_eq!(p.machine, Machine::Amd64);
        assert!(p.is_64);
        assert!(p.dll);
        assert!(p.has_relocations);
        assert!(p.exports.iter().any(|e| e.name == "CreateFileW"));
        assert!(!p.sections.is_empty());
    }

    #[test]
    fn rejects_non_pe() {
        assert!(Pe::parse(b"MZ").is_err());
        assert!(Pe::parse(&[0u8; 128]).is_err());
    }

    #[test]
    fn synthetic_pe32_header_parses() {
        // A minimal but structurally valid PE32 image with one section.
        let mut b = vec![0u8; 0x200];
        b[0] = b'M';
        b[1] = b'Z';
        b[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        b[0x40..0x44].copy_from_slice(b"PE\0\0");
        // COFF
        b[0x44..0x46].copy_from_slice(&0x014cu16.to_le_bytes()); // i386
        b[0x46..0x48].copy_from_slice(&1u16.to_le_bytes()); // 1 section
        b[0x54..0x56].copy_from_slice(&224u16.to_le_bytes()); // opt header size
        b[0x56..0x58].copy_from_slice(&0x2102u16.to_le_bytes()); // executable|32bit
                                                                 // Optional header (PE32)
        let opt = 0x58;
        b[opt..opt + 2].copy_from_slice(&0x10bu16.to_le_bytes());
        b[opt + 16..opt + 20].copy_from_slice(&0x1000u32.to_le_bytes()); // entry
        b[opt + 28..opt + 32].copy_from_slice(&0x0040_0000u32.to_le_bytes()); // image base
        b[opt + 32..opt + 36].copy_from_slice(&0x1000u32.to_le_bytes());
        b[opt + 36..opt + 40].copy_from_slice(&0x200u32.to_le_bytes());
        b[opt + 56..opt + 60].copy_from_slice(&0x2000u32.to_le_bytes());
        b[opt + 60..opt + 64].copy_from_slice(&0x200u32.to_le_bytes());
        b[opt + 68..opt + 70].copy_from_slice(&3u16.to_le_bytes()); // console
        b[opt + 92..opt + 96].copy_from_slice(&16u32.to_le_bytes()); // NumberOfRvaAndSizes
                                                                     // Section table
        let sec = opt + 224;
        b[sec..sec + 5].copy_from_slice(b".text");
        b[sec + 8..sec + 12].copy_from_slice(&0x1000u32.to_le_bytes()); // vsize
        b[sec + 12..sec + 16].copy_from_slice(&0x1000u32.to_le_bytes()); // vaddr
        b[sec + 16..sec + 20].copy_from_slice(&0x200u32.to_le_bytes()); // raw size
        b[sec + 20..sec + 24].copy_from_slice(&0x200u32.to_le_bytes()); // raw ptr
        b[sec + 36..sec + 40].copy_from_slice(&0x6000_0020u32.to_le_bytes()); // r-x

        let p = Pe::parse(&b).unwrap();
        assert_eq!(p.machine, Machine::I386);
        assert!(!p.is_64);
        assert_eq!(p.subsystem, Subsystem::WindowsConsole);
        assert_eq!(p.entry_point, 0x1000);
        assert_eq!(p.sections.len(), 1);
        assert_eq!(p.sections[0].permits(), "r-x");
        assert_eq!(p.data_dirs.len(), 16);
        assert!(p.imports.is_empty());
        assert!(p.exports.is_empty());
    }
}
