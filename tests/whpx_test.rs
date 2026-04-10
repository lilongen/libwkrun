//! WHPX integration tests — require real WHPX hardware.
//!
//! Run with: `cargo test --features whpx-tests`
//! Only runs on Windows with Hyper-V / WHPX enabled.

#![cfg(all(target_os = "windows", feature = "whpx-tests"))]

use wkrun::boot::loader::parse_bzimage;
use wkrun::boot::params::HDRS_MAGIC;
use wkrun::vmm::types::{DescriptorTable, SegmentRegister, SpecialRegisters};
use wkrun::vmm::whpx::{WhpxPartition, WhpxVcpu};

/// Helper: allocate host memory via VirtualAlloc.
unsafe fn alloc_host_mem(size: u64) -> *mut u8 {
    use windows_sys::Win32::System::Memory::{
        VirtualAlloc, MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE,
    };
    let ptr = VirtualAlloc(
        std::ptr::null(),
        size as usize,
        MEM_COMMIT | MEM_RESERVE,
        PAGE_READWRITE,
    );
    assert!(!ptr.is_null(), "VirtualAlloc failed");
    ptr as *mut u8
}

/// Helper: free host memory.
unsafe fn free_host_mem(ptr: *mut u8) {
    use windows_sys::Win32::System::Memory::{VirtualFree, MEM_RELEASE};
    VirtualFree(ptr as *mut std::ffi::c_void, 0, MEM_RELEASE);
}

/// Helper: create a setup partition with 1 vCPU.
fn setup_partition() -> WhpxPartition {
    let partition = WhpxPartition::new().expect("failed to create partition");
    partition
        .set_processor_count(1)
        .expect("set processor count");
    partition.setup().expect("setup partition");
    partition
}

/// Helper: build a real-mode segment register.
/// In real mode, base = selector << 4, limit = 0xFFFF, access = 0x93 (present, writable data).
fn real_mode_data_segment(selector: u16) -> SegmentRegister {
    SegmentRegister {
        base: (selector as u64) << 4,
        limit: 0xFFFF,
        selector,
        access_rights: 0x93, // Present, DPL=0, Type=writable data
    }
}

/// Helper: build real-mode CS segment.
/// CS needs execute access: 0x9B (present, readable code).
fn real_mode_code_segment(selector: u16) -> SegmentRegister {
    SegmentRegister {
        base: (selector as u64) << 4,
        limit: 0xFFFF,
        selector,
        access_rights: 0x9B, // Present, DPL=0, Type=readable code
    }
}

/// Configure vCPU for 16-bit real mode execution.
fn configure_real_mode(vcpu: &WhpxVcpu, code_addr: u64) {
    // CS:IP = 0x0000:code_addr (CS base=0, IP=code_addr)
    let cs = real_mode_code_segment(0);
    let ds = real_mode_data_segment(0);

    let sregs = SpecialRegisters {
        cs,
        ds,
        es: ds,
        fs: ds,
        gs: ds,
        ss: real_mode_data_segment(0),
        tr: SegmentRegister {
            base: 0,
            limit: 0xFFFF,
            selector: 0,
            access_rights: 0x8B, // TSS
        },
        ldt: SegmentRegister {
            base: 0,
            limit: 0xFFFF,
            selector: 0,
            access_rights: 0x82, // LDT
        },
        gdt: DescriptorTable {
            base: 0,
            limit: 0xFFFF,
        },
        idt: DescriptorTable {
            base: 0,
            limit: 0xFFFF,
        },
        cr0: 0x10, // ET bit (x87 present), PE=0 (real mode)
        cr2: 0,
        cr3: 0,
        cr4: 0,
        efer: 0,
    };
    vcpu.set_special_registers(&sregs)
        .expect("set special regs for real mode");

    let mut regs = vcpu.get_registers().expect("get regs");
    regs.rip = code_addr;
    regs.rflags = 0x2; // Reserved bit 1
    regs.rsp = 0xFFF0; // Stack near top of first 64KB
    vcpu.set_registers(&regs).expect("set regs");
}

// ============================================================================
// Partition lifecycle tests
// ============================================================================

#[test]
fn test_whpx_is_available() {
    let available = WhpxPartition::is_available().expect("failed to query WHPX capability");
    assert!(available, "WHPX should be available on this test machine");
}

#[test]
fn test_create_partition() {
    let partition = WhpxPartition::new().expect("failed to create partition");
    assert_ne!(partition.handle(), 0, "partition handle should be non-zero");
}

