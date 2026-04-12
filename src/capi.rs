//! C API for libwkrun — libkrun-compatible interface.
//!
//! All functions follow the libkrun convention:
//! - Return 0 on success, negative on error
//! - Context IDs are u32
//! - Strings are null-terminated C strings

use std::ffi::CStr;
use std::os::raw::c_char;
use std::path::PathBuf;

use crate::error::WkrunError;
use crate::vmm::context::{
    self, DiskConfig, FsMount, NetConfig, VsockPort, DISK_FORMAT_QCOW2, DISK_FORMAT_RAW,
};
use crate::vmm::types::VmState;

/// Convert a Result to a C API return code (0 = success, negative = error).
fn to_c_result(result: crate::error::Result<()>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(ref e) => {
            log::error!("{}", e);
            i32::from(e)
        }
    }
}

/// Convert a C string to a Rust PathBuf. Returns None for null pointers.
///
/// # Safety
///
/// The pointer must be null or point to a valid null-terminated C string.
unsafe fn c_str_to_path(ptr: *const c_char) -> Option<PathBuf> {
    if ptr.is_null() {
        None
    } else {
        Some(PathBuf::from(
            CStr::from_ptr(ptr).to_string_lossy().into_owned(),
        ))
    }
}

/// Convert a C string to a Rust String. Returns None for null pointers.
///
/// # Safety
///
/// The pointer must be null or point to a valid null-terminated C string.
unsafe fn c_str_to_string(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        None
    } else {
        Some(CStr::from_ptr(ptr).to_string_lossy().into_owned())
    }
}

/// Convert a null-terminated array of C strings to a Vec<String>.
///
/// # Safety
///
/// `arr` must be null or point to a null-terminated array of null-terminated C strings.
unsafe fn c_str_array_to_vec(arr: *const *const c_char) -> Vec<String> {
    if arr.is_null() {
        return Vec::new();
    }
    let mut result = Vec::new();
    let mut ptr = arr;
    loop {
        let s = *ptr;
        if s.is_null() {
            break;
        }
        result.push(CStr::from_ptr(s).to_string_lossy().into_owned());
        ptr = ptr.add(1);
    }
    result
}

// ============================================================================
// Public C API
// ============================================================================

/// Create a new VM context. Returns context ID (>= 0) on success, -1 on error.
#[no_mangle]
pub extern "C" fn wkrun_create_ctx() -> i32 {
    match context::create_ctx() {
        Ok(id) => id as i32,
        Err(e) => {
            log::error!("wkrun_create_ctx: {}", e);
            -1
        }
    }
}

/// Free (destroy) a VM context. Returns 0 on success, -1 on error.
#[no_mangle]
pub extern "C" fn wkrun_free_ctx(ctx_id: u32) -> i32 {
    to_c_result(context::free_ctx(ctx_id))
}

/// Set VM configuration (vCPUs and RAM).
#[no_mangle]
pub extern "C" fn wkrun_set_vm_config(ctx_id: u32, num_vcpus: u8, ram_mib: u32) -> i32 {
    to_c_result(context::with_ctx_mut(ctx_id, |ctx| {
        if ctx.state != VmState::Created {
            return Err(WkrunError::InvalidState {
                expected: "Created",
                actual: ctx.state.to_string(),
            });
        }
        if num_vcpus == 0 {
            return Err(WkrunError::Config("num_vcpus must be > 0".into()));
        }
        if ram_mib == 0 {
            return Err(WkrunError::Config("ram_mib must be > 0".into()));
        }
        ctx.num_vcpus = num_vcpus;
        ctx.ram_mib = ram_mib;
        Ok(())
    }))
}

/// Set the root filesystem path.
#[no_mangle]
pub unsafe extern "C" fn wkrun_set_root(ctx_id: u32, root_path: *const c_char) -> i32 {
    to_c_result(context::with_ctx_mut(ctx_id, |ctx| {
        ctx.root_path = c_str_to_path(root_path);
        Ok(())
    }))
}

/// Add a filesystem mount (virtiofs-compatible, implemented as 9p on Windows).
#[no_mangle]
pub unsafe extern "C" fn wkrun_add_virtiofs(
    ctx_id: u32,
    tag: *const c_char,
    host_path: *const c_char,
) -> i32 {
    to_c_result(context::with_ctx_mut(ctx_id, |ctx| {
        let tag = c_str_to_string(tag)
            .ok_or_else(|| WkrunError::Config("virtiofs tag cannot be null".into()))?;
        let path = c_str_to_path(host_path)
            .ok_or_else(|| WkrunError::Config("virtiofs path cannot be null".into()))?;
        ctx.fs_mounts.push(FsMount {
            tag,
            host_path: path,
        });
        Ok(())
    }))
}

