# WHPX Gotchas

Hard-won lessons from working with WHPX (Windows Hypervisor Platform) via the `windows-sys` 0.61 crate.

## Type System Surprises

### WHV_PARTITION_HANDLE is isize, not a pointer

```rust
// WRONG
let mut handle: *mut c_void = ptr::null_mut();
if handle.is_null() { /* error */ }

// RIGHT
let mut handle: WHV_PARTITION_HANDLE = 0;  // isize
if handle == 0 { /* error */ }
```

### WHV_UINT128 has nested unions

```rust
// WRONG — no direct Low64/High64 fields
let val = WHV_UINT128 { Low64: 0, High64: 0 };

// RIGHT — nested Anonymous struct
let val: WHV_UINT128 = unsafe { std::mem::zeroed() };
// Access: val.Anonymous.Low64, val.Anonymous.High64
```

### Bitfield unions have one level of Anonymous

For `WHV_X64_IO_PORT_ACCESS_INFO` and `WHV_MEMORY_ACCESS_INFO`:

```rust
// WRONG (assumes nested Anonymous)
info.Anonymous.Anonymous._bitfield

// RIGHT (single Anonymous level)
let bits = unsafe { info.Anonymous._bitfield };
let is_write = (bits & 1) != 0;
let access_size = ((bits >> 1) & 0x7) as u8;
```

### WHV_RUN_VP_EXIT_REASON constants are i32

```rust
// WRONG — match on constants triggers lowercase warnings
match reason {
    WHvRunVpExitReasonX64IoPortAccess => { ... }  // warning!
}

// RIGHT — use if/else chain
if reason == WHvRunVpExitReasonX64IoPortAccess {
    ...
} else if reason == WHvRunVpExitReasonMemoryAccess {
    ...
}
```

### WHV_X64_SEGMENT_REGISTER_0 uses Attributes field

```rust
// Access rights for segment registers
let seg = WHV_X64_SEGMENT_REGISTER {
    Base: 0,
    Limit: 0xFFFF_FFFF,
    Selector: 0x10,
    Anonymous: WHV_X64_SEGMENT_REGISTER_0 {
        Attributes: 0xC09B,  // code segment, 64-bit
    },
};
```

### WHV_X64_TABLE_REGISTER Pad is [u16; 3]

```rust
let table = WHV_X64_TABLE_REGISTER {
    Pad: [0u16; 3],  // not [u8; 6]
    Base: gdt_base,
    Limit: gdt_limit,
};
```

## Critical: Heap-Allocate Register Value Arrays

`WHV_REGISTER_VALUE` arrays **MUST** be heap-allocated (Vec), not stack-allocated. Stack arrays crash on some Win10 builds, likely due to a 16-byte alignment issue.

```rust
// WRONG — crashes on Win10
let mut values: [WHV_REGISTER_VALUE; 18] = unsafe { [std::mem::zeroed(); 18] };

// RIGHT — heap allocation
let mut values: Vec<WHV_REGISTER_VALUE> = vec![unsafe { std::mem::zeroed() }; 18];
```

## MMIO Exits Don't Provide Write Data

`WHvRunVpExitReasonMemoryAccess` gives instruction bytes but `data=0` for writes. You must decode the x86 instruction to extract the write value.

Linux MMIO uses predictable instruction patterns:
- `MOV [mem], reg` (0x89) for writel
- `MOV [mem], imm` (0xC7) for writel with immediate
- `MOV reg, [mem]` (0x8B) for readl

See `src/vmm/insn.rs` for the decoder implementation.

## APIC Emulation Crashes on Some Hardware

`WHvX64LocalApicEmulationModeXApic` causes `STATUS_ACCESS_VIOLATION` on register access on some Win10 hardware (e.g., MBP 2014). Partition creation succeeds but vCPU operations crash.

**Workaround**: Don't enable APIC emulation. Use PIC-only mode with kernel cmdline `noapic nolapic`.

## Timer Thread is Mandatory

Linux kernel enters CPU-bound phases during boot (BogoMIPS calibration, memory setup) with no I/O exits. Without a timer thread periodically calling `WHvCancelRunVirtualProcessor`, the PIT never fires and the kernel hangs after TSC calibration.

```rust
// Timer thread pattern
let canceller = vcpu.canceller();  // lightweight Send+Sync handle
let timer = std::thread::spawn(move || {
    while running.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(1));
        let _ = canceller.cancel();
    }
});
```

`WHvCancelRunVirtualProcessor` is documented as safe to call from any thread while the vCPU is running.

## Linux-Specific Boot Quirks

### PIC vector base is 0x30

Alpine Linux 6.12 kernel programs ICW2=0x30 for the master PIC (not 0x20 as commonly documented). The PIC emulation must accept whatever the kernel programs.

### Serial THRE interrupts required

Linux 8250 tty driver uses Transmit Holding Register Empty (THRE) interrupts (IRQ 4) for transmit. Without THRE interrupt support, userspace serial output truncates at 16 characters (FIFO size).

### insmod doesn't pass kernel cmdline parameters

`virtio_mmio.device=` parameter only works for built-in drivers, not modules loaded via insmod. Alpine `linux-lts` has `VIRTIO_MMIO=m` (module) which does NOT support cmdline device discovery. Always use Alpine `linux-virt` which has `VIRTIO_MMIO=y` + `CMDLINE_DEVICES=y` built-in.

## Environment Variable Gotcha on Win10

When setting environment variables via `cmd.exe`:

```batch
REM WRONG — trailing space becomes part of the value!
set CARGO_TARGET_DIR=D:\cargo-target && cargo test

REM RIGHT — no space before &&
set CARGO_TARGET_DIR=D:\cargo-target&&cargo test
```

## Process Lock on Executables

Windows locks `.exe` files while they're running. Always kill the old process before rebuilding:

```batch
taskkill /F /IM boot_kernel.exe
cargo build --example boot_kernel
```