#[test]
fn test_partition_setup() {
    let partition = WhpxPartition::new().expect("failed to create partition");
    partition
        .set_processor_count(1)
        .expect("failed to set processor count");
    partition.setup().expect("failed to setup partition");
}

#[test]
fn test_partition_with_apic() {
    let partition = WhpxPartition::new().expect("failed to create partition");
    partition
        .set_processor_count(1)
        .expect("failed to set processor count");
    partition
        .set_local_apic_emulation(true)
        .expect("failed to enable APIC emulation");
    partition.setup().expect("failed to setup partition");
}

// ============================================================================
// Memory mapping tests
// ============================================================================

#[test]
fn test_map_memory() {
    let partition = setup_partition();

    let size: u64 = 4 * 1024 * 1024;
    let host_mem = unsafe { alloc_host_mem(size) };

    unsafe {
        partition
            .map_gpa_range(host_mem, 0, size, 0x7)
            .expect("failed to map GPA range");
    }

    partition.unmap_gpa_range(0, size).expect("failed to unmap");
    unsafe { free_host_mem(host_mem) };
}

// ============================================================================
// vCPU tests
// ============================================================================

#[test]
fn test_create_vcpu() {
    let partition = setup_partition();
    let vcpu = WhpxVcpu::new(&partition, 0).expect("failed to create vCPU");
    assert_eq!(vcpu.index(), 0);
}

#[test]
fn test_vcpu_get_registers_raw() {
    // Minimal test using raw WHPX API to isolate the crash.
    use std::mem;
    use windows_sys::Win32::System::Hypervisor::*;

    unsafe {
        let mut handle: WHV_PARTITION_HANDLE = 0;
        let hr = WHvCreatePartition(&mut handle);
        assert!(hr >= 0, "WHvCreatePartition failed: 0x{:08X}", hr as u32);

        let prop = WHV_PARTITION_PROPERTY { ProcessorCount: 1 };
        let hr = WHvSetPartitionProperty(
            handle,
            WHvPartitionPropertyCodeProcessorCount,
            &prop as *const _ as *const std::ffi::c_void,
            mem::size_of::<WHV_PARTITION_PROPERTY>() as u32,
        );
        assert!(hr >= 0, "SetProcessorCount failed: 0x{:08X}", hr as u32);

        let hr = WHvSetupPartition(handle);
        assert!(hr >= 0, "WHvSetupPartition failed: 0x{:08X}", hr as u32);

        let hr = WHvCreateVirtualProcessor(handle, 0, 0);
        assert!(
            hr >= 0,
            "WHvCreateVirtualProcessor failed: 0x{:08X}",
            hr as u32
        );

        let names = [WHvX64RegisterRip];
        let mut values: [WHV_REGISTER_VALUE; 1] = [mem::zeroed(); 1];
        let hr = WHvGetVirtualProcessorRegisters(handle, 0, names.as_ptr(), 1, values.as_mut_ptr());
        assert!(
            hr >= 0,
            "WHvGetVirtualProcessorRegisters failed: 0x{:08X}",
            hr as u32
        );
        assert_eq!(values[0].Reg64, 0xFFF0, "RIP should be reset vector");

        WHvDeleteVirtualProcessor(handle, 0);
        WHvDeletePartition(handle);
    }
}

#[test]
fn test_vcpu_get_registers_wrapper() {
    let partition = setup_partition();
    let vcpu = WhpxVcpu::new(&partition, 0).expect("failed to create vCPU");

    // Read all 18 GP registers via the wrapper (uses heap allocation internally).
    let regs = vcpu.get_registers().expect("get_registers should succeed");

    // Fresh vCPU should have reset-vector RIP and reserved RFLAGS bit.
    assert_eq!(regs.rip, 0xFFF0, "RIP should be reset vector");
    assert_ne!(regs.rflags, 0, "RFLAGS should have at least reserved bit 1");
}

#[test]
fn test_vcpu_set_and_get_registers() {
    let partition = setup_partition();
    let vcpu = WhpxVcpu::new(&partition, 0).expect("failed to create vCPU");

    let mut regs = vcpu.get_registers().expect("get regs");
    regs.rax = 0xDEAD_BEEF;
    regs.rbx = 0xCAFE_BABE;
    regs.rcx = 42;
    vcpu.set_registers(&regs).expect("set regs");

    let regs2 = vcpu.get_registers().expect("get regs again");
    assert_eq!(regs2.rax, 0xDEAD_BEEF);
    assert_eq!(regs2.rbx, 0xCAFE_BABE);
    assert_eq!(regs2.rcx, 42);
}

