# Development Plan

## Original Design Phases

From the original design document (`libwkrun-design.md`):

| Phase | Goal | Deliverable |
|-------|------|-------------|
| Phase 1: MVP | Boot Linux guest with basic I/O | `wkrun_start_enter()` boots Linux, prints to console, halts |
| Phase 2: Guest Communication | Host-guest gRPC | Guest agent starts, host execs commands via gRPC over vsock bridge |
| Phase 3: Full BoxLite Integration | BoxLite on Windows same UX | `boxlite.runtime()` works on Windows |
| Phase 4: Performance & Polish | Production-ready | virtiofs, virtio-pci, AppContainer, CI/CD |

## Actual Execution (Subdivided Phases)

The implementation subdivided the original phases for incremental delivery:

### Phase 1: Kernel Boot -- COMPLETE

**Original Phase**: Phase 1 MVP

Devices implemented:
- PIC (8259 dual master/slave) -- interrupt controller
- PIT (8254) -- system timer, drives kernel scheduler
- Serial (16550 UART + THRE interrupts) -- console I/O
- CMOS/RTC -- real-time clock (read-only)

Infrastructure:
- WHPX backend (partition, vCPU, register management)
- bzImage loader with initrd support
- 64-bit long mode setup (GDT, page tables, CR0/CR4/EFER)
- x86 MMIO instruction decoder

**Result**: Alpine Linux boots to serial console on WHPX.

### Phase 2: Virtio-blk -- COMPLETE

**Original Phase**: Phase 1 MVP

Devices implemented:
- Virtio-MMIO transport (register file, status state machine)
- Split virtqueue (descriptors, avail/used rings)
- Virtio-blk (file-backed, read/write/flush)

**Result**: Kernel mounts ext4 root via virtio-blk, boots to userspace in ~0.45s.

### Phase 3a: Virtio-vsock -- COMPLETE

**Original Phase**: Phase 2 Guest Communication

Devices implemented:
- Vsock packet protocol (header parsing, type dispatch)
- Connection state machine (Idle -> Connected -> Closing -> Closed)
- Credit-based flow control
- Host TCP localhost bridge (guest AF_VSOCK port -> host TCP port)
- Non-blocking `poll()` for host-initiated data

**Result**: 226 macOS / 229 Win10 unit tests passing.

### Phase 3b: Virtio-9p -- COMPLETE

**Original Phase**: Phase 2 Guest Communication

Devices implemented:
- 9P2000.L wire format (16 message types, ByteReader/ByteWriter, QID)
- P9Filesystem backend (FID table, std::fs ops, path security, cross-platform QID)
- Virtio-9p device (device_id=9, 1 queue, config space with mount tag)
- Third MMIO device at 0xD000_0400, IRQ 7

**Result**: Integration tested -- guest reads host files via 9p mount. 319 macOS / 322 Win10 tests.

### Phase 5: VM Lifecycle API -- COMPLETE

**Original Phase**: Phase 1 MVP (completion)

Extracted `boot_kernel.rs` example logic into reusable library modules:
- `cmdline.rs` -- kernel command line builder (MMIO slot layout, user cmdline merge)
- `devices.rs` -- DeviceManager (I/O port + MMIO dispatch, PIC/PIT/Serial/CMOS + virtio devices)
- `runner.rs` -- VmRunner (full VM boot orchestration, Windows-only with cross-platform stub)
- `capi.rs` -- `wkrun_start_enter()` wired via `take_ctx()` -> `runner::run()`

**Result**: C API can boot a VM programmatically. 345 macOS / 348 Win10 tests.

### Phase 4: Virtio-net -- COMPLETE

**Original Phase**: Phase 2 Guest Communication / Phase 3 Integration

Devices implemented:
- Virtio-net (device ID 1, 2 queues: RX + TX, max 256 descriptors each)
- NetTransport trait with pluggable backends:
  - UnixStreamTransport (macOS/Linux) -- Unix stream socket
  - TcpTransport (Windows) -- TCP localhost
- Length-prefixed wire protocol (4-byte BE length + Ethernet frame) for passt/gvproxy
- MAC address auto-generation with QEMU/KVM OUI prefix (52:54:00)
- MMIO slot 3 at 0xD000_0600, IRQ 8
- C API: `wkrun_add_net(ctx_id, socket_path, mac)`

**Result**: 371 macOS / 374 Win10 tests.

### Phase 6: Async Lifecycle (start/wait/stop) -- COMPLETE

**Original Phase**: Phase 1 MVP (completion)

Non-blocking VM lifecycle API for concurrent VM management:
- `run_vcpu_loop()` extracted helper -- shared by blocking `run()` and async `start()`
- `VmHandle` struct (thread handle, VcpuRunConfig, VcpuCanceller slot)
- `RUNNING_VMS` registry -- separate from CTX_MAP, clean lifecycle
- `start(ctx_id, ctx)` -- spawns VM thread, stores handle in RUNNING_VMS
- `wait(ctx_id)` -- joins thread, returns exit code
- `stop(ctx_id)` -- sets stop flag + cancels vCPU (non-blocking)
- C API: `wkrun_start()`, `wkrun_wait()`, `wkrun_stop()` wired
- `demo_runner --async` exercises start/sleep/stop/wait path

**Result**: 377 macOS / 383 Win10 tests. Clippy clean both platforms.

### Remaining Gaps

| Gap | Priority | Status | Notes |
|-----|----------|--------|-------|
| qcow2 format | P2 | COMPLETE | `DiskBackend` trait, `Qcow2DiskBackend` |
| Guest rlimits | P2 | COMPLETE | `wkrun_set_rlimits` C API, stored in VmContext |
| Console redirect | P3 | COMPLETE | TeeWriter + ConsoleBuffer, `wkrun_get_console_output` |
| Logging | P3 | COMPLETE | `wkrun_init_logging`, `wkrun_set_log_level` |

## Test Count History

| Phase | macOS | Win10 (unit) | Win10 (smoke) | Win10 (WHPX) |
|-------|-------|-------------|---------------|--------------|
| Phase 1 | ~80 | ~83 | 16 | 17 |
| Phase 2 | 159 | 162 | 16 | 17 |
| Phase 3a | 226 | 229 | 16 | 17 |
| Phase 3b | 319 | 322 | 16 | 17 |
| Phase 5 | 345 | 348 | 16 | 17 |
| Phase 4 | 371 | 374 | 16 | 17 |
| Phase 6 | 377 | 383 | 16 | 17 |
| qcow2   | 402 | 408 | 16 | 17 |
| rlimits+console+logging | 407 | 413 | 16 | 17 |
