# CLAUDE.md

## Project Overview

**libwkrun** is a Windows-native VMM (Virtual Machine Monitor) library providing a libkrun-compatible C API backed by WHPX (Windows Hypervisor Platform). It enables BoxLite to run lightweight Linux VMs on Windows without WSL or Hyper-V Server.

- Crate name: `wkrun` (lib), package name: `libwkrun`
- Crate types: `cdylib` (for C FFI) + `rlib` (for Rust consumers)
- License: Apache-2.0

## Project Structure

```
src/
  lib.rs                      # Crate root: pub mod boot, devices, error, vmm
  error.rs                    # WkrunError enum + CApiResult (C FFI error codes)
  capi.rs                     # C API surface (libkrun-compatible, Windows-only)
  boot/
    mod.rs                    # pub mod loader, params, setup
    loader.rs                 # bzImage parser + kernel/initrd loader
    params.rs                 # Linux boot_params struct (zero-copy)
    setup.rs                  # 64-bit long mode setup (GDT, page tables, registers)
  devices/
    mod.rs                    # pub mod pic, pit, serial, virtio
    pic.rs                    # 8259 PIC (dual master/slave, ICW/OCW, auto-EOI)
    pit.rs                    # 8254 PIT (modes 0/2/3, wall-clock driven)
    serial.rs                 # 16550 UART (COM1, THRE interrupts, DLAB)
    virtio/
      mod.rs                  # pub mod queue, mmio, block, vsock, p9
      queue.rs                # Split virtqueue (descriptors, avail/used rings)
      mmio.rs                 # Virtio-MMIO transport (register file, status machine)
      block.rs                # Virtio-blk device (file-backed, read/write/flush)
      vsock/                  # Virtio-vsock (host TCP <-> guest AF_VSOCK bridge)
        mod.rs                # VirtioVsock device (CID, listen, poll, connection mgmt)
        packet.rs             # Vsock packet format parsing
        connection.rs         # TCP connection management, state machine
      p9/                     # Virtio-9p (filesystem sharing, 9P2000.L)
        mod.rs                # Virtio9p device (mount tag, config space)
        protocol.rs           # 9P2000.L wire format (16 message types)
        filesystem.rs         # P9Filesystem backend (FID table, path security)
  vmm/
    mod.rs                    # pub mod context, memory, types, vcpu, insn, whpx, cmdline, devices, runner
    context.rs                # VM context map (C API state management)
    memory.rs                 # GuestMemory (VirtualAlloc + WHPX mapping)
    types.rs                  # VcpuExit enum, StandardRegisters, SpecialRegisters
    vcpu.rs                   # IoHandler trait, VcpuRunConfig
    insn.rs                   # x86 MMIO instruction decoder (MOV/MOVZX)
    whpx.rs                   # WHPX backend (partition, vCPU, registers, MMIO decode)
    cmdline.rs                # Kernel command line builder
    devices.rs                # DeviceManager (I/O + MMIO dispatch)
    runner.rs                 # VmRunner (full VM boot orchestration, Windows-only)
examples/
  boot_kernel.rs              # Full boot demo: kernel + disk + initrd on WHPX
  debug_registers.rs          # WHPX register inspection utility
tests/
  smoke_test.rs               # Cross-platform unit-level smoke tests (16 tests)
  whpx_test.rs                # WHPX integration tests (17 tests, Windows-only)
scripts/
  get_virt_kernel.sh          # Download Alpine linux-virt kernel + build initramfs
  make_initramfs.sh           # Build initramfs with virtio modules (for linux-lts)
  make_rootfs.sh              # Create minimal ext4 rootfs with Alpine minirootfs
  patch_initramfs.sh          # Rebuild initramfs with updated init script
docs/                         # Project documentation
  README.md                   # Docs index/overview
  architecture.md             # Architecture: boot chain, memory layout, device model
  development-plan.md         # Phased plan with status tracking
  device-emulation.md         # Device implementation details
  reference-projects.md       # crosvm, Cloud Hypervisor, libkrun references
  whpx-gotchas.md            # WHPX API pitfalls and solutions
  testing-guide.md            # How to run tests on macOS, Win10, Lima
```

## Build & Test Commands

```bash
# Unit tests (cross-platform, runs on both macOS and Windows)
cargo test --lib

# Clippy
cargo clippy --lib -- -D warnings

# Format
cargo fmt -- --check

# Smoke tests (cross-platform)
cargo test --test smoke_test

# WHPX integration tests (Windows-only, requires Hyper-V enabled)
cargo test --test whpx_test --features whpx-tests -- --test-threads=1

# Boot example (Windows-only)
cargo run --example boot_kernel -- vmlinuz-virt 256 rootfs.ext4 initramfs-virt.cpio.gz
```

