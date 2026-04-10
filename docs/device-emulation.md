# Device Emulation

Detailed implementation notes for each emulated device.

## PIC -- 8259 Programmable Interrupt Controller

**File**: `src/devices/pic.rs`

Emulates a dual 8259 PIC (master + slave) for legacy interrupt routing.

| Chip | I/O Ports | IRQs | Vector Base |
|------|-----------|------|-------------|
| Master | 0x20-0x21 | 0-7 | Programmable (Linux uses 0x30) |
| Slave | 0xA0-0xA1 | 8-15 | Programmable (Linux uses 0x38) |

**Key implementation details**:

- Supports full ICW (Initialization Command Word) sequence: ICW1 -> ICW2 -> ICW3 -> ICW4
- OCW1 (IMR), OCW2 (EOI), OCW3 (read ISR/IRR)
- Auto-EOI mode supported
- Slave connected to master IRQ 2 (cascade)
- `raise_irq(n)` sets bit in IRR; `acknowledge()` returns vector and sets ISR bit
- `has_pending()` checks for any unmasked, unserviced interrupt

**Linux quirk**: Alpine kernel programs master ICW2 = 0x30 (not 0x20).

## PIT -- 8254 Programmable Interval Timer

**File**: `src/devices/pit.rs`

Emulates the system timer at I/O ports 0x40-0x43.

| Counter | Port | Purpose |
|---------|------|---------|
| 0 | 0x40 | System timer -> IRQ 0 |
| 1 | 0x41 | DRAM refresh (stub) |
| 2 | 0x42 | PC speaker (stub) |
| Control | 0x43 | Mode/command register |

**Key implementation details**:

- PIT oscillator frequency: 1,193,182 Hz
- Only Counter 0 is fully emulated (Modes 2 and 3)
- Mode 2 (rate generator): fires once per period
- Mode 3 (square wave): fires once per period (treated same as Mode 2)
- Wall-clock driven: `tick(elapsed_ns)` converts real time to PIT ticks
- Supports latch command and lobyte/hibyte read modes

**Timer integration**: The vCPU run loop calls `pit.tick(elapsed_ns)` on each iteration. The return value indicates how many times the timer fired, and `pic.raise_irq(0)` is called for each firing.

## Serial -- 16550 UART

**File**: `src/devices/serial.rs`

Emulates COM1 at I/O ports 0x3F8-0x3FF.

| Offset | Register (DLAB=0) | Register (DLAB=1) |
|--------|-------------------|-------------------|
| +0 | THR (write) / RBR (read) | DLL (divisor low) |
| +1 | IER (interrupt enable) | DLH (divisor high) |
| +2 | IIR (read) / FCR (write) | -- |
| +3 | LCR (line control) | -- |
| +4 | MCR (modem control) | -- |
| +5 | LSR (line status) | -- |
| +6 | MSR (modem status) | -- |
| +7 | SCR (scratch) | -- |

**Key implementation details**:

- Output goes to a configurable `Box<dyn Write + Send>` (default: stdout)
- THRE (Transmit Holding Register Empty) interrupt support -- critical for userspace output
- IER bit 1 enables THRE interrupts
- `has_interrupt()` returns true when THRE interrupt is pending
- LSR always reports transmitter empty (instant writes)
- Mutex-protected output writer for thread safety

**Why THRE matters**: Linux 8250 tty driver uses THRE interrupts (IRQ 4) to know when to send the next character. Without THRE support, output truncates at 16 characters (FIFO size) because the driver never gets notified that transmission completed.

## CMOS/RTC -- Real-Time Clock

**Not a separate module** -- implemented inline in the vCPU run loop (boot_kernel.rs / devices.rs).

| Port | Purpose |
|------|---------|
| 0x70 | Address register (write selects CMOS register) |
| 0x71 | Data register (read selected register value) |

Returns static values:
- Time: 12:00:00 Wednesday January 1, 2025
- Status A: no update in progress, 32.768 kHz
- Status B: 24-hour, BCD mode
- Status D: battery OK
- Base memory: 640KB

## Virtio-MMIO Transport

