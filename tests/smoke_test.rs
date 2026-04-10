//! Smoke tests for libwkrun.
//!
//! Tests that don't require WHPX hardware (pure logic tests).
//! WHPX integration tests are gated behind #[cfg(feature = "whpx-tests")].

use wkrun::boot::loader::parse_bzimage;
use wkrun::boot::params::{BootParams, E820Entry, BOOT_MAGIC, E820_RAM, HDRS_MAGIC};
use wkrun::boot::setup::{build_gdt, build_page_tables, configure_boot_registers, gdt_bytes};
use wkrun::devices::serial::{Serial, COM1_BASE};
use wkrun::vmm::context;
use wkrun::vmm::vcpu::IoHandler;

// ============================================================================
// Context management tests
// ============================================================================

#[test]
fn test_create_and_free_context() {
    let id = context::create_ctx().unwrap();
    assert!(context::free_ctx(id).is_ok());
}

#[test]
fn test_double_free_returns_error() {
    let id = context::create_ctx().unwrap();
    context::free_ctx(id).unwrap();
    assert!(context::free_ctx(id).is_err());
}

#[test]
fn test_set_vm_config() {
    let id = context::create_ctx().unwrap();

    context::with_ctx_mut(id, |ctx| {
        ctx.num_vcpus = 2;
        ctx.ram_mib = 512;
        Ok(())
    })
    .unwrap();

    context::with_ctx(id, |ctx| {
        assert_eq!(ctx.num_vcpus, 2);
        assert_eq!(ctx.ram_mib, 512);
        Ok(())
    })
    .unwrap();

    context::free_ctx(id).unwrap();
}

#[test]
fn test_take_ctx_removes_from_map() {
    let id = context::create_ctx().unwrap();
    let ctx = context::take_ctx(id).unwrap();
    assert_eq!(ctx.id, id);

    // Should no longer exist
    assert!(context::free_ctx(id).is_err());
}

// ============================================================================
// Boot params tests
// ============================================================================

#[test]
fn test_boot_params_roundtrip() {
    let mut params = BootParams::new();

    params.set_boot_flag();
    params.set_header_magic();
    params.set_version(0x020F);
    params.set_loader_type(0xFF);
    params.set_cmdline_ptr(0x20000);
    params.set_cmdline_size(256);

    // Verify boot flag
    let flag = u16::from_le_bytes([params.data[0x1FE], params.data[0x1FF]]);
    assert_eq!(flag, BOOT_MAGIC);

    // Verify header magic
    let magic = u32::from_le_bytes(params.data[0x202..0x206].try_into().unwrap());
    assert_eq!(magic, HDRS_MAGIC);
}

#[test]
fn test_e820_map_layout() {
    let mut params = BootParams::new();
    let entries = vec![
        E820Entry {
            addr: 0,
            size: 0x9FC00, // 640KB conventional memory
            entry_type: E820_RAM,
            ..Default::default()
        },
        E820Entry {
            addr: 0x100000,
            size: 255 * 1024 * 1024, // 255MB
            entry_type: E820_RAM,
            ..Default::default()
        },
    ];

    params.set_e820_map(&entries);
    assert_eq!(params.data[0x1E8], 2); // 2 entries
}

// ============================================================================
// Page table tests
// ============================================================================

#[test]
fn test_page_tables_identity_map_first_2mb() {
    let pt = build_page_tables();
    // PD[0][0] should map physical address 0x0
    let entry = pt.pd[0][0];
    assert_eq!(entry & !0xFFF, 0);
}

#[test]
fn test_page_tables_identity_map_1gb() {
    let pt = build_page_tables();
    // PD[0][511] should map the last 2MB of the first GB
    let entry = pt.pd[0][511];
    let expected = 511 * 2 * 1024 * 1024;
    assert_eq!(entry & !0xFFF, expected);
}

// ============================================================================
// GDT tests
// ============================================================================

#[test]
fn test_gdt_structure() {
    let gdt = build_gdt();
    assert!(gdt.len() >= 4, "GDT should have at least 4 entries");
    assert_eq!(gdt[0], 0, "Null descriptor must be zero");
}

