//! Boot-time framebuffer painting.
//!
//! This is a visual proof that the path bootloader -> paging -> kernel -> pixels
//! works. It draws the srcOS gradient (the same cyan -> violet -> pink as the
//! fastfetch logo) and a band of the five personality colours.

use crate::limine::Framebuffer;

type Rgb = (u8, u8, u8);

fn lerp(a: Rgb, b: Rgb, t: u32) -> Rgb {
    let mix = |x: u8, y: u8| -> u8 {
        let (x, y) = (x as u32, y as u32);
        ((x * (255 - t) + y * t) / 255) as u8
    };
    (mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

fn scale(c: Rgb, t: u32) -> Rgb {
    let f = |x: u8| ((x as u32 * t) / 255) as u8;
    (f(c.0), f(c.1), f(c.2))
}

const CYAN: Rgb = (0, 229, 255);
const VIOLET: Rgb = (124, 77, 255);
const PINK: Rgb = (255, 64, 180);
const VOID: Rgb = (8, 8, 12);

/// One colour per personality, in the same order as the boot table.
const BAND: [Rgb; 5] = [
    (235, 238, 245), // native
    (255, 196, 0),   // linux
    (0, 120, 215),   // win32
    (200, 212, 224), // darwin
    (61, 220, 132),  // android
];

fn canvas(x: u64, y: u64, w: u64, h: u64) -> Rgb {
    let t = (x * 255 / w.max(1).saturating_sub(1).max(1)) as u32;
    let c = if t < 128 {
        lerp(CYAN, VIOLET, t * 2)
    } else {
        lerp(VIOLET, PINK, (t - 128) * 2)
    };
    // Fade downward for depth, with a faint scanline texture.
    let depth = (y * 255 / h.max(1)) as u32;
    let c = scale(c, 255 - depth / 3);
    if y % 3 == 0 {
        scale(c, 225)
    } else {
        c
    }
}

pub fn paint(fb: &Framebuffer) -> Result<(), &'static str> {
    if fb.address.is_null() {
        return Err("null framebuffer pointer");
    }
    if !matches!(fb.bpp, 24 | 32) {
        return Err("pixel format is not 24/32 bpp");
    }
    if fb.memory_model != crate::limine::FRAMEBUFFER_RGB {
        return Err("not an RGB framebuffer");
    }
    if fb.width == 0 || fb.height == 0 {
        return Err("zero-sized display");
    }

    let bpp = (fb.bpp / 8) as usize;
    let (w, h, pitch) = (fb.width, fb.height, fb.pitch as usize);
    let band_top = h * 13 / 16;
    let inset_x = (w / 200).max(2);
    let inset_y = (h / 64).max(2);

    for y in 0..h {
        let row = fb.address as usize + y as usize * pitch;
        for x in 0..w {
            let color = if y + 2 >= band_top {
                let slot = (x * 5 / w).min(4);
                let left = slot * w / 5;
                let right = (slot + 1) * w / 5;
                if x >= left + inset_x && x + inset_x < right && y >= band_top + inset_y {
                    BAND[slot as usize]
                } else {
                    VOID
                }
            } else {
                canvas(x, y, w, h)
            };
            unsafe {
                let px = (row + x as usize * bpp) as *mut u8;
                px.write_volatile(color.0);
                px.add(1).write_volatile(color.1);
                px.add(2).write_volatile(color.2);
                if bpp == 4 {
                    px.add(3).write_volatile(0xff);
                }
            }
        }
    }
    Ok(())
}
