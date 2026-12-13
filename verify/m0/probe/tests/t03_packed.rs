//! P2: packed / unaligned memory access — HolyC classes are packed, so
//! 32-bit and 16-bit fields legally sit at odd-byte offsets.
//!
//! Verifies that Cranelift IR expresses unaligned accesses (empty MemFlags,
//! i.e. no alignment guarantee) and that they execute correctly on the host
//! (aarch64 tolerates unaligned scalar access in hardware).

use cranelift_codegen::ir::{InstBuilder, MemFlagsData, Type};
use probe::{call_i64_i64, jitted1};

fn i64t() -> Type {
    Type::int(64).unwrap()
}

/// `f(buf)`: treat `buf` as a packed HolyC object:
/// - store I64 0x1122334455667788 at offset 0;
/// - a packed "class" { U8 tag=0xAB at offset 1; I32 val=0xDEADBEEF at offset 5 }
///   (both deliberately unaligned for their types);
/// - reload tag and val, return `(sext(val) << 8) | tag`.
#[test]
fn packed_unaligned_roundtrip() {
    let (m, addr) = jitted1(&[], "packed", |b, buf| {
        let cookie = b.ins().iconst(i64t(), 0x1122_3344_5566_7788u64 as i64);
        // Plain 8-byte store at offset 0.
        b.ins().store(MemFlagsData::new(), cookie, buf, 0);
        // Unaligned I32 store at offset 9 (odd address for a 4-byte type).
        let deadbeef = b.ins().iconst(i64t(), 0xDEAD_BEEF); // istore32 truncates internally
        b.ins().istore32(MemFlagsData::new(), deadbeef, buf, 9);
        // Unaligned U8 store at offset 13.
        let tag = b.ins().iconst(Type::int(8).unwrap(), 0xAB);
        b.ins().store(MemFlagsData::new(), tag, buf, 13);
        // Reload: unaligned I32 at offset 9 (zero-extended load).
        let val = b.ins().uload32(MemFlagsData::new(), buf, 9);
        // Reload: U8 at offset 13, zero-extended.
        let t = b.ins().uload8(i64t(), MemFlagsData::new(), buf, 13);
        let shifted = b.ins().ishl_imm_s(val, 8);
        b.ins().bor(shifted, t)
    });
    let mut buf = [0x5Au8; 32];
    let out = unsafe { call_i64_i64(addr, buf.as_ptr() as i64) };
    assert_eq!(out, (0xDEAD_BEEF << 8) | 0xAB);
    // The cookie store landed at offset 0..8.
    assert_eq!(u64::from_ne_bytes(buf[0..8].try_into().unwrap()), 0x1122_3344_5566_7788);
    drop(m);
}

/// Odd-offset I16 roundtrip through a generic load/store pair.
#[test]
fn unaligned_i16() {
    let (m, addr) = jitted1(&[], "i16", |b, buf| {
        let v = b.ins().iconst(Type::int(16).unwrap(), 0x1234);
        b.ins().store(MemFlagsData::new(), v, buf, 3);
        let back = b.ins().uload16(i64t(), MemFlagsData::new(), buf, 3);
        back
    });
    let mut buf = [0u8; 32];
    let out = unsafe { call_i64_i64(addr, buf.as_mut_ptr() as i64) };
    assert_eq!(out, 0x1234);
    drop(m);
}
