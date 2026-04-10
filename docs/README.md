# libwkrun Documentation

**libwkrun** is a Windows-native VMM (Virtual Machine Monitor) library providing a libkrun-compatible C API backed by WHPX (Windows Hypervisor Platform). It enables BoxLite to run lightweight Linux VMs on Windows without WSL or Hyper-V Server.

## Why libwkrun Exists

[libkrun](https://github.com/containers/libkrun) provides VMM backends for KVM (Linux) and Hypervisor.framework (macOS). BoxLite needs Windows support. Rather than relying on WSL2 or Docker Desktop, libwkrun provides a native WHPX-backed library with the same C API (`wkrun_*` prefix), so BoxLite runs lightweight Linux VMs on Windows with an identical UX.

### Design Principles

1. **API-compatible with libkrun** -- same C function signatures (`wkrun_*` prefix)
2. **No process takeover** -- `wkrun_start_enter()` blocks and returns (Windows can't fork)
3. **Minimal viable device set** -- only what BoxLite needs
4. **Virtio-MMIO transport** (not PCI) -- simpler, sufficient for our use case

## Documentation Index

| Document | Description |
|----------|-------------|
| [architecture.md](./architecture.md) | System architecture: boot chain, memory layout, device model, MMIO transport |
| [development-plan.md](./development-plan.md) | Phased development plan with status tracking |
| [device-emulation.md](./device-emulation.md) | Device implementation details: PIC, PIT, Serial, CMOS, virtio-* |
| [reference-projects.md](./reference-projects.md) | Reference projects: crosvm, Cloud Hypervisor, libkrun |
| [whpx-gotchas.md](./whpx-gotchas.md) | WHPX API pitfalls, windows-sys 0.61 gotchas, solutions |
| [testing-guide.md](./testing-guide.md) | How to run tests on macOS, Win10, and Lima |

## Quick Links

- **Source code**: `src/` directory
- **C API**: `src/capi.rs` (libkrun-compatible interface)
- **Boot example**: `examples/boot_kernel.rs` (full WHPX boot demo)
- **CLAUDE.md**: Project-level context for AI-assisted development

## Repository Structure

```
src/
  lib.rs                      # Crate root
  error.rs                    # WkrunError enum + CApiResult
  capi.rs                     # C API surface (Windows-only)
  boot/                       # Kernel loading and boot setup
    loader.rs                 # bzImage parser + kernel/initrd loader
    params.rs                 # Linux boot_params struct
    setup.rs                  # 64-bit long mode setup (GDT, page tables)
  devices/                    # Device emulation
    pic.rs                    # 8259 PIC (dual master/slave)
    pit.rs                    # 8254 PIT (system timer)
    serial.rs                 # 16550 UART (COM1 console)
    virtio/
      queue.rs                # Split virtqueue implementation
      mmio.rs                 # Virtio-MMIO transport
      block.rs                # Virtio-blk (disk I/O)
      vsock/                  # Virtio-vsock (host TCP <-> guest AF_VSOCK)
      p9/                     # Virtio-9p (filesystem sharing, 9P2000.L)
  vmm/                        # Virtual machine manager
    context.rs                # VM context map (C API state)
    memory.rs                 # Guest memory (VirtualAlloc + WHPX mapping)
    types.rs                  # VcpuExit, registers, VmState
    vcpu.rs                   # IoHandler/MmioHandler traits
    insn.rs                   # x86 MMIO instruction decoder
    whpx.rs                   # WHPX backend (partition, vCPU)
    cmdline.rs                # Kernel command line builder
    devices.rs                # DeviceManager (I/O + MMIO dispatch)
    runner.rs                 # VmRunner (full VM boot orchestration)
examples/
  boot_kernel.rs              # Full boot demo on WHPX
tests/
  smoke_test.rs               # Cross-platform unit tests
  whpx_test.rs                # WHPX integration tests (Windows-only)
scripts/
  get_virt_kernel.sh          # Download Alpine linux-virt kernel
  make_initramfs.sh           # Build initramfs with virtio modules
  make_rootfs.sh              # Create ext4 rootfs
docs/                         # This directory
```
