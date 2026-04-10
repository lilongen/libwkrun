//! Demo: Boot a Linux VM through the runner.rs code path.
//!
//! This example exercises the full Phase 5+ production path:
//!   VmContext -> DeviceManager::from_context() -> build_kernel_cmdline() -> runner::run()
//!
//! This is the same code path that `wkrun_start_enter()` uses.
//!
//! With `--async`, it exercises the non-blocking start/wait/stop path:
//!   context::take_ctx() -> runner::start() -> sleep(5s) -> runner::stop() -> runner::wait()
//!
//! Usage:
//!   cargo run --example demo_runner -- <kernel> [options]
//!
//! Options:
//!   --ram <MiB>          RAM size (default: 256)
//!   --initramfs <path>   Initramfs path
//!   --disk <path>        Disk image path (raw format)
//!   --share <path>       9p share directory (tag: "hostshare")
//!   --cmdline <str>      Extra kernel command line parameters
//!   --async              Use non-blocking start/wait/stop (runs for 5s then stops)
//!
//! Example (Win10):
//!   cargo run --example demo_runner -- vmlinuz-virt --ram 256 --initramfs initramfs-virt-9p.cpio.gz
//!   cargo run --example demo_runner -- vmlinuz-virt --ram 256 --initramfs initramfs.cpio.gz --share D:\testshare
//!   cargo run --example demo_runner -- vmlinuz-virt --ram 256 --initramfs initramfs-virt-9p.cpio.gz --async

use std::env;
use std::path::PathBuf;

use wkrun::vmm::context::{self, DiskConfig, FsMount, DISK_FORMAT_RAW};

struct DemoConfig {
    kernel_path: PathBuf,
    ram_mib: u32,
    initramfs_path: Option<PathBuf>,
    disk_path: Option<PathBuf>,
    share_path: Option<PathBuf>,
    extra_cmdline: Option<String>,
    async_mode: bool,
}

fn parse_args() -> DemoConfig {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 || args[1] == "--help" || args[1] == "-h" {
        eprintln!("Usage: {} <kernel-path> [options]", args[0]);
        eprintln!();
        eprintln!("Options:");
        eprintln!("  --ram <MiB>          RAM size (default: 256)");
        eprintln!("  --initramfs <path>   Initramfs path");
        eprintln!("  --disk <path>        Disk image path (raw format)");
        eprintln!("  --share <path>       9p share directory (tag: \"hostshare\")");
        eprintln!("  --cmdline <str>      Extra kernel command line");
        eprintln!("  --async              Non-blocking start/wait/stop (runs for 5s then stops)");
        eprintln!();
        eprintln!("Example:");
        eprintln!(
            "  {} vmlinuz-virt --ram 256 --initramfs initramfs.cpio.gz",
            args[0]
        );
        std::process::exit(1);
    }

    let mut config = DemoConfig {
        kernel_path: PathBuf::from(&args[1]),
        ram_mib: 256,
        initramfs_path: None,
        disk_path: None,
        share_path: None,
        extra_cmdline: None,
        async_mode: false,
    };

    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--ram" => {
                i += 1;
                config.ram_mib = args.get(i).and_then(|s| s.parse().ok()).unwrap_or_else(|| {
                    eprintln!("--ram requires a numeric value");
                    std::process::exit(1);
                });
            }
            "--initramfs" => {
                i += 1;
                config.initramfs_path = Some(PathBuf::from(args.get(i).unwrap_or_else(|| {
                    eprintln!("--initramfs requires a path");
                    std::process::exit(1);
                })));
            }
            "--disk" => {
                i += 1;
                config.disk_path = Some(PathBuf::from(args.get(i).unwrap_or_else(|| {
                    eprintln!("--disk requires a path");
                    std::process::exit(1);
                })));
            }
            "--share" => {
                i += 1;
                config.share_path = Some(PathBuf::from(args.get(i).unwrap_or_else(|| {
                    eprintln!("--share requires a path");
                    std::process::exit(1);
                })));
            }
            "--cmdline" => {
                i += 1;
                config.extra_cmdline = Some(
                    args.get(i)
                        .unwrap_or_else(|| {
                            eprintln!("--cmdline requires a string");
                            std::process::exit(1);
                        })
                        .clone(),
                );
            }
            "--async" => {
                config.async_mode = true;
            }
            other => {
                eprintln!("Unknown option: {}", other);
                eprintln!("Use --help for usage information.");
                std::process::exit(1);
            }
        }
        i += 1;
    }

    config
}