#[test]
fn test_vcpu_get_special_registers() {
    let partition = setup_partition();
    let vcpu = WhpxVcpu::new(&partition, 0).expect("failed to create vCPU");
    let sregs = vcpu
        .get_special_registers()
        .expect("failed to get special registers");
    // Just verify we can read without error.
    let _ = sregs.cr0;
    let _ = sregs.efer;
}

#[test]
fn test_vcpu_set_special_registers() {
    let partition = setup_partition();
    let vcpu = WhpxVcpu::new(&partition, 0).expect("failed to create vCPU");

    let mut sregs = vcpu.get_special_registers().expect("get sregs");
    let test_cr3 = 0x9000_u64;
    sregs.cr3 = test_cr3;
    vcpu.set_special_registers(&sregs)
        .expect("set special regs");

    let sregs2 = vcpu.get_special_registers().expect("get sregs again");
    assert_eq!(sregs2.cr3, test_cr3);
}

// ============================================================================
// vCPU run test — execute HLT instruction in real mode
// ============================================================================

#[test]
fn test_vcpu_run_hlt() {
    use wkrun::vmm::types::VcpuExit;

    let partition = setup_partition();

    // Allocate and map 4MB of guest memory at GPA 0.
    let mem_size: u64 = 4 * 1024 * 1024;
    let host_mem = unsafe { alloc_host_mem(mem_size) };

    unsafe {
        partition
            .map_gpa_range(host_mem, 0, mem_size, 0x7)
            .expect("map memory");
    }

    // Write HLT instruction at 0x1000.
    let code_offset = 0x1000_u64;
    unsafe {
        *(host_mem.add(code_offset as usize)) = 0xF4; // HLT
    }

    let vcpu = WhpxVcpu::new(&partition, 0).expect("create vCPU");
    configure_real_mode(&vcpu, code_offset);

    let exit = vcpu.run().expect("run vCPU");
    assert!(
        matches!(exit, VcpuExit::Halt),
        "expected Halt exit, got {:?}",
        exit
    );

    drop(vcpu);
    partition
        .unmap_gpa_range(0, mem_size)
        .expect("unmap memory");
    unsafe { free_host_mem(host_mem) };
}

// ============================================================================
// vCPU run test — I/O port write in real mode
// ============================================================================

#[test]
fn test_vcpu_run_io_out() {
    use wkrun::vmm::types::VcpuExit;

    let partition = setup_partition();

    let mem_size: u64 = 4 * 1024 * 1024;
    let host_mem = unsafe { alloc_host_mem(mem_size) };

    unsafe {
        partition
            .map_gpa_range(host_mem, 0, mem_size, 0x7)
            .expect("map memory");
    }

    // Write code at 0x1000:
    //   MOV AL, 0x41       ; 'A'
    //   MOV DX, 0x03F8     ; COM1 port
    //   OUT DX, AL          ; write to I/O port
    //   HLT
    let code_offset = 0x1000_u64;
    let code: &[u8] = &[
        0xB0, 0x41, // MOV AL, 0x41
        0xBA, 0xF8, 0x03, // MOV DX, 0x03F8
        0xEE, // OUT DX, AL
        0xF4, // HLT
    ];
    unsafe {
        std::ptr::copy_nonoverlapping(
            code.as_ptr(),
            host_mem.add(code_offset as usize),
            code.len(),
        );
    }

    let vcpu = WhpxVcpu::new(&partition, 0).expect("create vCPU");
    configure_real_mode(&vcpu, code_offset);

    let exit = vcpu.run().expect("run vCPU");
    match exit {
        VcpuExit::IoOut { port, size, data } => {
            assert_eq!(port, 0x3F8, "expected port 0x3F8 (COM1)");
            assert_eq!(size, 1, "expected 1-byte I/O");
            assert_eq!(data & 0xFF, 0x41, "expected 'A' (0x41)");
        }
        other => panic!("expected IoOut exit, got {:?}", other),
    }

    drop(vcpu);
    partition.unmap_gpa_range(0, mem_size).expect("unmap");
    unsafe { free_host_mem(host_mem) };
}

// ============================================================================
// I/O completion tests — skip_instruction + complete_io_in
// ============================================================================

