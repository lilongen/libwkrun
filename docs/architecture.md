# Architecture

## Overview

libwkrun is a minimal VMM that boots Linux guests on Windows via WHPX. The architecture consists of three layers:

```
C API (capi.rs)          -- libkrun-compatible interface
  |
VMM Layer (vmm/)         -- partition, memory, vCPU management
  |
Device Layer (devices/)  -- I/O port and MMIO device emulation
```

## Boot Chain

The boot sequence on WHPX follows the standard Linux x86_64 boot protocol:

```
1. Parse bzImage header                    (boot/loader.rs)
2. Allocate guest memory via VirtualAlloc  (vmm/memory.rs)
3. Map memory into WHPX partition          (vmm/whpx.rs)
4. Load kernel at 0x100000 (1MB)           (boot/loader.rs)
5. Write boot_params at 0x7000             (boot/loader.rs)
6. Build identity-mapped page tables       (boot/setup.rs)
   - PML4 at 0x9000, PDPT at 0xA000, PD at 0xB000
   - Maps 0-4GB 1:1 using 2MB pages
7. Write GDT, set segments for 64-bit long mode  (boot/setup.rs)
   - CR0: PE | PG | ET | NE
   - CR4: PAE
   - EFER: LME | LMA
8. Optionally load initrd at end of RAM    (boot/loader.rs)
9. Create vCPU, set registers, enter run loop
```

## Guest Physical Memory Layout

```
0x0000_0000 +-----------------------+
            |                       |
0x0000_7000 | boot_params (4KB)     |  ZERO_PAGE_START
0x0000_8FF0 | Stack pointer         |  BOOT_STACK_POINTER
0x0000_9000 | PML4 (4KB)            |  PML4_START
0x0000_A000 | PDPT (4KB)            |  PDPT_START
0x0000_B000 | PD (16KB, 4 entries)  |  PD_START
            |                       |
0x0002_0000 | Kernel cmdline (64KB) |  CMDLINE_START
            |                       |
0x000E_0000 | ACPI tables           |  ACPI_START
0x0010_0000 | Kernel (bzImage)      |  KERNEL_START (1MB)
0x0010_0200 | 64-bit entry point    |  KERNEL_64BIT_ENTRY_OFFSET
            |                       |
            | ... kernel + data ... |
            |                       |
0x0FFF_FFFF | End of 256MB RAM      |  (default ram_mib=256)
            |                       |
            | (gap — unmapped)      |
            |                       |
0xD000_0000 | Virtio-blk MMIO       |  VIRTIO_MMIO_BASE + 0x000
0xD000_0200 | Virtio-vsock MMIO     |  VIRTIO_MMIO_BASE + 0x200
0xD000_0400 | Virtio-9p MMIO        |  VIRTIO_MMIO_BASE + 0x400
            |                       |
0xFFFF_FFFF | End of 4GB address    |
            +-----------------------+
```

The MMIO region (0xD000_0000+) is intentionally **not mapped** in the WHPX partition. Guest accesses to unmapped memory trigger VM exits, which is the MMIO mechanism.

## Device Model

| Device | Type | I/O Ports | MMIO Base | IRQ | Purpose |
|--------|------|-----------|-----------|-----|---------|
| PIC (8259 x2) | I/O | 0x20-0x21, 0xA0-0xA1 | -- | -- | Interrupt controller |
| PIT (8254) | I/O | 0x40-0x43 | -- | 0 | System timer |
| Serial (16550) | I/O | 0x3F8-0x3FF | -- | 4 | Console (COM1) |
| CMOS/RTC | I/O | 0x70-0x71 | -- | -- | Real-time clock |
| Virtio-blk | MMIO | -- | 0xD000_0000 | 5 | Block device |
| Virtio-vsock | MMIO | -- | 0xD000_0200 | 6 | Host-guest communication |
| Virtio-9p | MMIO | -- | 0xD000_0400 | 7 | Filesystem sharing |

### I/O Port Dispatch

I/O port accesses trigger `VcpuExit::IoIn` / `VcpuExit::IoOut`. The device manager routes by port range:

- `0x20-0x21, 0xA0-0xA1` -> PIC
- `0x3F8-0x3FF` -> Serial
- `0x40-0x43` -> PIT
- `0x70-0x71` -> CMOS/RTC
- `0xCF8-0xCFF` -> PCI config (returns 0xFFFFFFFF, no devices)
- `0x61` -> System control port B (timer 2 output)
- `0x92` -> System control port A (A20 enabled)

### MMIO Dispatch

MMIO accesses trigger `VcpuExit::MmioRead` / `VcpuExit::MmioWrite`. Each virtio device occupies a 512-byte (0x200) slot:

```
Slot 0: 0xD000_0000 - 0xD000_01FF  (virtio-blk,   IRQ 5)
Slot 1: 0xD000_0200 - 0xD000_03FF  (virtio-vsock, IRQ 6)
Slot 2: 0xD000_0400 - 0xD000_05FF  (virtio-9p,    IRQ 7)
```

The kernel discovers MMIO devices via command line parameters:
```
virtio_mmio.device=512@0xd0000000:5
virtio_mmio.device=512@0xd0000200:6
virtio_mmio.device=512@0xd0000400:7
```

## Virtio-MMIO Transport

All virtio devices use MMIO transport (virtio spec v1.2 Section 4.2), not PCI:

- **Version**: 2 (virtio 1.0+)
- **Queue type**: Split virtqueue (not packed)
- **Status machine**: ACKNOWLEDGE -> DRIVER -> FEATURES_OK -> DRIVER_OK
- **Interrupt**: Used ring notification (bit 0 of InterruptStatus)

## Timer Thread Pattern

Linux kernel has CPU-bound init phases (BogoMIPS calibration, memory setup) with no I/O exits. Without periodic vCPU cancellation, the PIT never fires and the kernel hangs.

```
Timer thread:  sleep(1ms) -> canceller.cancel() -> loop
Main thread:   vcpu.run() -> VcpuExit::Cancelled -> tick PIT -> inject IRQ -> loop
```

The `VcpuCanceller` is a lightweight `Send + Sync` handle that only has a `cancel()` method, safe to call from any thread while the vCPU is running.

## MMIO Instruction Decoder

WHPX memory access exits provide the instruction bytes but data=0 for writes. The `insn.rs` decoder extracts write values from x86 instruction encoding:

- `MOV r/m, reg` (0x88/0x89) -- writeb/writel/writeq
- `MOV reg, r/m` (0x8A/0x8B) -- readb/readl/readq
- `MOV r/m, imm` (0xC6/0xC7) -- writeb/writel with immediate
- `MOVZX reg, r/m` (0x0F 0xB6/0xB7) -- readb/readw with zero-extend

Handles REX prefixes (0x40-0x4F) for 64-bit/extended registers and 0x66 prefix for 16-bit operand size.
