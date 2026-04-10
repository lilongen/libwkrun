//! Linux kernel boot support for x86_64.
//!
//! Implements direct boot of a Linux bzImage kernel, setting up:
//! - Page tables (PML4 → PDPT → PD) for identity-mapping 4GB
//! - GDT with code, data, and TSS segments
//! - Boot parameters (zero page / struct boot_params)
//! - vCPU registers for 64-bit long mode entry
//! - Kernel loader for bzImage format

pub mod loader;
pub mod params;
pub mod setup;
