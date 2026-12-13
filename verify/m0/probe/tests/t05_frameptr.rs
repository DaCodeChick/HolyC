//! P5/P8: frame-pointer representation is a target knob, not a frontend
//! assumption (docs/01 §7.3/§8.1: FP prologues everywhere, backing `Caller(i)`
//! and asm-island stubs).
//!
//! Verifies the machine-scope `preserve_frame_pointers` setting produces
//! standard FP prologues on aarch64 (host, executed) and x86-64 (cross
//! codegen; bytes inspected, not executed), and that the default (false)
//! omits them.

use cranelift_codegen::settings::Configurable as _;
use probe::{call_i64_i64, jit_identity, jit_module};

fn first_bytes(addr: *const u8, n: usize) -> Vec<u8> {
    unsafe { std::slice::from_raw_parts(addr, n).to_vec() }
}

/// aarch64 `stp x29, x30, [sp, #-16]!` encodes as words 0xa9bf7bfd / 0xd65f03c0
/// for a bare identity; with a preserved FP we expect the stp pair first.
#[test]
fn frame_pointer_prologue_aarch64() {
    if cfg!(target_arch = "aarch64") {
        let mut on = jit_module(&[("preserve_frame_pointers", "true")]);
        let (_, addr_on) = jit_identity(&mut on, "fp_on");
        let bytes_on = first_bytes(addr_on, 16);
        let mut off = jit_module(&[("preserve_frame_pointers", "false")]);
        let (_, addr_off) = jit_identity(&mut off, "fp_off");
        let bytes_off = first_bytes(addr_off, 16);

        // stp x29, x30, [sp, #-16]!  =>  fd 7b bf a9 (observed at offset 4,
        // after an initial TPIDR_EL0 load; presence in the prologue is the
        // property under test, not its position).
        let fp_stp = [0xfd, 0x7b, 0xbf, 0xa9];
        assert!(
            bytes_on.windows(4).any(|w| w == fp_stp),
            "expected FP prologue (stp x29,x30,[sp,#-16]!) with preserve_frame_pointers=true, got {bytes_on:02X?}"
        );
        assert!(
            !bytes_off.windows(4).any(|w| w == fp_stp),
            "unexpected FP prologue with preserve_frame_pointers=false, got {bytes_off:02X?}"
        );
        // Executed sanity: the FP-preserving build still computes.
        assert_eq!(unsafe { call_i64_i64(addr_on, 99) }, 99);
    }
}

/// x86-64 cross codegen: `push rbp; mov rbp, rsp` = 55 48 89 e5 (or an
/// equivalent sub rsp form). We only assert the classic prologue appears.
#[test]
fn frame_pointer_prologue_x86_64_cross_codegen() {
    let mut fb = cranelift_codegen::settings::builder();
    fb.set("preserve_frame_pointers", "true").unwrap();
    let isa = cranelift_codegen::isa::lookup_by_name("x86_64-unknown-linux-gnu")
        .expect("x86_64 lookup")
        .finish(cranelift_codegen::settings::Flags::new(fb))
        .expect("x86_64 finish");
    let mut builder = cranelift_jit::JITBuilder::with_isa(
        isa,
        cranelift_module::default_libcall_names(),
    );
    let mut module = cranelift_jit::JITModule::new(builder);
    let (_, addr) = jit_identity(&mut module, "fp_x64");
    let bytes = first_bytes(addr, 16);
    // push rbp; mov rbp, rsp
    let classic = [0x55u8, 0x48, 0x89, 0xe5];
    assert!(
        bytes.starts_with(&classic) || bytes.windows(4).any(|w| w == classic),
        "expected x86-64 FP prologue (55 48 89 e5) in {bytes:02X?}"
    );
}
