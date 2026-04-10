# Reference Projects

libwkrun draws from three major open-source VMM projects. This document captures what we learned and borrowed from each.

## crosvm (Google)

**Repository**: https://github.com/nickel-org/nickel.rs (Google's Chrome OS VMM)

**What we used**:

- **WHPX backend patterns**: crosvm has a WHPX backend (`crosvm/hypervisor/src/whpx/`) showing how to create partitions, map memory, and handle vCPU exits on Windows.
- **x86 boot code**: Register setup for 64-bit long mode, GDT layout, page table construction.
- **9P2000.L server**: crosvm's `devices/src/virtio/fs/` and `devices/src/virtio/9p/` provided the wire format reference for our 9P implementation.
- **Vsock for Windows**: crosvm's vsock device showed the packet format and connection state machine.

**Key differences from crosvm**:
- crosvm is a full-featured VMM (PCI, MSI-X, GPU passthrough). We only implement what BoxLite needs.
- crosvm uses virtio-PCI. We use virtio-MMIO (simpler).
- crosvm has process-per-device isolation. We run everything in-process.

## Cloud Hypervisor (Microsoft/Intel)

**Repository**: https://github.com/cloud-hypervisor/cloud-hypervisor

**What we learned**:

- **MSHV integration**: Cloud Hypervisor supports Microsoft Hypervisor (MSHV) as an alternative to KVM. This is relevant for future libwkrun work on Hyper-V direct integration.
- **Hypervisor abstraction layer**: Their `hypervisor/` crate abstracts KVM, MSHV, and (experimentally) WHPX behind a common trait. This validated our approach of having a single `whpx.rs` backend module.
- **Memory management**: Their guest memory management patterns influenced our `GuestMemory` / `GuestMemoryRegion` design.

**Key differences**:
- Cloud Hypervisor targets server workloads (hotplug, live migration, NUMA). We target embedded sandbox VMs.
- Cloud Hypervisor uses the rust-vmm ecosystem (vm-memory, vhost). We don't, because rust-vmm crates don't support Windows.

## libkrun (Containers)

**Repository**: https://github.com/containers/libkrun

**What we match**:

- **C API surface**: libwkrun's `wkrun_*` functions match libkrun's `krun_*` signatures. This allows BoxLite to use the same FFI interface on all platforms.
- **Context pattern**: `create_ctx()` -> configure -> `start_enter()` mirrors libkrun's context lifecycle.
- **Process model difference**: libkrun's `krun_start_enter()` does a process takeover (the calling process becomes the VM). Our `wkrun_start_enter()` blocks and returns, because Windows doesn't support fork/exec-style process takeover.

**Key functions matched**:

| libkrun | libwkrun | Status |
|---------|----------|--------|
| `krun_create_ctx()` | `wkrun_create_ctx()` | Done |
| `krun_free_ctx()` | `wkrun_free_ctx()` | Done |
| `krun_set_vm_config()` | `wkrun_set_vm_config()` | Done |
| `krun_set_root()` | `wkrun_set_root()` | Done |
| `krun_add_virtiofs()` | `wkrun_add_virtiofs()` | Done (9p backend) |
| `krun_add_disk2()` | `wkrun_add_disk2()` | Done |
| `krun_add_vsock_port2()` | `wkrun_add_vsock_port2()` | Done |
| `krun_set_exec()` | `wkrun_set_exec()` | Done |
| `krun_set_env()` | `wkrun_set_env()` | Done |
| `krun_set_workdir()` | `wkrun_set_workdir()` | Done |
| `krun_set_console_output()` | `wkrun_set_console_output()` | Done |
| `krun_start_enter()` | `wkrun_start_enter()` | In progress |
| `krun_setuid()` | `wkrun_setuid()` | No-op (Windows) |
| `krun_setgid()` | `wkrun_setgid()` | No-op (Windows) |

## rust-vmm Ecosystem

**Why we don't use it**: The rust-vmm crates (vm-memory, virtio-queue, etc.) are designed for Linux/KVM. They assume `mmap()`, `/dev/kvm` ioctls, and Unix-specific memory management. None of this works on Windows/WHPX.

**What we borrowed conceptually**:
- `GuestMemoryAccessor` trait (similar to `GuestMemory` trait in vm-memory)
- Split virtqueue layout (follows the same virtio spec interpretation)
- Device backend trait pattern (similar to `VirtioDevice` trait)