/// Add a block device.
#[no_mangle]
pub unsafe extern "C" fn wkrun_add_disk2(
    ctx_id: u32,
    block_id: *const c_char,
    disk_path: *const c_char,
    format: u32,
    read_only: bool,
) -> i32 {
    to_c_result(context::with_ctx_mut(ctx_id, |ctx| {
        let id = c_str_to_string(block_id)
            .ok_or_else(|| WkrunError::Config("block_id cannot be null".into()))?;
        let path = c_str_to_path(disk_path)
            .ok_or_else(|| WkrunError::Config("disk_path cannot be null".into()))?;
        if format != DISK_FORMAT_RAW && format != DISK_FORMAT_QCOW2 {
            return Err(WkrunError::Config(format!(
                "unsupported disk format: {}",
                format
            )));
        }
        ctx.disks.push(DiskConfig {
            block_id: id,
            path,
            format,
            read_only,
        });
        Ok(())
    }))
}

/// Add a vsock port bridge (guest vsock port → host named pipe/socket).
#[no_mangle]
pub unsafe extern "C" fn wkrun_add_vsock_port2(
    ctx_id: u32,
    port: u32,
    filepath: *const c_char,
    listen: bool,
) -> i32 {
    to_c_result(context::with_ctx_mut(ctx_id, |ctx| {
        let path = c_str_to_path(filepath)
            .ok_or_else(|| WkrunError::Config("vsock filepath cannot be null".into()))?;
        ctx.vsock_ports.push(VsockPort {
            port,
            host_path: path,
            listen,
            host_tcp_port: None,
        });
        Ok(())
    }))
}

/// Set the guest executable and arguments.
#[no_mangle]
pub unsafe extern "C" fn wkrun_set_exec(
    ctx_id: u32,
    exec_path: *const c_char,
    argv: *const *const c_char,
    envp: *const *const c_char,
) -> i32 {
    to_c_result(context::with_ctx_mut(ctx_id, |ctx| {
        ctx.exec_path = c_str_to_string(exec_path);
        ctx.argv = c_str_array_to_vec(argv);
        ctx.envp = c_str_array_to_vec(envp);
        Ok(())
    }))
}

/// Set environment variables.
#[no_mangle]
pub unsafe extern "C" fn wkrun_set_env(ctx_id: u32, envp: *const *const c_char) -> i32 {
    to_c_result(context::with_ctx_mut(ctx_id, |ctx| {
        ctx.envp = c_str_array_to_vec(envp);
        Ok(())
    }))
}

/// Set the guest working directory.
#[no_mangle]
pub unsafe extern "C" fn wkrun_set_workdir(ctx_id: u32, workdir: *const c_char) -> i32 {
    to_c_result(context::with_ctx_mut(ctx_id, |ctx| {
        ctx.workdir = c_str_to_string(workdir);
        Ok(())
    }))
}

/// Set console output file path.
#[no_mangle]
pub unsafe extern "C" fn wkrun_set_console_output(ctx_id: u32, filepath: *const c_char) -> i32 {
    to_c_result(context::with_ctx_mut(ctx_id, |ctx| {
        ctx.console_output = c_str_to_path(filepath);
        Ok(())
    }))
}

/// Set the kernel image for direct boot.
#[no_mangle]
pub unsafe extern "C" fn wkrun_set_kernel(
    ctx_id: u32,
    kernel_path: *const c_char,
    _format: u32,
    initramfs: *const c_char,
    cmdline: *const c_char,
) -> i32 {
    to_c_result(context::with_ctx_mut(ctx_id, |ctx| {
        ctx.kernel_path = c_str_to_path(kernel_path);
        ctx.initramfs_path = c_str_to_path(initramfs);
        ctx.kernel_cmdline = c_str_to_string(cmdline);
        Ok(())
    }))
}

/// Set UID (no-op on Windows — no Unix UID concept).
#[no_mangle]
pub extern "C" fn wkrun_setuid(_ctx_id: u32, _uid: u32) -> i32 {
    0 // No-op on Windows
}

/// Set GID (no-op on Windows — no Unix GID concept).
#[no_mangle]
pub extern "C" fn wkrun_setgid(_ctx_id: u32, _gid: u32) -> i32 {
    0 // No-op on Windows
}

/// Set GPU options (no-op — BoxLite is headless).
#[no_mangle]
pub extern "C" fn wkrun_set_gpu_options(_ctx_id: u32, _flags: u32) -> i32 {
    0 // No-op
}

/// Set guest resource limits (libkrun-compatible).
///
/// Each string in the null-terminated array has format "RESOURCE=CUR:MAX",
/// e.g. "RLIMIT_NOFILE=1024:4096".
///
/// # Safety
///
/// `rlimits` must be null or a null-terminated array of null-terminated C strings.
#[no_mangle]
pub unsafe extern "C" fn wkrun_set_rlimits(ctx_id: u32, rlimits: *const *const c_char) -> i32 {
    to_c_result(context::with_ctx_mut(ctx_id, |ctx| {
        ctx.rlimits = c_str_array_to_vec(rlimits);
        Ok(())
    }))
}

