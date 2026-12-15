// SPDX-License-Identifier: AGPL-3.0-only
//! Verifier totality over malformed input (M3 closure audit N-3).
//!
//! The public surface allows a consumer to assemble (or mutate into)
//! malformed MIR — out-of-range entry blocks, dangling type identities,
//! register identities beyond the table. The verifier's documented
//! contract is totality: every such input returns structured findings,
//! never a panic. These tests construct the auditor's malformed cases
//! through the public API only.

use holyc_frontend::diag::{FileId, Position, Span};
use holyc_mir::build::FnBuilder;
use holyc_mir::ir::{Const, InstrKind, IntBinOp, Module, Term, Value};
use holyc_mir::ty::{MirType, TypeCtx};

/// A deterministic synthetic span.
fn span() -> Span {
    Span::point(FileId(0), Position { line: 1, col: 1 })
}

/// A minimal well-formed module (the control): one function returning a
/// constant — verification must report nothing.
fn well_formed() -> Module {
    let mut m = Module::new();
    let i64t = m.types.intern(MirType::Int {
        bits: 64,
        signed: true,
    });
    let mut b = FnBuilder::new("ok".into(), span(), false, vec![]);
    b.set_ret(i64t);
    b.terminate(Term::Return {
        val: Some(Value::Const(Const::Int(0))),
    });
    m.functions.push(b.finish());
    m
}

#[test]
fn well_formed_module_verifies_clean() {
    let m = well_formed();
    let errs = holyc_mir::verify::verify(&m);
    assert!(errs.is_empty(), "control must be clean: {errs:?}");
}

#[test]
fn entry_block_beyond_table_is_reported_not_panicked() {
    // The auditor's case A: an entry identity smuggled from a builder
    // context, beyond the (truncated) block table.
    let mut m = Module::new();
    let i64t = m.types.intern(MirType::Int {
        bits: 64,
        signed: true,
    });
    let mut b = FnBuilder::new("f".into(), span(), false, vec![]);
    let extra = b.new_block();
    b.set_ret(i64t);
    b.terminate(Term::Return { val: None });
    b.activate(extra);
    b.terminate(Term::Return { val: None });
    let mut f = b.finish();
    f.blocks.truncate(1);
    f.entry = extra;
    m.functions.push(f);

    let errs = std::panic::catch_unwind(|| holyc_mir::verify::verify(&m))
        .expect("the verifier must not panic");
    assert!(
        errs.iter()
            .any(|e| e.message.contains("entry block") && e.message.contains("beyond")),
        "the out-of-range entry must be reported: {errs:?}"
    );
}

#[test]
fn dangling_type_identities_are_reported_not_panicked() {
    // The auditor's cases B/C: the module's type table replaced after
    // lowering — every TyId reference dangles.
    // The control function already carries typed identities (return
    // type, instruction results); replace the table wholesale so every
    // reference dangles.
    let mut m = well_formed();
    m.types = TypeCtx::new();

    let errs = std::panic::catch_unwind(|| holyc_mir::verify::verify(&m))
        .expect("the verifier must not panic");
    assert!(
        errs.iter()
            .any(|e| e.message.contains("not in the module's type table")),
        "the dangling identities must be reported: {errs:?}"
    );
}

#[test]
fn register_beyond_the_table_is_reported_not_panicked() {
    // A use whose register identity exceeds the (truncated) register
    // table — a foreign-context identity.
    let mut m = well_formed();
    let i64t = m.types.intern(MirType::Int {
        bits: 64,
        signed: true,
    });
    let mut b = FnBuilder::new("h".into(), span(), false, vec![]);
    b.set_ret(i64t);
    let r = b.emit1(
        span(),
        i64t,
        InstrKind::IntBin {
            op: IntBinOp::Add,
            signed: true,
            lhs: Value::Const(Const::Int(1)),
            rhs: Value::Const(Const::Int(2)),
        },
    );
    b.terminate(Term::Return { val: Some(r) });
    let mut f = b.finish();
    // Truncate the register table so the emitted result's identity is
    // beyond it (the instruction still USES/DEFINES it).
    f.vregs.clear();
    m.functions.push(f);

    let errs = std::panic::catch_unwind(|| holyc_mir::verify::verify(&m))
        .expect("the verifier must not panic");
    assert!(
        errs.iter().any(|e| e.message.contains("beyond")),
        "the out-of-table register must be reported: {errs:?}"
    );
}
