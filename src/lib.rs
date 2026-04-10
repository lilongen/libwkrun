//! libwkrun — Windows-native libkrun-compatible VMM library
//!
//! Provides a C API surface compatible with libkrun, backed by WHPX
//! (Windows Hypervisor Platform) for running lightweight VMs on Windows.

pub mod boot;
pub mod devices;
pub mod error;
pub mod vmm;

#[cfg(target_os = "windows")]
mod capi;

pub use error::{Result, WkrunError};

/// Initialize logging from the RUST_LOG environment variable.
///
/// Call once before using the library. Safe to call multiple times
/// (subsequent calls are no-ops).
pub fn init_logging() {
    let _ = env_logger::try_init();
}