## Development Environment

### macOS (primary dev machine)
- macOS ARM64 (Apple Silicon)
- Rust stable via rustup
- Used for writing code, running cross-platform unit tests (159 tests)
- No WHPX — all `#[cfg(target_os = "windows")]` code is excluded

### Win10 (WHPX test machine)
- SSH: `ssh -o IdentitiesOnly=yes -i ~/.ssh/id_rsa lilongen@192.168.3.143`
- File sync: `scp -o IdentitiesOnly=yes -i ~/.ssh/id_rsa <file> lilongen@192.168.3.143:'D:\dev\libwkrun\<path>'`
- Cargo: `C:\Users\lilongen\.cargo\bin\cargo.exe` (NOT D:\cargo-home)
- Cargo target: `CARGO_TARGET_DIR=D:\cargo-target`
- Proxy for crates.io: `HTTP_PROXY=http://192.168.3.201:7897`
- Use `--manifest-path D:\dev\libwkrun\Cargo.toml` instead of `cd`
- **CRITICAL**: `set VAR=val&&` (no space before `&&`) — trailing spaces break env vars
- **CRITICAL**: `taskkill /F /IM boot_kernel.exe` before rebuilding (exe file lock)
- **CRITICAL**: WHPX tests MUST use `--test-threads=1` to avoid resource contention

### Lima VM (Linux utilities)
- Used for: mkfs.ext4, cpio creation, initramfs building (tools not available on macOS)
- Home dir: `/home/lilongen.linux` (NOT the macOS home mount)
- Copy files out: `limactl shell default -- cat /home/lilongen.linux/path/file > /local/path`

## Architecture

### Boot Chain (WHPX)

```
1. Parse bzImage header (loader.rs)
2. Allocate guest memory via VirtualAlloc (memory.rs)
3. Map memory into WHPX partition
4. Load kernel at 0x100000, set up boot_params at 0x7000
5. Build 64-bit identity-mapped page tables (setup.rs)
6. Write GDT, set CS/DS/SS selectors, CR0/CR4/EFER for long mode
7. Optionally load initrd at end of RAM (page-aligned)
8. Create vCPU, set registers, enter run loop
```

### Device Model

| Device | I/O Ports | IRQ | Purpose |
|--------|-----------|-----|---------|
| PIC (8259 x2) | 0x20-0x21, 0xA0-0xA1 | — | Interrupt controller |
| PIT (8254) | 0x40-0x43 | 0 | Timer (drives kernel scheduler) |
| Serial (16550) | 0x3F8-0x3FF | 4 | Console I/O (COM1) |
| CMOS/RTC | 0x70-0x71 | — | Real-time clock (read-only) |
| Virtio-blk | MMIO 0xD0000000 | 5 | Block device (root disk) |
| Virtio-vsock | MMIO 0xD0000200 | 6 | Host-guest communication (AF_VSOCK <-> TCP) |
| Virtio-9p | MMIO 0xD0000400 | 7 | Filesystem sharing (9P2000.L) |

### Virtio-MMIO Transport

- Base address: `0xD0000000` (above 256MB guest RAM, below 4GB)
- Region is **unmapped** in WHPX — accesses trigger memory exit, which IS the MMIO mechanism
- Kernel discovers via cmdline: `virtio_mmio.device=512@0xd0000000:5`
- Status state machine: ACKNOWLEDGE -> DRIVER -> FEATURES_OK -> DRIVER_OK

### WHPX MMIO Instruction Decoder

WHPX `WHvRunVpExitReasonMemoryAccess` provides instruction bytes but **data=0 for writes**. The `insn.rs` decoder extracts write values from x86 instruction encoding:

- Supported: `MOV r/m, reg`, `MOV reg, r/m`, `MOV r/m, imm`, `MOVZX reg, r/m`
- Prefixes: REX (0x40-0x4F) for 64-bit/extended regs, 0x66 for 16-bit operand
- ModR/M + SIB + displacement parsing
- Returns: access size, data value, instruction length, destination GPR index

### Timer Thread Pattern

Linux kernel has CPU-bound init phases (BogoMIPS calibration, memory setup) with no I/O exits. Without periodic vCPU cancellation, the PIT never fires and the kernel hangs.

```
VcpuCanceller: lightweight Send+Sync handle (only has cancel() method)
Timer thread: sleeps 1ms, calls canceller.cancel() in a loop
VcpuExit::Cancelled: just continues the run loop (PIT ticked, interrupts injected)
```