fn main() {
    env_logger::init();

    let config = parse_args();

    // Print configuration.
    eprintln!("=== libwkrun demo (runner.rs path) ===");
    eprintln!("Kernel:    {}", config.kernel_path.display());
    eprintln!("RAM:       {} MiB", config.ram_mib);
    if let Some(ref p) = config.initramfs_path {
        eprintln!("Initramfs: {}", p.display());
    }
    if let Some(ref p) = config.disk_path {
        eprintln!("Disk:      {}", p.display());
    }
    if let Some(ref p) = config.share_path {
        eprintln!("9p share:  {}", p.display());
    }
    if let Some(ref c) = config.extra_cmdline {
        eprintln!("Cmdline:   {}", c);
    }
    if config.async_mode {
        eprintln!("Mode:      async (start/stop/wait, 5s timeout)");
    }
    eprintln!();

    // Create and configure VmContext through the public API.
    // This is the same path as wkrun_start_enter():
    //   create_ctx() -> with_ctx_mut() -> take_ctx() -> runner::run()

    let ctx_id = context::create_ctx().unwrap_or_else(|e| {
        eprintln!("Failed to create context: {}", e);
        std::process::exit(1);
    });

    context::with_ctx_mut(ctx_id, |ctx| {
        ctx.num_vcpus = 1;
        ctx.ram_mib = config.ram_mib;
        ctx.kernel_path = Some(config.kernel_path.clone());
        ctx.initramfs_path = config.initramfs_path.clone();
        ctx.kernel_cmdline = config.extra_cmdline.clone();

        if let Some(ref dp) = config.disk_path {
            ctx.disks.push(DiskConfig {
                block_id: "vda".to_string(),
                path: dp.clone(),
                format: DISK_FORMAT_RAW,
                read_only: false,
            });
        }

        if let Some(ref sp) = config.share_path {
            ctx.fs_mounts.push(FsMount {
                tag: "hostshare".to_string(),
                host_path: sp.clone(),
            });
        }

        // No net config — no gvproxy/passt running for this demo.

        Ok(())
    })
    .unwrap_or_else(|e| {
        eprintln!("Failed to configure context: {}", e);
        std::process::exit(1);
    });

    eprintln!("--- Serial output begins ---");

    if config.async_mode {
        // Async path: start -> sleep -> stop -> wait.
        let ctx = context::take_ctx(ctx_id).unwrap_or_else(|e| {
            eprintln!("Failed to take context: {}", e);
            std::process::exit(1);
        });

        wkrun::vmm::runner::start(ctx_id, ctx).unwrap_or_else(|e| {
            eprintln!("--- start() failed: {} ---", e);
            std::process::exit(1);
        });
        eprintln!("[async] VM started, sleeping 5s...");

        std::thread::sleep(std::time::Duration::from_secs(5));

        eprintln!("[async] Requesting VM stop...");
        if let Err(e) = wkrun::vmm::runner::stop(ctx_id) {
            eprintln!("[async] stop() error (VM may have already exited): {}", e);
        }

        eprintln!("[async] Waiting for VM thread...");
        match wkrun::vmm::runner::wait(ctx_id) {
            Ok(exit_code) => {
                eprintln!();
                eprintln!("--- VM exited with code {} ---", exit_code);
                std::process::exit(exit_code);
            }
            Err(e) => {
                eprintln!();
                eprintln!("--- wait() error: {} ---", e);
                std::process::exit(1);
            }
        }
    } else {
        // Blocking path: take_ctx -> run.
        let ctx = context::take_ctx(ctx_id).unwrap_or_else(|e| {
            eprintln!("Failed to take context: {}", e);
            std::process::exit(1);
        });

        match wkrun::vmm::runner::run(ctx) {
            Ok(exit_code) => {
                eprintln!();
                eprintln!("--- VM exited with code {} ---", exit_code);
                std::process::exit(exit_code);
            }
            Err(e) => {
                eprintln!();
                eprintln!("--- VM error: {} ---", e);
                std::process::exit(1);
            }
        }
    }
}
