//! COM1 serial output. The kernel's only reliable console: it works on every
//! machine, in every VM, before any graphics driver exists.

use core::arch::asm;

const PORT: u16 = 0x3f8;

#[inline]
unsafe fn outb(port: u16, value: u8) {
    asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags));
}

#[inline]
unsafe fn inb(port: u16) -> u8 {
    let value: u8;
    asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack, preserves_flags));
    value
}

pub fn init() {
    unsafe {
        outb(PORT + 1, 0x00); // no UART interrupts
        outb(PORT + 3, 0x80); // DLAB on
        outb(PORT + 0, 0x03); // divisor 3 -> 38400 baud
        outb(PORT + 1, 0x00);
        outb(PORT + 3, 0x03); // 8 data bits, no parity, one stop
        outb(PORT + 2, 0xc7); // FIFO on, cleared
        outb(PORT + 4, 0x03); // DTR + RTS
    }
}

fn transmitter_ready() -> bool {
    unsafe { inb(PORT + 5) & 0x20 != 0 }
}

pub fn write_byte(byte: u8) {
    // A broken or absent UART must not hang the kernel forever; give up after
    // a bounded spin.
    let mut spins = 0u32;
    while !transmitter_ready() {
        spins += 1;
        if spins > 2_000_000 {
            return;
        }
        core::hint::spin_loop();
    }
    unsafe { outb(PORT, byte) };
}

/// `core::fmt::Write` sink, so `write!`/`writeln!` work in the kernel.
pub struct Out;

impl core::fmt::Write for Out {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for &b in s.as_bytes() {
            if b == b'\n' {
                write_byte(b'\r');
            }
            write_byte(b);
        }
        Ok(())
    }
}