**File**: `src/devices/virtio/mmio.rs`

Generic MMIO transport wrapping any `VirtioDeviceBackend`.

- Version 2 (virtio 1.0+)
- 512-byte register region per device
- Status state machine: 0 -> ACK -> DRIVER -> FEATURES_OK -> DRIVER_OK
- `write()` returns `bool` indicating whether an interrupt should be raised
- `poll()` delegates to backend for host-initiated events

## Virtio-blk

**File**: `src/devices/virtio/block.rs`

Block device backed by a host file.

- Device ID: 2
- 1 request queue (max 256 descriptors)
- Supports: read (type 0), write (type 1), flush (type 4)
- Config space: capacity in sectors (8 bytes)
- 3-descriptor chain per request: header -> data -> status

## Virtio-vsock

**Files**: `src/devices/virtio/vsock/`

Host TCP to guest AF_VSOCK bridge.

- Device ID: 19
- 3 queues: RX (guest receives), TX (guest sends), Event
- Guest CID: configurable (default 3)
- Connection state machine: Idle -> Connected -> Closing -> Closed
- Credit-based flow control (buf_alloc / fwd_cnt)
- `listen(port)` creates a TCP listener on localhost for the given port
- `poll()` does non-blocking TCP reads and injects data into RX queue

**Wire format**: `VsockPacket` header (44 bytes) with src/dst CID+port, type (stream), op (request/response/rw/shutdown/credit), payload.

## Virtio-9p

**Files**: `src/devices/virtio/p9/`

9P2000.L filesystem sharing (host directory -> guest mount).

- Device ID: 9
- 1 request queue (max 256 descriptors)
- Config space: mount tag string
- 16 message types supported: version, auth, attach, walk, open, create, read, write, clunk, stat, wstat, readdir, mkdir, rename, unlink, fsync

**P9Filesystem backend**:
- FID table maps 9P file IDs to open file handles
- Path security: rejects `..` traversal, resolves symlinks within root
- Cross-platform QID generation (inode on Unix, counter on Windows)
- Read-only mode support (ignores fsync errors on read-only handles)

## Virtio-net

**File**: `src/devices/virtio/net.rs`

Network device backed by a userspace networking proxy (passt/gvproxy).

- Device ID: 1
- 2 queues: RX (queue 0, guest receives) and TX (queue 1, guest sends), max 256 descriptors each
- Features: `VIRTIO_NET_F_MAC` (bit 5), `VIRTIO_NET_F_STATUS` (bit 16), `VIRTIO_F_VERSION_1`
- Config space: MAC address (6 bytes at offset 0), link status (2 bytes at offset 6, always LINK_UP)
- MMIO slot 3 at 0xD000_0600, IRQ 8

**Wire protocol**: Each frame on the proxy socket is `[4-byte big-endian length][Ethernet frame bytes]`. This is the standard passt/gvproxy protocol.

**TX path**: Guest writes a descriptor chain containing a 12-byte `virtio_net_hdr_v1` followed by the Ethernet frame. The backend strips the header and sends the raw frame to the proxy socket with a 4-byte length prefix.

**RX path**: The backend reads length-prefixed frames from the proxy socket, prepends a 12-byte zero `virtio_net_hdr_v1`, and injects them into the RX queue. Frames that arrive when the RX queue is full are buffered in `rx_pending` and retried on the next `poll()`.

**NetTransport trait**: Pluggable backend for socket I/O.
- `UnixStreamTransport` (macOS/Linux) -- non-blocking Unix stream socket
- `TcpTransport` (Windows) -- non-blocking TCP connection to localhost

**RecvState machine**: Handles incremental non-blocking reads of length-prefixed frames:
- `LenPending(n)` -- reading the 4-byte length prefix, `n` bytes accumulated so far
- `BodyPending(len, n)` -- reading `len` frame bytes, `n` bytes accumulated so far

**MAC generation**: `generate_mac(seed)` produces a MAC with QEMU/KVM OUI prefix `52:54:00` and 3 bytes derived from the seed value. Used when the C API caller passes a null MAC pointer.
