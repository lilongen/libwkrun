# Testing Guide

## Platforms

libwkrun is developed on macOS and tested on both macOS and Windows 10.

| Platform | Role | Tests Available |
|----------|------|----------------|
| macOS ARM64 | Primary dev machine | Unit tests (319), smoke tests (16) |
| Win10 x64 | WHPX test machine | Unit tests (322), smoke tests (16), WHPX integration (17) |
| Lima VM (Ubuntu) | Linux utilities only | Build tools (mkfs.ext4, cpio) |

## Running Tests

### macOS (Primary Development)

```bash
# Unit tests (all cross-platform tests)
cargo test --lib

# Clippy (zero warnings required)
cargo clippy --lib -- -D warnings

# Format check
cargo fmt -- --check

# Smoke tests
cargo test --test smoke_test
```

### Win10 (WHPX Testing)

Connect via SSH:
```bash
ssh -o IdentitiesOnly=yes -i ~/.ssh/id_rsa lilongen@192.168.3.143
```

Set environment and run:
```batch
set CARGO_TARGET_DIR=D:\cargo-target&&set HTTP_PROXY=http://192.168.3.201:7897&&C:\Users\lilongen\.cargo\bin\cargo.exe test --manifest-path D:\dev\libwkrun\Cargo.toml --lib -- --test-threads=1
```

WHPX integration tests (requires Hyper-V enabled):
```batch
C:\Users\lilongen\.cargo\bin\cargo.exe test --manifest-path D:\dev\libwkrun\Cargo.toml --test whpx_test --features whpx-tests -- --test-threads=1
```

Clippy on Win10:
```batch
C:\Users\lilongen\.cargo\bin\cargo.exe clippy --manifest-path D:\dev\libwkrun\Cargo.toml --lib -- -D warnings
```

### Critical Win10 Notes

1. **`--test-threads=1` is mandatory** for WHPX tests to avoid resource contention
2. **No trailing spaces in `set` commands**: `set VAR=val&&` (not `set VAR=val &&`)
3. **Kill old processes before rebuilding**: `taskkill /F /IM boot_kernel.exe`
4. **Use `--manifest-path`** instead of `cd` (cd doesn't work reliably via SSH)
5. **Proxy required** for crates.io: `HTTP_PROXY=http://192.168.3.201:7897`

## Syncing Code to Win10

Individual files:
```bash
scp -o IdentitiesOnly=yes -i ~/.ssh/id_rsa src/vmm/runner.rs lilongen@192.168.3.143:'D:\dev\libwkrun\src\vmm\runner.rs'
```

**Note**: `tar` pipe is unreliable for new files over SSH. Use per-file `scp`.

## Running the Boot Example

On Win10 (requires kernel and rootfs files):
```batch
C:\Users\lilongen\.cargo\bin\cargo.exe run --manifest-path D:\dev\libwkrun\Cargo.toml --example boot_kernel -- vmlinuz-virt 256 rootfs.ext4 initramfs-virt.cpio.gz D:\dev\libwkrun\share
```

Arguments: `<kernel_path> [ram_mib] [disk_path] [initrd_path] [share_path]`

## Test Architecture

### Unit Tests (`--lib`)

Each module has `#[cfg(test)] mod tests` with focused unit tests. Cross-platform tests use mock implementations:

- `MockGuestMemory` -- `Vec<u8>`-backed guest memory for virtqueue tests
- `MockMem` -- simplified memory mock for MMIO transport tests
- Device tests verify register reads/writes, state machines, interrupt behavior

### Smoke Tests (`tests/smoke_test.rs`)

16 cross-platform tests verifying:
- Error type construction and Display
- Context creation/free lifecycle
- Memory layout constants
- Kernel header parsing basics

### WHPX Integration Tests (`tests/whpx_test.rs`)

17 Windows-only tests requiring actual WHPX hardware:
- Partition creation and setup
- Memory mapping
- vCPU register read/write
- Instruction execution
- I/O port exit handling

These tests use the `whpx-tests` feature flag and must run with `--test-threads=1`.

## Lima VM (Linux Utilities)

Used only for building Linux-specific artifacts (not for running tests):

```bash
# Start Lima
limactl start default

# Build initramfs
limactl shell default -- bash -c 'cd /tmp/libwkrun && ./scripts/make_initramfs.sh'

# Create rootfs
limactl shell default -- bash -c 'cd /tmp/libwkrun && ./scripts/make_rootfs.sh'
```

## Preparing Test Artifacts

### Alpine linux-virt Kernel

```bash
./scripts/get_virt_kernel.sh
```

This downloads the Alpine `linux-virt` kernel (which has `VIRTIO_MMIO=y` built-in) and builds an initramfs with virtio modules.

### Minimal ext4 rootfs

```bash
# On Lima VM
./scripts/make_rootfs.sh
```

Creates a ~50MB ext4 image with Alpine minirootfs.

## Test Count Summary

| Phase | macOS (unit) | Win10 (unit) | Smoke | WHPX |
|-------|-------------|-------------|-------|------|
| Phase 1 | ~80 | ~83 | 16 | 17 |
| Phase 2 | 159 | 162 | 16 | 17 |
| Phase 3a | 226 | 229 | 16 | 17 |
| Phase 3b | 319 | 322 | 16 | 17 |
