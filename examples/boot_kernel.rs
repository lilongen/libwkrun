//! Boot a Linux bzImage kernel on WHPX with serial console output.
//!
//! This example demonstrates the complete boot chain:
//! 1. Parse bzImage header
//! 2. Load kernel into WHPX guest memory
//! 3. Set up 64-bit long mode (page tables, GDT, boot params)
//! 4. Run vCPU loop with I/O port emulation (PIT, PIC, serial, CMOS)
//! 5. Inject timer interrupts to drive the kernel scheduler
//! 6. Capture serial console (COM1) output
//! 7. (Phase 2) Virtio-blk disk via MMIO transport for root filesystem
//! 8. (Phase 3a) Virtio-vsock for host-guest communication
//!
//! Usage: cargo run --example boot_kernel -- <path-to-vmlinuz> [ram_mib] [disk_path]
//!
//! Example:
//!   cargo run --example boot_kernel -- vmlinuz-lts 256
//!   cargo run --example boot_kernel -- vmlinuz-lts 256 rootfs.ext4

#[cfg(target_os = "windows")]
fn cmos_read(addr: u8) -> u8 {
    match addr {
        0x00 => 0,    // Seconds
        0x02 => 0,    // Minutes
        0x04 => 12,   // Hours (12 noon)
        0x06 => 3,    // Day of week (Wednesday)
        0x07 => 1,    // Day of month
        0x08 => 1,    // Month (January)
        0x09 => 25,   // Year (2025)
        0x0A => 0x26, // Status A: no update in progress, 32.768 kHz
        0x0B => 0x02, // Status B: 24-hour, BCD mode
        0x0C => 0x00, // Status C: no interrupt source
        0x0D => 0x80, // Status D: battery OK
        0x0E => 0x00, // Diagnostic status
        0x0F => 0x00, // Shutdown status
        0x10 => 0x00, // Floppy drive type
        0x12 => 0x00, // Hard drive type
        0x15 => 0x80, // Base memory low byte (640KB = 0x0280)
        0x16 => 0x02, // Base memory high byte
        0x17 => 0x00, // Extended memory low (kernel uses E820)
        0x18 => 0x00, // Extended memory high
        0x32 => 0x20, // Century (20xx)
        _ => 0x00,
    }
}

/// MMIO base address for the first virtio device.
/// Above guest RAM (256MB), below 4GB identity map.
/// This region is NOT mapped in the WHPX partition — accesses trigger
/// memory access exits, which is the MMIO mechanism.
#[cfg(target_os = "windows")]
const VIRTIO_MMIO_BASE: u64 = 0xD000_0000;

/// Size of the MMIO region.
#[cfg(target_os = "windows")]
const VIRTIO_MMIO_SIZE: u64 = 0x200;

/// IRQ line for virtio-blk (must not conflict with PIT/0, keyboard/1, cascade/2, COM1/4).
#[cfg(target_os = "windows")]
const VIRTIO_BLK_IRQ: u8 = 5;

/// MMIO base address for the second virtio device (vsock).
/// Next 512-byte region after virtio-blk.
#[cfg(target_os = "windows")]
const VIRTIO_VSOCK_MMIO_BASE: u64 = 0xD000_0200;

/// IRQ line for virtio-vsock.
#[cfg(target_os = "windows")]
const VIRTIO_VSOCK_IRQ: u8 = 6;

/// MMIO base address for the third virtio device (9p filesystem sharing).
/// Next 512-byte region after virtio-vsock.
#[cfg(target_os = "windows")]
const VIRTIO_9P_MMIO_BASE: u64 = 0xD000_0400;

/// IRQ line for virtio-9p.
#[cfg(target_os = "windows")]
const VIRTIO_9P_IRQ: u8 = 7;

