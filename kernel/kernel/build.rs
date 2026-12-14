//! Link configuration for the freestanding kernel.
//!
//! The linker script path is absolute so the kernel builds from any directory.
//! `max-page-size=0x1000` is required by the Limine protocol: every PT_LOAD
//! segment must be page aligned, and the default for x86_64 is 2 MiB.

use std::env;

fn main() {
    let dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    println!("cargo:rustc-link-arg=-T{dir}/linker.ld");
    println!("cargo:rustc-link-arg=-zmax-page-size=0x1000");
    println!("cargo:rustc-link-arg=--build-id=none");
    println!("cargo:rerun-if-changed=linker.ld");
}
