//! Debug test to identify the vCPU register access crash.
//!
//! This example tests various partition configurations to find which
//! setup is required before WHvGetVirtualProcessorRegisters works.
//!
//! Run on Win10 with: cargo run --example debug_registers

#[cfg(target_os = "windows")]
fn main() {
    use std::mem;
    use std::ptr;
    use windows_sys::Win32::System::Hypervisor::*;

    fn check(name: &str, hr: i32) {
        if hr < 0 {
            eprintln!("  FAILED: {} returned HRESULT 0x{:08X}", name, hr as u32);
            std::process::exit(1);
        }
        eprintln!("  OK: {}", name);
    }

    // Print sizes for diagnostic purposes.
    eprintln!("=== Type sizes ===");
    eprintln!(
        "  WHV_REGISTER_VALUE: {} bytes",
        mem::size_of::<WHV_REGISTER_VALUE>()
    );
    eprintln!(
        "  WHV_REGISTER_NAME: {} bytes",
        mem::size_of::<WHV_REGISTER_NAME>()
    );
    eprintln!(
        "  WHV_RUN_VP_EXIT_CONTEXT: {} bytes",
        mem::size_of::<WHV_RUN_VP_EXIT_CONTEXT>()
    );
    eprintln!(
        "  WHV_PARTITION_HANDLE: {} bytes",
        mem::size_of::<WHV_PARTITION_HANDLE>()
    );
    eprintln!();

    // === Test 1: Minimal partition (just processor count) ===
    eprintln!("=== Test 1: Minimal partition ===");
    unsafe {
        let mut handle: WHV_PARTITION_HANDLE = 0;
        check("WHvCreatePartition", WHvCreatePartition(&mut handle));

        let prop = WHV_PARTITION_PROPERTY { ProcessorCount: 1 };
        check(
            "SetProcessorCount",
            WHvSetPartitionProperty(
                handle,
                WHvPartitionPropertyCodeProcessorCount,
                &prop as *const _ as *const std::ffi::c_void,
                mem::size_of::<WHV_PARTITION_PROPERTY>() as u32,
            ),
        );

        check("WHvSetupPartition", WHvSetupPartition(handle));

        check(
            "WHvCreateVirtualProcessor",
            WHvCreateVirtualProcessor(handle, 0, 0),
        );

        // Try reading just ONE register (RIP).
        eprintln!("  Attempting to read RIP...");
        let names = [WHvX64RegisterRip];
        let mut values: [WHV_REGISTER_VALUE; 1] = [mem::zeroed(); 1];
        let hr = WHvGetVirtualProcessorRegisters(handle, 0, names.as_ptr(), 1, values.as_mut_ptr());
        if hr < 0 {
            eprintln!(
                "  FAILED: WHvGetVirtualProcessorRegisters(RIP) HRESULT 0x{:08X}",
                hr as u32
            );
        } else {
            eprintln!("  OK: RIP = 0x{:016X}", values[0].Reg64);
        }

        // Clean up.
        WHvDeleteVirtualProcessor(handle, 0);
        WHvDeletePartition(handle);
    }
    eprintln!();

    // === Test 2: Partition with APIC emulation ===
    eprintln!("=== Test 2: Partition with APIC emulation ===");
    unsafe {
        let mut handle: WHV_PARTITION_HANDLE = 0;
        check("WHvCreatePartition", WHvCreatePartition(&mut handle));

        let prop = WHV_PARTITION_PROPERTY { ProcessorCount: 1 };
        check(
            "SetProcessorCount",
            WHvSetPartitionProperty(
                handle,
                WHvPartitionPropertyCodeProcessorCount,
                &prop as *const _ as *const std::ffi::c_void,
                mem::size_of::<WHV_PARTITION_PROPERTY>() as u32,
            ),
        );

        let prop_apic = WHV_PARTITION_PROPERTY {
            LocalApicEmulationMode: WHvX64LocalApicEmulationModeXApic,
        };
        check(
            "SetApicMode",
            WHvSetPartitionProperty(
                handle,
                WHvPartitionPropertyCodeLocalApicEmulationMode,
                &prop_apic as *const _ as *const std::ffi::c_void,
                mem::size_of::<WHV_PARTITION_PROPERTY>() as u32,
            ),
        );

        check("WHvSetupPartition", WHvSetupPartition(handle));
        check(
            "WHvCreateVirtualProcessor",
            WHvCreateVirtualProcessor(handle, 0, 0),
        );

        // Try reading RIP.
        eprintln!("  Attempting to read RIP...");
        let names = [WHvX64RegisterRip];
        let mut values: [WHV_REGISTER_VALUE; 1] = [mem::zeroed(); 1];
        let hr = WHvGetVirtualProcessorRegisters(handle, 0, names.as_ptr(), 1, values.as_mut_ptr());
        if hr < 0 {
            eprintln!(
                "  FAILED: WHvGetVirtualProcessorRegisters(RIP) HRESULT 0x{:08X}",
                hr as u32
            );
        } else {
            eprintln!("  OK: RIP = 0x{:016X}", values[0].Reg64);
        }

        // Try reading all 18 GP registers.
        eprintln!("  Attempting to read all 18 GP registers...");
        let names = [
            WHvX64RegisterRax,
            WHvX64RegisterRbx,
            WHvX64RegisterRcx,
            WHvX64RegisterRdx,
            WHvX64RegisterRsi,
            WHvX64RegisterRdi,
            WHvX64RegisterRsp,
            WHvX64RegisterRbp,
            WHvX64RegisterR8,
            WHvX64RegisterR9,
            WHvX64RegisterR10,
            WHvX64RegisterR11,
            WHvX64RegisterR12,
            WHvX64RegisterR13,
            WHvX64RegisterR14,
            WHvX64RegisterR15,
            WHvX64RegisterRip,
            WHvX64RegisterRflags,
        ];
        let mut values: [WHV_REGISTER_VALUE; 18] = [mem::zeroed(); 18];
        let hr =
            WHvGetVirtualProcessorRegisters(handle, 0, names.as_ptr(), 18, values.as_mut_ptr());
        if hr < 0 {
            eprintln!(
                "  FAILED: WHvGetVirtualProcessorRegisters(18 regs) HRESULT 0x{:08X}",
                hr as u32
            );
        } else {
            eprintln!("  OK: read 18 registers successfully");
            eprintln!("  RAX = 0x{:016X}", values[0].Reg64);
            eprintln!("  RFLAGS = 0x{:016X}", values[17].Reg64);
        }

        // Try reading segment + control registers.
        eprintln!("  Attempting to read special registers...");
        let names = [
            WHvX64RegisterCs,
            WHvX64RegisterDs,
            WHvX64RegisterEs,
            WHvX64RegisterFs,
            WHvX64RegisterGs,
            WHvX64RegisterSs,
            WHvX64RegisterTr,
            WHvX64RegisterLdtr,
            WHvX64RegisterGdtr,
            WHvX64RegisterIdtr,
            WHvX64RegisterCr0,
            WHvX64RegisterCr2,
            WHvX64RegisterCr3,
            WHvX64RegisterCr4,
            WHvX64RegisterEfer,
        ];
        let mut values: [WHV_REGISTER_VALUE; 15] = [mem::zeroed(); 15];
        let hr =
            WHvGetVirtualProcessorRegisters(handle, 0, names.as_ptr(), 15, values.as_mut_ptr());
        if hr < 0 {
            eprintln!(
                "  FAILED: WHvGetVirtualProcessorRegisters(special) HRESULT 0x{:08X}",
                hr as u32
            );
        } else {
            eprintln!("  OK: read 15 special registers");
            let cs = &values[0].Segment;
            eprintln!(
                "  CS.Base = 0x{:016X}, CS.Selector = 0x{:04X}",
                cs.Base, cs.Selector
            );
            eprintln!("  CR0 = 0x{:016X}", values[10].Reg64);
        }

        WHvDeleteVirtualProcessor(handle, 0);
        WHvDeletePartition(handle);
    }
    eprintln!();

    // === Test 3: With memory mapped ===
    eprintln!("=== Test 3: Partition with APIC + memory ===");
    unsafe {
        use windows_sys::Win32::System::Memory::{
            VirtualAlloc, VirtualFree, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
        };

        let mut handle: WHV_PARTITION_HANDLE = 0;
        check("WHvCreatePartition", WHvCreatePartition(&mut handle));

        let prop = WHV_PARTITION_PROPERTY { ProcessorCount: 1 };
        check(
            "SetProcessorCount",
            WHvSetPartitionProperty(
                handle,
                WHvPartitionPropertyCodeProcessorCount,
                &prop as *const _ as *const std::ffi::c_void,
                mem::size_of::<WHV_PARTITION_PROPERTY>() as u32,
            ),
        );

        let prop_apic = WHV_PARTITION_PROPERTY {
            LocalApicEmulationMode: WHvX64LocalApicEmulationModeXApic,
        };
        check(
            "SetApicMode",
            WHvSetPartitionProperty(
                handle,
                WHvPartitionPropertyCodeLocalApicEmulationMode,
                &prop_apic as *const _ as *const std::ffi::c_void,
                mem::size_of::<WHV_PARTITION_PROPERTY>() as u32,
            ),
        );

        check("WHvSetupPartition", WHvSetupPartition(handle));

        // Map 4MB memory at GPA 0.
        let mem_size: u64 = 4 * 1024 * 1024;
        let host_mem = VirtualAlloc(
            ptr::null(),
            mem_size as usize,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        );
        assert!(!host_mem.is_null());

        check(
            "WHvMapGpaRange",
            WHvMapGpaRange(
                handle, host_mem, 0, mem_size, 0x7, // R|W|X
            ),
        );

        check(
            "WHvCreateVirtualProcessor",
            WHvCreateVirtualProcessor(handle, 0, 0),
        );

        // Write HLT at 0x1000.
        let code_ptr = (host_mem as *mut u8).add(0x1000);
        *code_ptr = 0xF4;

        // Set up real-mode segments + RIP.
        eprintln!("  Setting real-mode registers...");
        let names = [
            WHvX64RegisterCs,
            WHvX64RegisterDs,
            WHvX64RegisterEs,
            WHvX64RegisterSs,
            WHvX64RegisterRip,
            WHvX64RegisterRflags,
            WHvX64RegisterRsp,
        ];
        let cs_seg = WHV_X64_SEGMENT_REGISTER {
            Base: 0,
            Limit: 0xFFFF,
            Selector: 0,
            Anonymous: WHV_X64_SEGMENT_REGISTER_0 { Attributes: 0x9B },
        };
        let ds_seg = WHV_X64_SEGMENT_REGISTER {
            Base: 0,
            Limit: 0xFFFF,
            Selector: 0,
            Anonymous: WHV_X64_SEGMENT_REGISTER_0 { Attributes: 0x93 },
        };
        let values = [
            WHV_REGISTER_VALUE { Segment: cs_seg },
            WHV_REGISTER_VALUE { Segment: ds_seg },
            WHV_REGISTER_VALUE { Segment: ds_seg },
            WHV_REGISTER_VALUE { Segment: ds_seg },
            WHV_REGISTER_VALUE { Reg64: 0x1000 },
            WHV_REGISTER_VALUE { Reg64: 0x2 },
            WHV_REGISTER_VALUE { Reg64: 0xFFF0 },
        ];
        let hr = WHvSetVirtualProcessorRegisters(
            handle,
            0,
            names.as_ptr(),
            names.len() as u32,
            values.as_ptr(),
        );
        if hr < 0 {
            eprintln!(
                "  FAILED: WHvSetVirtualProcessorRegisters HRESULT 0x{:08X}",
                hr as u32
            );
        } else {
            eprintln!("  OK: set real-mode registers");
        }

        // Run vCPU.
        eprintln!("  Running vCPU (expect HLT)...");
        let mut exit_ctx: WHV_RUN_VP_EXIT_CONTEXT = mem::zeroed();
        let hr = WHvRunVirtualProcessor(
            handle,
            0,
            &mut exit_ctx as *mut _ as *mut std::ffi::c_void,
            mem::size_of::<WHV_RUN_VP_EXIT_CONTEXT>() as u32,
        );
        if hr < 0 {
            eprintln!(
                "  FAILED: WHvRunVirtualProcessor HRESULT 0x{:08X}",
                hr as u32
            );
        } else {
            eprintln!("  OK: ExitReason = {}", exit_ctx.ExitReason);
            if exit_ctx.ExitReason == WHvRunVpExitReasonX64Halt {
                eprintln!("  Got HLT exit as expected!");
            }
        }

        WHvDeleteVirtualProcessor(handle, 0);
        WHvUnmapGpaRange(handle, 0, mem_size);
        WHvDeletePartition(handle);
        VirtualFree(host_mem, 0, MEM_RELEASE);
    }

    eprintln!();
    eprintln!("=== All tests complete ===");
}

#[cfg(not(target_os = "windows"))]
fn main() {
    eprintln!("This example requires Windows with WHPX enabled.");
}