#[cfg(target_os = "windows")]
fn main() {
    use std::env;
    use std::fs;
    use std::fs::File;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use wkrun::boot::loader::load_kernel_with_initrd;
    use wkrun::devices::pic::Pic;
    use wkrun::devices::pit::Pit;
    use wkrun::devices::serial::{Serial, COM1_BASE};
    use wkrun::devices::virtio::block::VirtioBlock;
    use wkrun::devices::virtio::mmio::VirtioMmioDevice;
    use wkrun::devices::virtio::p9::Virtio9p;
    use wkrun::devices::virtio::queue::GuestMemoryAccessor;
    use wkrun::devices::virtio::vsock::VirtioVsock;
    use wkrun::error::Result;
    use wkrun::vmm::memory::GuestMemory;
    use wkrun::vmm::types::VcpuExit;
    use wkrun::vmm::vcpu::IoHandler;
    use wkrun::vmm::whpx::{WhpxPartition, WhpxVcpu};

    // Implement GuestMemoryAccessor for GuestMemory so virtqueue can access guest RAM.
    struct GuestMemoryAdapter<'a>(&'a GuestMemory);

    impl<'a> GuestMemoryAccessor for GuestMemoryAdapter<'a> {
        fn read_at(&self, addr: u64, buf: &mut [u8]) -> Result<()> {
            self.0.read_at_addr(addr, buf)
        }
        fn write_at(&self, addr: u64, data: &[u8]) -> Result<()> {
            self.0.write_at_addr(addr, data)
        }
    }

    // Parse arguments.
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!(
            "Usage: {} <path-to-vmlinuz> [ram_mib] [disk_path] [initrd_path] [share_path]",
            args[0]
        );
        eprintln!(
            "Example: {} vmlinuz-lts 256 rootfs.ext4 initramfs.cpio.gz /path/to/share",
            args[0]
        );
        std::process::exit(1);
    }
    let kernel_path = &args[1];
    let ram_mib: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(256);
    let disk_path = args.get(3).map(|s| s.as_str());
    let initrd_path = args.get(4).map(|s| s.as_str());
    let share_path = args.get(5).map(|s| s.as_str());

    eprintln!("=== libwkrun kernel boot ===");
    eprintln!("Kernel: {}", kernel_path);
    eprintln!("RAM: {} MiB", ram_mib);
    if let Some(dp) = disk_path {
        eprintln!("Disk: {}", dp);
    }
    if let Some(ip) = initrd_path {
        eprintln!("Initrd: {}", ip);
    }
    if let Some(sp) = share_path {
        eprintln!("9p share: {}", sp);
    }

    // Read kernel image.
    let kernel_image = fs::read(kernel_path).unwrap_or_else(|e| {
        eprintln!("Failed to read kernel '{}': {}", kernel_path, e);
        std::process::exit(1);
    });
    eprintln!(
        "Kernel size: {} bytes ({:.1} MiB)",
        kernel_image.len(),
        kernel_image.len() as f64 / 1024.0 / 1024.0
    );

    // Check WHPX availability.
    let available = WhpxPartition::is_available().expect("failed to check WHPX");
    if !available {
        eprintln!("WHPX is not available on this system.");
        std::process::exit(1);
    }

    // Create partition (no APIC emulation — avoids crash on some Win10 hardware).
    let partition = WhpxPartition::new().expect("create partition");
    partition
        .set_processor_count(1)
        .expect("set processor count");
    partition.setup().expect("setup partition");

    // Allocate and map guest memory.
    let guest_mem = GuestMemory::new(ram_mib).expect("allocate guest memory");
    guest_mem
        .map_to_partition(&partition)
        .expect("map guest memory");

    // Build kernel command line.
    let base_cmdline = "console=ttyS0 earlyprintk=serial,ttyS0,115200 noapic nolapic noacpi nosmp";
    let mut cmdline = base_cmdline.to_string();
    if disk_path.is_some() {
        // Add virtio-mmio device specification for kernel discovery.
        // Format: virtio_mmio.device=<size>@<base>:<irq>
        cmdline = format!(
            "{} root=/dev/vda rw virtio_mmio.device={}@0x{:x}:{}",
            cmdline, VIRTIO_MMIO_SIZE, VIRTIO_MMIO_BASE, VIRTIO_BLK_IRQ
        );
    }
    // Always add the vsock MMIO device.
    cmdline = format!(
        "{} virtio_mmio.device={}@0x{:x}:{}",
        cmdline, VIRTIO_MMIO_SIZE, VIRTIO_VSOCK_MMIO_BASE, VIRTIO_VSOCK_IRQ
    );
    // Add 9p MMIO device if share path provided.
    if share_path.is_some() {
        cmdline = format!(
            "{} virtio_mmio.device={}@0x{:x}:{}",
            cmdline, VIRTIO_MMIO_SIZE, VIRTIO_9P_MMIO_BASE, VIRTIO_9P_IRQ
        );
    }

    // Read initrd if provided.
    let initrd_data = initrd_path.map(|ip| {
        fs::read(ip).unwrap_or_else(|e| {
            eprintln!("Failed to read initrd '{}': {}", ip, e);
            std::process::exit(1);
        })
    });

    // Load kernel (with optional initrd).
    let initrd_ref = initrd_data.as_deref();
    let (regs, sregs) =
        load_kernel_with_initrd(&guest_mem, &kernel_image, &cmdline, ram_mib, initrd_ref)
            .expect("load kernel");

    eprintln!(
        "Kernel loaded at 0x100000, 64-bit entry RIP=0x{:X}",
        regs.rip
    );
    eprintln!(
        "Mode: 64-bit long mode (CR0={:#X}, EFER={:#X})",
        sregs.cr0, sregs.efer
    );
    eprintln!("Cmdline: {}", cmdline);
    if let Some(ref data) = initrd_data {
        eprintln!(
            "Initrd loaded: {} bytes ({:.1} KiB)",
            data.len(),
            data.len() as f64 / 1024.0
        );
    }

    // Set up virtio-blk device if disk path provided.
    let mut virtio_blk_dev = disk_path.map(|dp| {
        let file = File::options()
            .read(true)
            .write(true)
            .open(dp)
            .unwrap_or_else(|e| {
                eprintln!("Failed to open disk '{}': {}", dp, e);
                std::process::exit(1);
            });
        let blk = VirtioBlock::new(file, false).unwrap_or_else(|e| {
            eprintln!("Failed to create virtio-blk device: {}", e);
            std::process::exit(1);
        });
        eprintln!(
            "Virtio-blk: {} sectors ({} MiB) at MMIO 0x{:X}, IRQ {}",
            blk.capacity(),
            blk.capacity() * 512 / 1024 / 1024,
            VIRTIO_MMIO_BASE,
            VIRTIO_BLK_IRQ
        );
        VirtioMmioDevice::new(blk)
    });

    // Set up virtio-vsock device.
    let mut vsock_backend = VirtioVsock::new(3); // Guest CID = 3.
                                                 // Listen on ports used by BoxLite: 2695 (gRPC) and 2696 (ready signal).
    if let Err(e) = vsock_backend.listen(2695) {
        eprintln!("Warning: failed to listen on vsock port 2695: {}", e);
    }
    if let Err(e) = vsock_backend.listen(2696) {
        eprintln!("Warning: failed to listen on vsock port 2696: {}", e);
    }
    let mut virtio_vsock_dev = VirtioMmioDevice::new(vsock_backend);
    eprintln!(
        "Virtio-vsock: guest CID=3 at MMIO 0x{:X}, IRQ {}",
        VIRTIO_VSOCK_MMIO_BASE, VIRTIO_VSOCK_IRQ
    );

    // Set up virtio-9p device if share path provided.
    let mut virtio_9p_dev = share_path.map(|sp| {
        let p9 = Virtio9p::new("hostshare", std::path::PathBuf::from(sp), false);
        eprintln!(
            "Virtio-9p: tag='{}' share='{}' at MMIO 0x{:X}, IRQ {}",
            p9.tag(),
            sp,
            VIRTIO_9P_MMIO_BASE,
            VIRTIO_9P_IRQ
        );
        VirtioMmioDevice::new(p9)
    });

    eprintln!();
    eprintln!("--- Serial output begins ---");

    // Create vCPU and set registers.
    let vcpu = WhpxVcpu::new(&partition, 0).expect("create vCPU");
    vcpu.set_registers(&regs).expect("set registers");
    vcpu.set_special_registers(&sregs)
        .expect("set special registers");

    // Devices.
    let serial = Serial::stdout(COM1_BASE);
    let mut pic = Pic::new();
    let mut pit = Pit::new();

    // CMOS/RTC address latch.
    let mut cmos_addr: u8 = 0;

    // Track whether we've requested an interrupt window.
    let mut window_requested = false;

    // Time tracking for PIT.
    let mut last_tick = Instant::now();

    // Timer thread: periodically cancel the vCPU so we can deliver timer interrupts.
    // Without this, the kernel can enter long compute-bound phases with no vCPU exits,
    // and we'd never get a chance to tick the PIT and inject interrupts.
    let timer_running = Arc::new(AtomicBool::new(true));
    let timer_flag = timer_running.clone();
    let canceller = vcpu.canceller();
    let timer_thread = std::thread::spawn(move || {
        while timer_flag.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(1));
            let _ = canceller.cancel();
        }
    });

    // vCPU run loop.
    let mut exit_count: u64 = 0;
    let max_exits: u64 = 500_000_000;
    let mut halt_count: u64 = 0;
    let max_halts: u64 = 100_000; // Give up after too many consecutive halts without progress.

    let boot_start = Instant::now();

    loop {
        // Tick PIT based on elapsed wall clock time.
        let now = Instant::now();
        let elapsed_ns = now.duration_since(last_tick).as_nanos() as u64;
        last_tick = now;

        if elapsed_ns > 0 {
            let fires = pit.tick(elapsed_ns);
            for _ in 0..fires {
                pic.raise_irq(0); // PIT counter 0 → IRQ 0.
            }
        }

        // Poll vsock for host-initiated data (non-blocking TCP reads).
        {
            let mem_adapter = GuestMemoryAdapter(&guest_mem);
            if virtio_vsock_dev.poll(&mem_adapter) {
                pic.raise_irq(VIRTIO_VSOCK_IRQ);
            }
        }

        // Try to inject pending interrupt before running vCPU.
        if pic.has_pending() {
            match vcpu.interrupts_enabled() {
                Ok(true) => {
                    if let Some(vector) = pic.acknowledge() {
                        vcpu.inject_interrupt(vector).expect("inject interrupt");
                        window_requested = false;
                    }
                }
                Ok(false) => {
                    if !window_requested {
                        vcpu.request_interrupt_window()
                            .expect("request interrupt window");
                        window_requested = true;
                    }
                }
                Err(_) => {}
            }
        }

        let exit = vcpu.run().expect("run vCPU");
        exit_count += 1;

        match exit {
            VcpuExit::IoOut { port, size, data } => {
                halt_count = 0;
                if serial.handles_port(port) {
                    serial.io_write(port, size, data);
                    // Raise IRQ 4 for serial transmit interrupt if pending.
                    if serial.has_interrupt() {
                        pic.raise_irq(4);
                    }
                } else if pic.handles_port(port) {
                    pic.write_port(port, data as u8);
                } else if pit.handles_port(port) {
                    pit.write_port(port, data as u8);
                } else if port == 0x70 {
                    cmos_addr = (data as u8) & 0x7F;
                }
                // Ignore writes to other ports (PS/2, etc.).
                vcpu.skip_instruction().expect("skip instruction");
            }
            VcpuExit::IoIn { port, size } => {
                halt_count = 0;
                let data = if serial.handles_port(port) {
                    let val = serial.io_read(port, size);
                    // Check if reading IIR or other operation triggered an interrupt.
                    if serial.has_interrupt() {
                        pic.raise_irq(4);
                    }
                    val
                } else if pic.handles_port(port) {
                    pic.read_port(port) as u32
                } else if pit.handles_port(port) {
                    pit.read_port(port) as u32
                } else if port == 0x71 {
                    cmos_read(cmos_addr) as u32
                } else if (0xCF8..=0xCFF).contains(&port) {
                    0xFFFF_FFFF // PCI config: no devices.
                } else if port == 0x61 {
                    0x20 // System control port B: timer 2 output high.
                } else if port == 0x92 {
                    0x02 // System control port A: A20 enabled.
                } else {
                    0xFF // Default: no device.
                };
                vcpu.complete_io_in(data, size).expect("complete io in");
            }
            VcpuExit::MmioRead { address, size } => {
                halt_count = 0;
                let blk_offset = address.wrapping_sub(VIRTIO_MMIO_BASE);
                let vsock_offset = address.wrapping_sub(VIRTIO_VSOCK_MMIO_BASE);
                let p9_offset = address.wrapping_sub(VIRTIO_9P_MMIO_BASE);
                let data = if blk_offset < VIRTIO_MMIO_SIZE {
                    if let Some(ref dev) = virtio_blk_dev {
                        dev.read(blk_offset, size) as u64
                    } else {
                        0
                    }
                } else if vsock_offset < VIRTIO_MMIO_SIZE {
                    virtio_vsock_dev.read(vsock_offset, size) as u64
                } else if p9_offset < VIRTIO_MMIO_SIZE {
                    if let Some(ref dev) = virtio_9p_dev {
                        dev.read(p9_offset, size) as u64
                    } else {
                        0
                    }
                } else {
                    0
                };
                vcpu.complete_mmio_read(data).expect("complete mmio read");
            }
            VcpuExit::MmioWrite {
                address,
                size,
                data,
            } => {
                halt_count = 0;
                let blk_offset = address.wrapping_sub(VIRTIO_MMIO_BASE);
                let vsock_offset = address.wrapping_sub(VIRTIO_VSOCK_MMIO_BASE);
                let p9_offset = address.wrapping_sub(VIRTIO_9P_MMIO_BASE);
                let mem_adapter = GuestMemoryAdapter(&guest_mem);
                if blk_offset < VIRTIO_MMIO_SIZE {
                    if let Some(ref mut dev) = virtio_blk_dev {
                        let raise_irq = dev.write(blk_offset, data as u32, size, &mem_adapter);
                        if raise_irq {
                            pic.raise_irq(VIRTIO_BLK_IRQ);
                        }
                    }
                } else if vsock_offset < VIRTIO_MMIO_SIZE {
                    let raise_irq =
                        virtio_vsock_dev.write(vsock_offset, data as u32, size, &mem_adapter);
                    if raise_irq {
                        pic.raise_irq(VIRTIO_VSOCK_IRQ);
                    }
                } else if p9_offset < VIRTIO_MMIO_SIZE {
                    if let Some(ref mut dev) = virtio_9p_dev {
                        let raise_irq = dev.write(p9_offset, data as u32, size, &mem_adapter);
                        if raise_irq {
                            pic.raise_irq(VIRTIO_9P_IRQ);
                        }
                    }
                }
                vcpu.skip_instruction().expect("skip instruction");
            }
            VcpuExit::InterruptWindow => {
                // Guest enabled interrupts. Inject on next loop iteration.
                window_requested = false;
            }
            VcpuExit::Halt => {
                halt_count += 1;
                if halt_count > max_halts {
                    eprintln!();
                    eprintln!(
                        "[HALT] vCPU halted {} times consecutively after {} exits",
                        halt_count, exit_count
                    );
                    break;
                }
                // Guest is waiting for an interrupt.
                // Sleep briefly to let wall clock advance, then tick PIT.
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            VcpuExit::Shutdown => {
                eprintln!();
                eprintln!("[SHUTDOWN] after {} exits", exit_count);
                break;
            }
            VcpuExit::Cancelled => {
                // Timer thread cancelled the vCPU for interrupt delivery.
                // Continue the loop — PIT will be ticked and interrupts injected.
            }
            VcpuExit::Unknown(reason) => {
                eprintln!();
                eprintln!(
                    "[UNKNOWN EXIT] reason={} after {} exits",
                    reason, exit_count
                );
                if let Ok(regs) = vcpu.get_registers() {
                    eprintln!(
                        "  RIP=0x{:X}  RSP=0x{:X}  RFLAGS=0x{:X}",
                        regs.rip, regs.rsp, regs.rflags
                    );
                }
                break;
            }
        }

        if exit_count >= max_exits {
            eprintln!();
            eprintln!("[LIMIT] reached {} exit limit", max_exits);
            break;
        }
    }

    // Stop the timer thread.
    timer_running.store(false, Ordering::Relaxed);
    let _ = timer_thread.join();

    let elapsed_s = boot_start.elapsed().as_secs_f64();
    eprintln!("--- Done ({} exits in {:.1}s) ---", exit_count, elapsed_s);
}

#[cfg(not(target_os = "windows"))]
fn main() {
    eprintln!("This example requires Windows with WHPX enabled.");
    eprintln!("Usage: cargo run --example boot_kernel -- <path-to-vmlinuz> [ram_mib] [disk_path]");
}