## Key Technical Decisions

1. **Virtio-MMIO (not virtio-PCI)** — dramatically simpler (flat register file vs PCI config/BARs/MSI-X). Sufficient for our use case.

2. **Split virtqueue (not packed)** — simpler, better documented, Linux default. Packed is a v1.1 optimization we don't need yet.

3. **`GuestMemoryAccessor` trait** — abstracts guest memory access for cross-platform testing. Unit tests use `MockGuestMemory` (Vec<u8>-backed), real code uses WHPX-mapped memory.

4. **Alpine `linux-virt` kernel** — has `CONFIG_VIRTIO_MMIO=y` + `CONFIG_VIRTIO_MMIO_CMDLINE_DEVICES=y` built-in. Alpine `linux-lts` has VIRTIO_MMIO=m (module) WITHOUT cmdline device support.

5. **Initramfs still needed** — `linux-virt` has VIRTIO_BLK=m and EXT4_FS=m as modules. Initramfs loads virtio_blk.ko + ext4 modules, mounts root, and does switch_root.

## Key Learnings (Pitfalls & Gotchas)

### WHPX / windows-sys 0.61

- `WHV_PARTITION_HANDLE` is `isize` (not pointer) — use `0` not `ptr::null_mut()`, check `!= 0` not `.is_null()`
- `WHV_UINT128` has nested union: `Anonymous: WHV_UINT128_0 { Low64, High64 }` — use `std::mem::zeroed()`
- Bitfield unions (IO_PORT_ACCESS_INFO, MEMORY_ACCESS_INFO): access via `info.Anonymous._bitfield` (one level of Anonymous)
- `WHV_RUN_VP_EXIT_REASON` is `i32` constants — use if/else chain instead of match to avoid lowercase constant warnings
- `WHV_REGISTER_VALUE` arrays **MUST be heap-allocated** (Vec) not stack-allocated — stack arrays crash on Win10 (alignment issue). Use `vec![zeroed(); N]`
- APIC emulation (`WHvX64LocalApicEmulationModeXApic`) causes STATUS_ACCESS_VIOLATION on Win10 MBP 2014 — avoid for now
- **MMIO exits don't provide write data** — must decode x86 instruction bytes to extract values

### Linux Kernel Boot

- **Timer thread is mandatory** — without it, kernel hangs during BogoMIPS calibration (CPU-bound, no I/O exits)
- **Linux PIC vector base is 0x30** (not 0x20) — Alpine 6.12 programs ICW2=0x30 for master PIC
- **Serial THRE interrupts required for userspace output** — Linux 8250 tty driver uses THRE (IRQ 4) for transmit. Without it, output truncates at 16 chars (FIFO size)
- **`insmod` does NOT pass kernel cmdline parameters** — `virtio_mmio.device=` only works for built-in drivers. Must use `linux-virt` (VIRTIO_MMIO=y), NOT `linux-lts` (VIRTIO_MMIO=m)

### Development Workflow

- Edit on macOS, scp individual files to Win10, run tests via SSH
- `tar` pipe unreliable for new files over SSH — use per-file `scp`
- Lima VM `/home/lilongen.linux` is separate from macOS home mount
- Boot example output goes to stdout (serial) and stderr (status messages)

## Test Counts (Phase 3b Complete)

| Platform | Test Type | Count |
|----------|-----------|-------|
| macOS | Unit tests (`--lib`) | 319 |
| Win10 | Unit tests (`--lib`) | 322 (includes 3 WHPX-specific) |
| Win10 | Smoke tests | 16 |
| Win10 | WHPX integration | 17 |
| **Total** | | **355** (Win10) / **319** (macOS) |

## Phase Status

- **Phase 1** (kernel boot): COMPLETE — Alpine Linux boots to serial console on WHPX
- **Phase 2** (virtio-blk): COMPLETE — kernel mounts ext4 root via virtio-blk, boots to userspace in ~0.45s
- **Phase 3a** (virtio-vsock): COMPLETE — host TCP <-> guest AF_VSOCK bridge, connection state machine, credit-based flow control
- **Phase 3b** (virtio-9p): COMPLETE — 9P2000.L filesystem sharing, integration tested (guest reads host files via 9p mount)
- **Phase 5** (VM lifecycle API): IN PROGRESS — extract boot_kernel.rs into library (cmdline.rs, devices.rs, runner.rs, capi.rs)
- **Phase 4** (virtio-net): PLANNED — networking for guest