#[test]
fn test_gdt_serialization() {
    let gdt = build_gdt();
    let bytes = gdt_bytes(&gdt);
    // Should be 8 bytes per entry
    assert_eq!(bytes.len() % 8, 0);
}

// ============================================================================
// Boot register configuration tests
// ============================================================================

#[test]
fn test_boot_registers_64bit_mode() {
    let (regs, sregs) = configure_boot_registers(0x100000);

    // Must be in 64-bit long mode
    assert_ne!(sregs.efer & (1 << 8), 0, "LME not set");
    assert_ne!(sregs.efer & (1 << 10), 0, "LMA not set");

    // Must have paging enabled
    assert_ne!(sregs.cr0 & (1 << 31), 0, "PG not set");

    // Must have PAE
    assert_ne!(sregs.cr4 & (1 << 5), 0, "PAE not set");

    // RIP at kernel entry
    assert_eq!(regs.rip, 0x100000);
}

// ============================================================================
// Serial console tests
// ============================================================================

#[test]
fn test_serial_write_via_io_handler() {
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    struct Capture {
        buf: Arc<Mutex<Vec<u8>>>,
    }
    impl Write for Capture {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.buf.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let buf = Arc::new(Mutex::new(Vec::new()));
    let serial = Serial::new(COM1_BASE, Box::new(Capture { buf: buf.clone() }));

    // Write "OK" via the IoHandler trait
    serial.io_write(COM1_BASE, 1, b'O' as u32);
    serial.io_write(COM1_BASE, 1, b'K' as u32);

    let output = buf.lock().unwrap();
    assert_eq!(&*output, b"OK");
}

#[test]
fn test_serial_lsr_ready() {
    let serial = Serial::new(COM1_BASE, Box::new(std::io::sink()));
    // LSR should indicate transmitter ready
    let lsr = serial.io_read(COM1_BASE + 5, 1);
    assert_ne!(lsr & 0x20, 0, "THR empty bit should be set");
}

// ============================================================================
// Kernel loader tests
// ============================================================================

/// Helper: build a synthetic bzImage for testing.
fn make_test_bzimage(setup_sects: u8, kernel_size: usize) -> Vec<u8> {
    let real_mode_size = (setup_sects as usize + 1) * 512;
    let mut image = vec![0u8; real_mode_size + kernel_size];
    image[0x1F1] = setup_sects;
    image[0x202..0x206].copy_from_slice(&HDRS_MAGIC.to_le_bytes());
    image[0x206..0x208].copy_from_slice(&0x020Fu16.to_le_bytes());
    image[0x211] = 0x01; // LOADED_HIGH
                         // Fill kernel payload with a pattern
    for (i, byte) in image[real_mode_size..].iter_mut().enumerate() {
        *byte = (i & 0xFF) as u8;
    }
    image
}

#[test]
fn test_parse_bzimage_header() {
    let image = make_test_bzimage(4, 4096);
    let header = parse_bzimage(&image).expect("parse should succeed");
    assert_eq!(header.protocol_version, 0x020F);
    assert_eq!(header.setup_sects, 4);
    assert_eq!(header.kernel_offset, 5 * 512); // (4+1) * 512
    assert_eq!(header.kernel_size, 4096);
}

#[test]
fn test_parse_bzimage_rejects_non_bzimage() {
    let image = vec![0u8; 4096]; // all zeros, no HdrS magic
    assert!(parse_bzimage(&image).is_err());
}

#[test]
fn test_parse_bzimage_various_setup_sects() {
    for sects in [1u8, 2, 4, 8, 16, 32] {
        let image = make_test_bzimage(sects, 1024);
        let header = parse_bzimage(&image)
            .unwrap_or_else(|e| panic!("parse with {} sects failed: {}", sects, e));
        assert_eq!(header.setup_sects, sects);
        assert_eq!(header.kernel_offset, (sects as usize + 1) * 512);
    }
}