/// Add a network device backed by a userspace networking proxy.
///
/// `socket_path` is the path to the proxy's Unix socket (or "host:port" for TCP on Windows).
/// `mac` is a pointer to 6 bytes of MAC address, or null to auto-generate.
///
/// # Safety
///
/// `socket_path` must be a valid null-terminated C string.
/// `mac` must be null or point to at least 6 bytes.
#[no_mangle]
pub unsafe extern "C" fn wkrun_add_net(
    ctx_id: u32,
    socket_path: *const c_char,
    mac: *const u8,
) -> i32 {
    to_c_result(context::with_ctx_mut(ctx_id, |ctx| {
        let path = c_str_to_path(socket_path)
            .ok_or_else(|| WkrunError::Config("net socket_path cannot be null".into()))?;
        let mac_addr = if mac.is_null() {
            crate::devices::virtio::net::generate_mac(ctx_id)
        } else {
            let mut buf = [0u8; 6];
            std::ptr::copy_nonoverlapping(mac, buf.as_mut_ptr(), 6);
            buf
        };
        ctx.net_config = Some(NetConfig {
            mac: mac_addr,
            socket_path: path,
        });
        Ok(())
    }))
}

/// Get captured console output for a VM.
///
/// If `buf` is null or `buf_size` is 0, returns the total number of bytes available.
/// Otherwise, copies up to `buf_size` bytes into `buf` and returns the number copied.
/// Returns -1 if the ctx_id has no console buffer.
///
/// # Safety
///
/// `buf` must be null or point to at least `buf_size` bytes of writable memory.
#[no_mangle]
pub unsafe extern "C" fn wkrun_get_console_output(ctx_id: u32, buf: *mut u8, buf_size: u32) -> i32 {
    let output = match crate::vmm::devices::get_console_output(ctx_id) {
        Some(data) => data,
        None => return -1,
    };

    if buf.is_null() || buf_size == 0 {
        return output.len() as i32;
    }

    let copy_len = std::cmp::min(output.len(), buf_size as usize);
    if copy_len > 0 {
        std::ptr::copy_nonoverlapping(output.as_ptr(), buf, copy_len);
    }
    copy_len as i32
}

/// Start the VM. Spawns VM threads, returns immediately.
/// Returns 0 on success, negative on error.
#[no_mangle]
pub extern "C" fn wkrun_start(ctx_id: u32) -> i32 {
    let ctx = match context::take_ctx(ctx_id) {
        Ok(ctx) => ctx,
        Err(ref e) => {
            log::error!("wkrun_start: {}", e);
            return i32::from(e);
        }
    };
    to_c_result(crate::vmm::runner::start(ctx_id, ctx))
}

/// Block until the VM exits. Returns the guest exit code.
#[no_mangle]
pub extern "C" fn wkrun_wait(ctx_id: u32) -> i32 {
    match crate::vmm::runner::wait(ctx_id) {
        Ok(exit_code) => exit_code,
        Err(ref e) => {
            log::error!("wkrun_wait: {}", e);
            i32::from(e)
        }
    }
}

/// Force-stop the VM. Returns 0 on success.
#[no_mangle]
pub extern "C" fn wkrun_stop(ctx_id: u32) -> i32 {
    to_c_result(crate::vmm::runner::stop(ctx_id))
}

/// Initialize logging from the RUST_LOG environment variable.
///
/// Call this once before any other wkrun_ function to enable log output.
/// If RUST_LOG is not set, defaults to "warn" level.
#[no_mangle]
pub extern "C" fn wkrun_init_logging() {
    crate::init_logging();
}

/// Set the maximum log level.
///
/// Levels: 1=error, 2=warn, 3=info, 4=debug, 5=trace.
/// Returns 0 on success, -1 for invalid level.
#[no_mangle]
pub extern "C" fn wkrun_set_log_level(level: u32) -> i32 {
    let filter = match level {
        1 => log::LevelFilter::Error,
        2 => log::LevelFilter::Warn,
        3 => log::LevelFilter::Info,
        4 => log::LevelFilter::Debug,
        5 => log::LevelFilter::Trace,
        _ => return -1,
    };
    log::set_max_level(filter);
    0
}

/// Start VM and block until exit (libkrun-compatible).
/// This is the equivalent of krun_start_enter().
///
/// Takes ownership of the context (removes it from the global map),
/// creates the WHPX partition, loads the kernel, and runs the vCPU
/// loop until the guest shuts down or an error occurs.
///
/// Returns the guest exit code (0 = clean shutdown, negative = error).
#[no_mangle]
pub extern "C" fn wkrun_start_enter(ctx_id: u32) -> i32 {
    let ctx = match context::take_ctx(ctx_id) {
        Ok(ctx) => ctx,
        Err(e) => {
            log::error!("wkrun_start_enter: {}", e);
            return i32::from(&e);
        }
    };

    match crate::vmm::runner::run(ctx) {
        Ok(exit_code) => exit_code,
        Err(ref e) => {
            log::error!("wkrun_start_enter: {}", e);
            i32::from(e)
        }
    }
}
