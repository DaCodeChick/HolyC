//! P3: scalar conversion operations needed by the permissive-typing model
//! (docs/01 §5.5): truncate-on-store, extend-on-load, bitcast, C float<->int,
//! shift signedness, popcnt.
//!
//! Semantics under test mirror HolyC documented behavior:
//! - storing I64 into an I32 lvalue truncates (low 32 bits);
//! - loading a 32-bit lvalue as I64 sign- or zero-extends per signedness;
//! - `bitcast` reinterprets F64 <-> I64 with no conversion;
//! - `fcvt_to_sint`/`fcvt_from_sint` are the C-style float<->int conversions;
//! - `>>` on signed values is arithmetic, on unsigned logical.
//!
//! Source-derived API facts used here (cranelift-codegen 0.135.11 generated
//! inst_builder docs): `sload32` = "load.i32 followed by sextend";
//! `uload32` zero-extends; `istore32` = "ireduce.i32 followed by store.i32".

use cranelift_codegen::ir::{
    types, InstBuilder, MemFlagsData, StackSlotData, StackSlotKind, Type,
};
use probe::{call_i64_i64, jitted1};

fn i64t() -> Type {
    Type::int(64).unwrap()
}
fn i32t() -> Type {
    Type::int(32).unwrap()
}
fn f64t() -> Type {
    types::F64
}

/// A 4-byte, 1-byte-aligned stack slot (models a packed HolyC lvalue).
fn slot4(b: &mut cranelift_frontend::FunctionBuilder) -> cranelift_codegen::ir::StackSlot {
    b.create_sized_stack_slot(StackSlotData::new(
        StackSlotKind::ExplicitSlot,
        4,
        0,
    ))
}

fn base_of(b: &mut cranelift_frontend::FunctionBuilder, s: cranelift_codegen::ir::StackSlot) -> probe_vT {
    b.ins().stack_addr(i64t(), s, 0)
}

type probe_vT = cranelift_codegen::ir::Value;

#[test]
fn conversions() {
    // Truncate-on-store + sign-extend-on-load: f(x) = (I64)(I32)x signed.
    let (m, addr) = jitted1(&[], "sext", |b, x| {
        let s = slot4(b);
        let base = base_of(b, s);
        b.ins().istore32(MemFlagsData::new(), x, base, 0);
        b.ins().sload32(MemFlagsData::new(), base, 0)
    });
    unsafe {
        assert_eq!(call_i64_i64(addr, 0x1_0000_0005), 5);
        assert_eq!(call_i64_i64(addr, -1), -1);
        assert_eq!(
            call_i64_i64(addr, 0xFFFF_FFFF_8000_0000u64 as i64),
            i32::MIN as i64
        );
    }
    drop(m);

    // Truncate-on-store + zero-extend-on-load: f(x) = (U64)(U32)x.
    let (m, addr) = jitted1(&[], "zext", |b, x| {
        let s = slot4(b);
        let base = base_of(b, s);
        b.ins().istore32(MemFlagsData::new(), x, base, 0);
        b.ins().uload32(MemFlagsData::new(), base, 0)
    });
    unsafe {
        assert_eq!(call_i64_i64(addr, -1), 0xFFFF_FFFF);
        assert_eq!(call_i64_i64(addr, 0x1_0000_0005), 5);
    }
    drop(m);

    // Generic load.i32 yields an I32-typed value; widening is explicit
    // (uextend zero-extends, sextend sign-extends) — IR-level fact pinned here.
    let (m, addr) = jitted1(&[], "load32z", |b, x| {
        let s = slot4(b);
        let base = base_of(b, s);
        let red = b.ins().ireduce(i32t(), x);
        b.ins().store(MemFlagsData::new(), red, base, 0);
        let v32 = b.ins().load(i32t(), MemFlagsData::new(), base, 0);
        b.ins().uextend(i64t(), v32)
    });
    unsafe {
        assert_eq!(call_i64_i64(addr, -1), 0xFFFF_FFFF);
    }
    drop(m);
    let (m, addr) = jitted1(&[], "load32s", |b, x| {
        let s = slot4(b);
        let base = base_of(b, s);
        let red = b.ins().ireduce(i32t(), x);
        b.ins().store(MemFlagsData::new(), red, base, 0);
        let v32 = b.ins().load(i32t(), MemFlagsData::new(), base, 0);
        b.ins().sextend(i64t(), v32)
    });
    unsafe {
        assert_eq!(call_i64_i64(addr, -1), -1);
    }
    drop(m);

    // Explicit uextend / sextend from I32 (register-only path).
    let (m, addr) = jitted1(&[], "uext", |b, x| {
        let reduced = b.ins().ireduce(i32t(), x);
        b.ins().uextend(i64t(), reduced)
    });
    unsafe {
        assert_eq!(call_i64_i64(addr, -1), 0xFFFF_FFFF);
    }
    drop(m);
    let (m, addr) = jitted1(&[], "sext2", |b, x| {
        let reduced = b.ins().ireduce(i32t(), x);
        b.ins().sextend(i64t(), reduced)
    });
    unsafe {
        assert_eq!(call_i64_i64(addr, -1), -1);
        assert_eq!(call_i64_i64(addr, 0x7FFF_FFFF), 0x7FFF_FFFF);
    }
    drop(m);

    // Shifts: signed vs unsigned right shift of the same bit pattern.
    let (m, addr) = jitted1(&[], "ishr", |b, x| {
        let one = b.ins().iconst(i64t(), 1);
        b.ins().sshr(x, one)
    });
    unsafe {
        assert_eq!(call_i64_i64(addr, -2), -1);
    }
    drop(m);
    let (m, addr) = jitted1(&[], "ushr", |b, x| {
        let one = b.ins().iconst(i64t(), 1);
        b.ins().ushr(x, one)
    });
    unsafe {
        assert_eq!(call_i64_i64(addr, -2), 0x7FFF_FFFF_FFFF_FFFFu64 as i64);
    }
    drop(m);

    // bitcast: F64 2.0 <-> I64 0x4000000000000000.
    let (m, addr) = jitted1(&[], "bc", |b, _x| {
        let f = b.ins().f64const(2.0f64);
        b.ins().bitcast(i64t(), MemFlagsData::new(), f)
    });
    unsafe {
        assert_eq!(call_i64_i64(addr, 0), 0x4000_0000_0000_0000u64 as i64);
    }
    drop(m);

    // F64 -> I64 truncates toward zero; I64 -> F64 exact for small ints.
    let (m, addr) = jitted1(&[], "f2i", |b, _x| {
        let f = b.ins().f64const(-3.7f64);
        let i = b.ins().fcvt_to_sint(i64t(), f);
        let back = b.ins().fcvt_from_sint(f64t(), i);
        b.ins().bitcast(i64t(), MemFlagsData::new(), back)
    });
    unsafe {
        assert_eq!(call_i64_i64(addr, 0), (-3.0f64).to_bits() as i64);
    }
    drop(m);

    // popcnt executes as a native instruction on aarch64 (baseline feature).
    let (m, addr) = jitted1(&[], "pc", |b, x| b.ins().popcnt(x));
    unsafe {
        assert_eq!(call_i64_i64(addr, 0xFF), 8);
        assert_eq!(call_i64_i64(addr, -1), 64);
    }
    drop(m);
}