/// Test the vCPU I/O completion flow: OUT → skip, IN → inject data, then HLT.
///
/// Code sequence:
///   MOV AL, 0x41      ; load 'A' into AL
///   MOV DX, 0x03F8    ; COM1 port
///   OUT DX, AL        ; write 'A' to port → IoOut exit
///   IN AL, DX         ; read from port → IoIn exit (inject 0x42 = 'B')
///   HLT               ; → Halt exit
///
/// Verifies: skip_instruction advances past OUT, complete_io_in injects data
/// into AL and advances past IN, final RAX lower byte = 0x42.
#[test]
fn test_skip_instruction_and_complete_io_in() {
    use wkrun::vmm::types::VcpuExit;

    let partition = setup_partition();

    let mem_size: u64 = 4 * 1024 * 1024;
    let host_mem = unsafe { alloc_host_mem(mem_size) };
    unsafe {
        partition
            .map_gpa_range(host_mem, 0, mem_size, 0x7)
            .expect("map memory");
    }

    // Code: MOV AL,0x41 / MOV DX,0x03F8 / OUT DX,AL / IN AL,DX / HLT
    let code_offset = 0x1000_u64;
    let code: &[u8] = &[
        0xB0, 0x41, // MOV AL, 0x41
        0xBA, 0xF8, 0x03, // MOV DX, 0x03F8
        0xEE, // OUT DX, AL  (1 byte instruction)
        0xEC, // IN AL, DX   (1 byte instruction)
        0xF4, // HLT
    ];
    unsafe {
        std::ptr::copy_nonoverlapping(
            code.as_ptr(),
            host_mem.add(code_offset as usize),
            code.len(),
        );
    }

    let vcpu = WhpxVcpu::new(&partition, 0).expect("create vCPU");
    configure_real_mode(&vcpu, code_offset);

    // Step 1: Run until OUT DX, AL → IoOut exit.
    let exit = vcpu.run().expect("run vCPU (OUT)");
    match exit {
        VcpuExit::IoOut { port, size, data } => {
            assert_eq!(port, 0x3F8);
            assert_eq!(size, 1);
            assert_eq!(data & 0xFF, 0x41, "expected 'A'");
        }
        other => panic!("expected IoOut, got {:?}", other),
    }

    // The OUT instruction (0xEE) is at offset 0x1005, and is 1 byte.
    let regs_at_out = vcpu.get_registers().expect("get regs at OUT");
    assert_eq!(
        regs_at_out.rip, 0x1005,
        "RIP should point to OUT instruction at 0x1005"
    );

    // Advance past the OUT instruction.
    vcpu.skip_instruction().expect("skip OUT");

    // Verify RIP was advanced to the IN instruction.
    let regs_after_skip = vcpu.get_registers().expect("get regs after skip");
    assert_eq!(
        regs_after_skip.rip, 0x1006,
        "RIP should point to IN instruction at 0x1006 after skip"
    );

    // Step 2: Run until IN AL, DX → IoIn exit.
    let exit = vcpu.run().expect("run vCPU (IN)");
    match exit {
        VcpuExit::IoIn { port, size } => {
            assert_eq!(port, 0x3F8);
            assert_eq!(size, 1);
        }
        other => panic!("expected IoIn, got {:?}", other),
    }

    // Inject 0x42 ('B') into AL and advance past IN.
    vcpu.complete_io_in(0x42, 1).expect("complete IN");

    // Step 3: Run until HLT.
    let exit = vcpu.run().expect("run vCPU (HLT)");
    assert!(
        matches!(exit, VcpuExit::Halt),
        "expected Halt, got {:?}",
        exit
    );

    // Verify RAX lower byte is 0x42 (the injected data).
    let regs = vcpu.get_registers().expect("get regs after HLT");
    assert_eq!(
        regs.rax & 0xFF,
        0x42,
        "AL should be 0x42 after IN injection"
    );

    drop(vcpu);
    partition.unmap_gpa_range(0, mem_size).expect("unmap");
    unsafe { free_host_mem(host_mem) };
}

// ============================================================================
// Kernel loader integration test — load_kernel + vCPU boot
// ============================================================================

/// Build a synthetic bzImage with a tiny kernel payload.
/// The "kernel" is placed at the standard offset after the setup header.
fn make_synthetic_bzimage(setup_sects: u8, kernel_code: &[u8]) -> Vec<u8> {
    let real_mode_size = (setup_sects as usize + 1) * 512;
    let mut image = vec![0u8; real_mode_size + kernel_code.len()];
    image[0x1F1] = setup_sects;
    image[0x202..0x206].copy_from_slice(&HDRS_MAGIC.to_le_bytes());
    image[0x206..0x208].copy_from_slice(&0x020Fu16.to_le_bytes()); // protocol 2.15
    image[0x211] = 0x01; // LOADED_HIGH
    image[real_mode_size..].copy_from_slice(kernel_code);
    image
}

