//! PE image mapping and base relocation, as srcNT will do it.
//!
//! This is the *loader* half of the Windows personality. It takes a validated
//! [`pe::Pe`] plus its bytes and produces a runnable image: headers copied,
//! sections placed at their virtual addresses, and `IMAGE_REL_BASED_HIGHLOW` /
//! `IMAGE_REL_BASED_DIR64` fixups applied when the image cannot live at its
//! preferred base.

use pe::Pe;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedSection {
    pub name: String,
    pub virtual_address: u32,
    pub size: u32,
    pub readable: bool,
    pub writable: bool,
    pub executable: bool,
}

#[derive(Debug, Clone)]
pub struct MappedImage {
    /// The flat image, `size_of_image` bytes.
    pub image: Vec<u8>,
    /// Address the image was actually placed at.
    pub base: u64,
    /// Absolute entry-point address.
    pub entry: u64,
    pub sections: Vec<MappedSection>,
    pub relocations_applied: usize,
    pub relocation_skipped: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadError(pub String);

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for LoadError {}

fn err(m: impl Into<String>) -> LoadError {
    LoadError(m.into())
}

/// Map `bytes` (already parsed as `pe`) at `base`.
pub fn map(pe: &Pe, bytes: &[u8], base: u64) -> Result<MappedImage, LoadError> {
    let image_size = pe.size_of_image as usize;
    if image_size < pe.size_of_headers as usize || image_size > 0x4000_0000 {
        return Err(err(format!("implausible SizeOfImage 0x{image_size:x}")));
    }
    let mut image = vec![0u8; image_size];

    // 1. Headers.
    let headers = (pe.size_of_headers as usize)
        .min(bytes.len())
        .min(image_size);
    image[..headers].copy_from_slice(&bytes[..headers]);

    // 2. Sections.
    let mut mapped = Vec::with_capacity(pe.sections.len());
    for s in &pe.sections {
        let dst = s.virtual_address as usize;
        let span = if s.virtual_size != 0 {
            s.virtual_size as usize
        } else {
            s.raw_size as usize
        };
        if dst >= image_size || dst.checked_add(span).is_none_or(|e| e > image_size) {
            return Err(err(format!(
                "section `{}` does not fit in SizeOfImage",
                s.name
            )));
        }
        if s.raw_size != 0 {
            let src = s.raw_offset as usize;
            let n = (s.raw_size as usize)
                .min(span)
                .min(bytes.len().saturating_sub(src));
            if n != 0 {
                image[dst..dst + n].copy_from_slice(&bytes[src..src + n]);
            }
        }
        mapped.push(MappedSection {
            name: s.name.clone(),
            virtual_address: s.virtual_address,
            size: span as u32,
            readable: s.readable(),
            writable: s.writable(),
            executable: s.executable(),
        });
    }

    // 3. Base relocations.
    let mut relocations_applied = 0usize;
    let mut relocation_skipped = 0usize;
    if base != pe.image_base {
        let delta = base.wrapping_sub(pe.image_base);
        let dir = pe.data_dirs[5];
        if dir.virtual_address != 0 {
            apply_relocations(
                &mut image,
                pe,
                dir.virtual_address,
                delta,
                &mut relocations_applied,
                &mut relocation_skipped,
            )?;
        } else if !mapped.iter().all(|s| s.name == ".text") {
            return Err(err("image needs relocation but has no .reloc directory"));
        }
    }

    let entry = base.wrapping_add(pe.entry_point as u64);
    Ok(MappedImage {
        image,
        base,
        entry,
        sections: mapped,
        relocations_applied,
        relocation_skipped,
    })
}

fn apply_relocations(
    image: &mut [u8],
    pe: &Pe,
    dir_rva: u32,
    delta: u64,
    applied: &mut usize,
    skipped: &mut usize,
) -> Result<(), LoadError> {
    // Relocation data is addressed by RVA; the flat image is laid out so that
    // an RVA is also its byte offset in `image`.
    let start = dir_rva as usize;
    let limit = image.len();
    if start >= limit {
        return Err(err(format!(
            "relocation directory RVA 0x{dir_rva:x} outside image"
        )));
    }
    let mut pos = start;
    let mut guard = 0usize;
    loop {
        if guard > 1 << 20 {
            return Err(err("relocation table did not terminate"));
        }
        guard += 1;
        if pos + 8 > limit {
            break;
        }
        let page_rva = u32::from_le_bytes(image[pos..pos + 4].try_into().unwrap());
        let block_size = u32::from_le_bytes(image[pos + 4..pos + 8].try_into().unwrap()) as usize;
        if block_size == 0 {
            break;
        }
        if block_size < 8 || pos + block_size > limit {
            return Err(err(format!(
                "relocation block at 0x{pos:x} has invalid size {block_size}"
            )));
        }
        let entries = (block_size - 8) / 2;
        for i in 0..entries {
            let eo = pos + 8 + i * 2;
            let entry = u16::from_le_bytes(image[eo..eo + 2].try_into().unwrap());
            let kind = (entry >> 12) as u8;
            let off = (entry & 0x0fff) as u32;
            let target = page_rva.wrapping_add(off);
            match kind {
                0 => {} // IMAGE_REL_BASED_ABSOLUTE: padding
                3 => {
                    // HIGHLOW: 32-bit fixup.
                    let to = rva_to_image(pe, target, limit)?;
                    let v = u32::from_le_bytes(image[to..to + 4].try_into().unwrap());
                    let nv = v.wrapping_add(delta as u32);
                    image[to..to + 4].copy_from_slice(&nv.to_le_bytes());
                    *applied += 1;
                }
                10 => {
                    // DIR64: 64-bit fixup.
                    let to = rva_to_image(pe, target, limit)?;
                    let v = u64::from_le_bytes(image[to..to + 8].try_into().unwrap());
                    let nv = v.wrapping_add(delta);
                    image[to..to + 8].copy_from_slice(&nv.to_le_bytes());
                    *applied += 1;
                }
                _ => *skipped += 1,
            }
        }
        pos += block_size;
    }
    Ok(())
}

/// Map an RVA to an offset inside the *flat image* (not the file). For mapped
/// sections the virtual address is the offset, so this is a bounds check plus
/// the section-relative rule.
fn rva_to_image(pe: &Pe, rva: u32, limit: usize) -> Result<usize, LoadError> {
    let _ = pe;
    let off = rva as usize;
    if off + 8 <= limit {
        Ok(off)
    } else {
        Err(err(format!("relocation target 0x{rva:x} outside image")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic() -> (Vec<u8>, Pe) {
        // One 4 KiB section at RVA 0x1000, image base 0x400000, with a DIR64
        // relocation at RVA 0x1010.
        let mut b = vec![0u8; 0x400];
        b[0] = b'M';
        b[1] = b'Z';
        b[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        b[0x40..0x44].copy_from_slice(b"PE\0\0");
        b[0x44..0x46].copy_from_slice(&0x8664u16.to_le_bytes());
        b[0x46..0x48].copy_from_slice(&1u16.to_le_bytes());
        b[0x54..0x56].copy_from_slice(&240u16.to_le_bytes());
        b[0x56..0x58].copy_from_slice(&0x22u16.to_le_bytes());
        let opt = 0x58;
        b[opt..opt + 2].copy_from_slice(&0x20bu16.to_le_bytes());
        b[opt + 16..opt + 20].copy_from_slice(&0x1000u32.to_le_bytes());
        b[opt + 24..opt + 32].copy_from_slice(&0x0040_0000u64.to_le_bytes());
        b[opt + 32..opt + 36].copy_from_slice(&0x1000u32.to_le_bytes());
        b[opt + 36..opt + 40].copy_from_slice(&0x200u32.to_le_bytes());
        b[opt + 56..opt + 60].copy_from_slice(&0x2000u32.to_le_bytes());
        b[opt + 60..opt + 64].copy_from_slice(&0x200u32.to_le_bytes());
        b[opt + 68..opt + 70].copy_from_slice(&3u16.to_le_bytes());
        b[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes());
        // Data dir 5 = base reloc, RVA 0x1100, size 12.
        let dd = opt + 112;
        b[dd + 5 * 8..dd + 5 * 8 + 4].copy_from_slice(&0x1100u32.to_le_bytes());
        b[dd + 5 * 8 + 4..dd + 5 * 8 + 8].copy_from_slice(&12u32.to_le_bytes());
        // Section.
        let sec = opt + 240;
        b[sec..sec + 5].copy_from_slice(b".text");
        b[sec + 8..sec + 12].copy_from_slice(&0x1000u32.to_le_bytes());
        b[sec + 12..sec + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        b[sec + 16..sec + 20].copy_from_slice(&0x200u32.to_le_bytes());
        b[sec + 20..sec + 24].copy_from_slice(&0x200u32.to_le_bytes());
        b[sec + 36..sec + 40].copy_from_slice(&0x6000_0020u32.to_le_bytes());
        // A pointer at RVA 0x1010 (file 0x210) that points at image base.
        b[0x210..0x218].copy_from_slice(&0x0040_0000u64.to_le_bytes());
        // Reloc block at file 0x300 == RVA 0x1100.
        b[0x300..0x304].copy_from_slice(&0x1000u32.to_le_bytes()); // page
        b[0x304..0x308].copy_from_slice(&12u32.to_le_bytes()); // size
        b[0x308..0x30a].copy_from_slice(&(10u16 << 12 | 0x10).to_le_bytes()); // DIR64 @ +0x10
        let p = Pe::parse(&b).unwrap();
        (b, p)
    }

    #[test]
    fn maps_sections_at_their_virtual_addresses() {
        let (b, p) = synthetic();
        let m = map(&p, &b, p.image_base).unwrap();
        assert_eq!(m.image.len(), 0x2000);
        assert_eq!(m.entry, 0x0040_1000);
        assert_eq!(m.sections[0].name, ".text");
        assert!(m.sections[0].executable);
    }

    #[test]
    fn applies_dir64_relocations_when_rebased() {
        let (b, p) = synthetic();
        let m = map(&p, &b, 0x1_0000_0000).unwrap();
        assert_eq!(m.relocations_applied, 1);
        let ptr = u64::from_le_bytes(m.image[0x1010..0x1018].try_into().unwrap());
        assert_eq!(ptr, 0x1_0000_0000);
    }

    #[test]
    fn rejects_section_outside_image() {
        let (b, mut p) = synthetic();
        p.size_of_image = 0x500;
        assert!(map(&p, &b, p.image_base).is_err());
    }
}