#[test]
fn test_load_kernel_and_boot_to_hlt() {
    use wkrun::boot::loader::load_kernel;
    use wkrun::vmm::memory::GuestMemory;
    use wkrun::vmm::types::VcpuExit;

    // Create a synthetic bzImage with HLT at the 64-bit entry point.
    // The 64-bit entry (startup_64) is at offset 0x200 from the kernel start.
    let mut kernel_code = vec![0x00u8; 0x200]; // padding before startup_64
    kernel_code.push(0xF4); // HLT at offset 0x200
    let bzimage = make_synthetic_bzimage(4, &kernel_code);

    // Verify the image parses correctly.
    let header = parse_bzimage(&bzimage).expect("parse bzImage");
    assert_eq!(header.kernel_size, 0x201);

    // Create partition with 1 vCPU (no APIC — avoids crash on our Win10 hardware).
    let partition = setup_partition();

    // Allocate 256 MB of guest memory.
    let guest_mem = GuestMemory::new(256).expect("allocate 256 MB");
    guest_mem
        .map_to_partition(&partition)
        .expect("map guest memory");

    // Load the kernel into guest memory and get boot registers.
    let (regs, sregs) = load_kernel(&guest_mem, &bzimage, "console=ttyS0", 256)
        .expect("load_kernel should succeed");

    // Verify registers are configured for 64-bit long mode.
    assert_eq!(regs.rip, 0x100200, "RIP should be 64-bit kernel entry");
    assert_ne!(sregs.efer & (1 << 8), 0, "LME should be set");
    assert_ne!(sregs.efer & (1 << 10), 0, "LMA should be set");
    assert_ne!(sregs.cr0 & (1 << 31), 0, "PG should be set");

    // Create vCPU, set registers, and run.
    let vcpu = WhpxVcpu::new(&partition, 0).expect("create vCPU");
    vcpu.set_registers(&regs).expect("set registers");
    vcpu.set_special_registers(&sregs)
        .expect("set special registers");

    let exit = vcpu.run().expect("run vCPU");
    assert!(
        matches!(exit, VcpuExit::Halt),
        "expected Halt exit from 64-bit HLT, got {:?}",
        exit
    );
}

#[test]
fn test_load_kernel_writes_cmdline() {
    use wkrun::vmm::memory::{GuestMemory, CMDLINE_START};

    let kernel_code = vec![0xF4]; // HLT
    let bzimage = make_synthetic_bzimage(4, &kernel_code);

    let partition = setup_partition();
    let guest_mem = GuestMemory::new(256).expect("allocate 256 MB");
    guest_mem
        .map_to_partition(&partition)
        .expect("map guest memory");

    let cmdline = "console=ttyS0 root=/dev/vda";
    let _ =
        wkrun::boot::loader::load_kernel(&guest_mem, &bzimage, cmdline, 256).expect("load_kernel");

    // Read back the command line from guest memory.
    let mut buf = vec![0u8; cmdline.len() + 1]; // +1 for null terminator
    guest_mem
        .read_at_addr(CMDLINE_START, &mut buf)
        .expect("read cmdline");
    assert_eq!(&buf[..cmdline.len()], cmdline.as_bytes());
    assert_eq!(buf[cmdline.len()], 0, "cmdline should be null-terminated");
}

#[test]
fn test_load_kernel_writes_boot_params() {
    use wkrun::boot::params::{BOOT_MAGIC, HDRS_MAGIC};
    use wkrun::vmm::memory::{GuestMemory, ZERO_PAGE_START};

    let kernel_code = vec![0xF4];
    let bzimage = make_synthetic_bzimage(4, &kernel_code);

    let partition = setup_partition();
    let guest_mem = GuestMemory::new(256).expect("allocate 256 MB");
    guest_mem
        .map_to_partition(&partition)
        .expect("map guest memory");

    let _ = wkrun::boot::loader::load_kernel(&guest_mem, &bzimage, "console=ttyS0", 256)
        .expect("load_kernel");

    // Read boot_params (zero page) from guest memory.
    let mut zero_page = vec![0u8; 4096];
    guest_mem
        .read_at_addr(ZERO_PAGE_START, &mut zero_page)
        .expect("read zero page");

    // Verify boot flag.
    let boot_flag = u16::from_le_bytes([zero_page[0x1FE], zero_page[0x1FF]]);
    assert_eq!(boot_flag, BOOT_MAGIC, "boot flag should be 0xAA55");

    // Verify header magic.
    let magic = u32::from_le_bytes(zero_page[0x202..0x206].try_into().unwrap());
    assert_eq!(magic, HDRS_MAGIC, "header magic should be HdrS");

    // Verify E820 map has entries.
    let e820_count = zero_page[0x1E8];
    assert!(
        e820_count >= 2,
        "should have at least 2 E820 entries, got {}",
        e820_count
    );
}
