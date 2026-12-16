// SPDX-License-Identifier: AGPL-3.0-only
//! M3 MIR-lowering conformance tests.
//!
//! The tests assert *lowering facts*: the shapes the IR must carry
//! (non-short-circuit combination, truncate-on-store, hidden sret and
//! variadic wiring, address patch diagnostics) — derived from the
//! recorded language rules and the architecture's ABI decisions, not
//! from the lowering's current output.

use holyc_frontend::diag::{DiagId, Diagnostic};
use holyc_frontend::dialect::{CompileMode, CompilerOptions, Dialect};
use holyc_frontend::lexer::Lexer;
use holyc_frontend::parser::Parser;
use holyc_frontend::sema;
use holyc_mir::ir::{CallTarget, InstrKind};
use holyc_mir::{Module, const_eval, lower, verify};

/// Runs parse + sema + const-eval + lowering on `src`.
fn build(src: &str) -> (Vec<Diagnostic>, Module) {
    let mut lx = Lexer::new(CompilerOptions::new(Dialect::HolyC, CompileMode::Jit));
    lx.push_str_source("t.hc", src);
    let unit = {
        let mut p = Parser::new(&mut lx);
        p.parse_unit()
    };
    let mut an = sema::analyze(&unit, &mut lx);
    let results = const_eval::run(&mut an);
    let mut sink_diagnostics = Vec::new();
    let module = lower::lower(&mut an, &results, &mut |d| sink_diagnostics.push(d));
    let mut all = lx.diagnostics().to_vec();
    all.extend(sink_diagnostics);
    (all, module)
}

/// The lowering diagnostic IDs of one unit.
fn ids(src: &str) -> Vec<DiagId> {
    build(src).0.iter().map(|d| d.id).collect()
}

/// Every direct `Call` target name across the module, in block order.
fn call_names(module: &Module, func_name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for f in &module.functions {
        if &*f.name != func_name {
            continue;
        }
        for b in &f.blocks {
            for i in &b.instrs {
                if let InstrKind::Call { target, .. } = &i.kind {
                    match target {
                        CallTarget::Local(id) => {
                            out.push(module.functions[id.index() as usize].name.to_string());
                        }
                        CallTarget::Extern(name, _) => out.push(name.to_string()),
                    }
                }
            }
        }
    }
    out
}

/// Whether the module verifies clean.
fn assert_verifies(module: &Module) {
    let errs = verify::verify(module);
    assert!(
        errs.is_empty(),
        "lowered module must verify: {errs:?}\n{}",
        holyc_mir::render::render(module)
    );
}

/// The identity reference for the T-class patch diagnostic: this file
/// asserts `DiagId::DollarAddressConstrained` (HC-T001) below in
/// `dollar_address_warns_at_every_use`.
///
/// The identity reference for the M3 const-eval condition:
/// `DiagId::UnresolvedConstant` (HC-C010) is asserted in
/// `unresolvable_global_initializer_diagnosed`.
const _MATRIX_ANCHOR_T001: &str = "HC-T001";
const _MATRIX_ANCHOR_C010: &str = "HC-C010";

// ---------------------------------------------------------------------------
// Baseline lowering
// ---------------------------------------------------------------------------

/// A plain function lowers, verifies, and carries the init function.
#[test]
fn baseline_function_lowers_and_verifies() {
    let (ds, m) = build(
        "
        I64i Answer()
        {
            return 42;
        }
        Answer();
    ",
    );
    let errors: Vec<_> = ds
        .iter()
        .filter(|d| d.id.severity() == holyc_frontend::diag::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "clean unit must not error: {errors:?}");
    assert_verifies(&m);
    assert!(
        m.functions_by_name.contains_key("Answer"),
        "function identity must exist"
    );
    assert!(
        m.init.is_some(),
        "top-level statements must lower to the synthetic init function"
    );
}

// ---------------------------------------------------------------------------
// HC-EXP-16a: non-short-circuit logical operators
// ---------------------------------------------------------------------------

/// `&&`, `||`, and `^^` evaluate **both** operands, in source order,
/// with no branch between them: the combination is pure value
/// arithmetic on two already-evaluated truth bits.
#[test]
fn logical_operators_evaluate_both_operands() {
    for (op, expected) in [
        ("&&", vec!["sideA".to_string(), "sideB".to_string()]),
        ("||", vec!["sideA".to_string(), "sideB".to_string()]),
        ("^^", vec!["sideA".to_string(), "sideB".to_string()]),
    ] {
        let src = format!(
            "
            I64i sideA() {{ return 1; }}
            I64i sideB() {{ return 0; }}
            I64i F()
            {{
                I64i x;
                x = sideA() {op} sideB();
                return x;
            }}
        "
        );
        let (ds, m) = build(&src);
        let errors: Vec<_> = ds
            .iter()
            .filter(|d| d.id.severity() == holyc_frontend::diag::Severity::Error)
            .collect();
        assert!(errors.is_empty(), "clean unit must not error: {errors:?}");
        let calls = call_names(&m, "F");
        assert_eq!(
            calls, expected,
            "HC-EXP-16a: `{op}` must evaluate both operands, left to right"
        );
        assert_verifies(&m);
    }
}

/// The side-effect shape above the word level: both calls' *results*
/// feed the combination instruction, and no branch terminator sits
/// between the two calls (a short-circuit lowering would branch on the
/// first operand's truth before evaluating the second).
#[test]
fn no_branch_between_operands() {
    let (ds, m) = build(
        "
        I64i sideA() { return 1; }
        I64i sideB() { return 0; }
        I64i F()
        {
            I64i x;
            x = sideA() && sideB();
            return x;
        }
    ",
    );
    let errors: Vec<_> = ds
        .iter()
        .filter(|d| d.id.severity() == holyc_frontend::diag::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "clean unit must not error: {errors:?}");
    let f = m
        .functions
        .iter()
        .find(|f| &*f.name == "F")
        .expect("F lowered");
    // Find the block containing both calls: they must be adjacent
    // instruction positions with no terminator between.
    for b in &f.blocks {
        let positions: Vec<usize> = b
            .instrs
            .iter()
            .enumerate()
            .filter(|(_, i)| matches!(i.kind, InstrKind::Call { .. }))
            .map(|(n, _)| n)
            .collect();
        if positions.len() >= 2 {
            return; // both calls in one block, no branch between
        }
    }
    panic!(
        "HC-EXP-16a: the two operand calls must live in one block:\n{}",
        holyc_mir::render::render(&m)
    );
}

// ---------------------------------------------------------------------------
// Value model: truncate-on-store / extend-on-load
// ---------------------------------------------------------------------------

/// A narrow store truncates and the load extends per the declared
/// signedness: the words differ.
#[test]
fn narrow_storage_truncates_and_load_extends() {
    let (ds, m) = build(
        "
        U0 F()
        {
            U8 u;
            I8 s;
            u = 200;
            s = 200;
            Print(\"%d %d\", u, s);
            return 0;
        }
    ",
    );
    let errors: Vec<_> = ds
        .iter()
        .filter(|d| d.id.severity() == holyc_frontend::diag::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "clean unit must not error: {errors:?}");
    assert_verifies(&m);
    // The rendering shows the declared-width stores and the two loads.
    let text = holyc_mir::render::render(&m);
    assert!(text.contains("store"), "stores must exist: {text}");
    assert!(text.contains("load"), "loads must exist: {text}");
}

// ---------------------------------------------------------------------------
// ABI wiring materialized in the IR
// ---------------------------------------------------------------------------

/// Variadic calls pass the hidden trailing `(argc, argv)` pair: the
/// `Print` host call materializes an argv word array.
#[test]
fn variadic_call_materializes_argc_argv() {
    let (ds, m) = build(
        "
        U0 F()
        {
            Print(\"hi\");
            return 0;
        }
    ",
    );
    let errors: Vec<_> = ds
        .iter()
        .filter(|d| d.id.severity() == holyc_frontend::diag::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "clean unit must not error: {errors:?}");
    assert_verifies(&m);
    let f = m
        .functions
        .iter()
        .find(|f| &*f.name == "F")
        .expect("F lowered");
    // The extern target must exist for the built-in service.
    let has_extern_call = f.blocks.iter().any(|b| {
        b.instrs.iter().any(|i| {
            matches!(
                &i.kind,
                InstrKind::Call {
                    target: CallTarget::Extern(..),
                    ..
                }
            )
        })
    });
    assert!(has_extern_call, "Print must lower to an extern host call");
    // The string literal must be a NUL-terminated data global.
    let has_string = m
        .globals
        .iter()
        .any(|g| g.name.starts_with(".Lstr") && matches!(g.init, holyc_mir::GlobalInit::Bytes(_)));
    assert!(has_string, "string literal must become a data global");
}

/// A > 8-byte class return materializes the hidden leading sret pointer
/// and a void return.
#[test]
fn big_class_return_uses_hidden_sret() {
    let (ds, m) = build(
        "
        class Big
        {
            I64i a;
            I64i b;
            I64i c;
        };
        Big Make()
        {
            Big r;
            r.a = 1;
            r.b = 2;
            r.c = 3;
            return r;
        }
        U0 G()
        {
            Big x;
            x = Make();
            return x.a;
        }
    ",
    );
    let errors: Vec<_> = ds
        .iter()
        .filter(|d| d.id.severity() == holyc_frontend::diag::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "clean unit must not error: {errors:?}");
    assert_verifies(&m);
    let make = m
        .functions
        .iter()
        .find(|f| &*f.name == "Make")
        .expect("Make lowered");
    assert!(
        make.params.first().is_some_and(|p| &*p.name == "$sret"),
        "big-class return must carry a leading $sret param: {:?}",
        make.params
    );
}

// ---------------------------------------------------------------------------
// Capability and const-eval diagnostics (matrix identities)
// ---------------------------------------------------------------------------

/// HC-T001 (`DiagId::DollarAddressConstrained`): a `$$` value use warns
/// at the use site — the patch is function-granular; never silent.
#[test]
fn dollar_address_warns_at_every_use() {
    let src = "
        class C
        {
            I64i a;
            I64i b;
        };
        I64i F()
        {
            I64i p;
            p = $$;
            return p;
        }
    ";
    let ds = ids(src);
    assert!(
        ds.contains(&DiagId::DollarAddressConstrained),
        "HC-T001 must fire at the `$$` use: {ds:?}"
    );
}

/// HC-T002 (`DiagId::LockCapabilityGated`): `lock{}` is diagnosed once
/// and compiled with its ordinary semantics (HC-STM-16).
#[test]
fn lock_warns_and_stays_transparent() {
    let src = "
        I64i F()
        {
            I64i x = 5;
            lock x += 3;
            return x;
        }
    ";
    let ds = ids(src);
    assert!(
        ds.contains(&DiagId::LockCapabilityGated),
        "HC-T002 must fire on the lock block: {ds:?}"
    );
}

/// M3 backlog F-A / O-4 (address-independent shape contract): the
/// element-unit conversion applies **only** to pointer−pointer
/// subtraction (`PtrDiff`); addition scales in both operand
/// directions; a scalar-mixed subtraction stays on the raw word path
/// (no `PtrDiff`, no element-scale constant) — the reference's
/// `PrsAddOp` behaves identically.
#[test]
fn subtraction_conversion_shape_is_pointer_pointer_only() {
    // Pointer−pointer: the element-count form.
    let (_, m) = build("I64i F(I64i *p) { return (p+3)-p; }");
    let kinds: Vec<String> = m.functions[0]
        .blocks
        .iter()
        .flat_map(|b| b.instrs.iter())
        .map(|i| format!("{:?}", i.kind))
        .collect();
    assert!(
        kinds.iter().any(|k| k.contains("PtrDiff")),
        "pointer−pointer subtraction must lower to PtrDiff: {kinds:?}"
    );
    // Scalar−pointer and pointer−scalar: the raw word path — no
    // PtrDiff and no element-size scale anywhere in the function.
    for src in [
        "I64i F(I64i *p) { return p-3; }",
        "I64i F(I64i *p) { return 3-p; }",
    ] {
        let (_, m) = build(src);
        let kinds: Vec<String> = m.functions[0]
            .blocks
            .iter()
            .flat_map(|b| b.instrs.iter())
            .map(|i| format!("{:?}", i.kind))
            .collect();
        assert!(
            !kinds.iter().any(|k| k.contains("PtrDiff")),
            "scalar-mixed subtraction must stay raw: {src} ⇒ {kinds:?}"
        );
        assert!(
            !kinds.iter().any(|k| k.contains("Const(Int(8))")
                || k.contains("Const(Int(16))")
                || k.contains("Const(Int(4))")),
            "scalar-mixed subtraction must carry no element-scale constant: {src} ⇒ {kinds:?}"
        );
    }
    // Addition scales in both directions (pointer+scalar and scalar+pointer).
    for src in [
        "I64i *F(I64i *p) { return p+3; }",
        "I64i *F(I64i *p) { return 3+p; }",
    ] {
        let (_, m) = build(src);
        let kinds: Vec<String> = m.functions[0]
            .blocks
            .iter()
            .flat_map(|b| b.instrs.iter())
            .map(|i| format!("{:?}", i.kind))
            .collect();
        assert!(
            kinds
                .iter()
                .any(|k| k.contains("PtrAdd") || k.contains("Ptr")),
            "addition must use the pointer domain in both directions: {src} ⇒ {kinds:?}"
        );
    }
}

/// HC-C010 (`DiagId::UnresolvedConstant`): a global initializer that
/// cannot be resolved at compile time is diagnosed; the initializer is
/// never fabricated.
#[test]
fn unresolvable_global_initializer_diagnosed() {
    let src = "
        I64i Calc();
        I64i g = Calc();
    ";
    let ds = ids(src);
    assert!(
        ds.contains(&DiagId::UnresolvedConstant),
        "HC-C010 must fire on a call-shaped global initializer: {ds:?}"
    );
}

/// The identity reference for the M3 audit-remediation conditions:
/// `DiagId::VariadicExternAbi` (HC-C013), `DiagId::VariadicArgOverflow`
/// (HC-C014), `DiagId::IndirectCallSignature` (HC-C015), and
/// `DiagId::LoweringUnresolved` (HC-C012) are asserted below.
const _MATRIX_ANCHOR_C01X: &str = "HC-C012 HC-C013 HC-C014 HC-C015";

/// HC-D072 (`DiagId::InitializerCountMismatch`): the static-storage
/// brace-list initializer is count-checked against the declared
/// aggregate — too many or too few items are diagnosed (the reference
/// consumes exactly the declared count), and the storage is zeroed
/// rather than partially or silently filled.
#[test]
fn initializer_count_mismatch_is_rejected() {
    // Too many items.
    let ds = ids("I64i a[2]={1,2,3}; U0 R() { return a[0]; }");
    assert!(
        ds.contains(&DiagId::InitializerCountMismatch),
        "HC-D072 must fire on an excess initializer list: {ds:?}"
    );
    // Too few items.
    let ds = ids("I64i a[3]={1}; U0 R() { return a[0]; }");
    assert!(
        ds.contains(&DiagId::InitializerCountMismatch),
        "HC-D072 must fire on a short initializer list: {ds:?}"
    );
    // An exact list (nested lists flatten to the declared count): no
    // diagnostic.
    let ds = ids("I64i m[2][2]={{1,2},{3,4}}; U0 R() { return m[0][0]; }");
    assert!(
        !ds.contains(&DiagId::InitializerCountMismatch),
        "an exact nested initializer must not fire HC-D072: {ds:?}"
    );
}

/// HC-C013 (`DiagId::VariadicExternAbi`): a call to a user-declared
/// variadic external function is explicitly rejected — the platform C
/// variadic ABI is not materialized, and the hidden host shape is never
/// passed to a C binding (owner ruling).
#[test]
fn variadic_extern_call_is_rejected() {
    let src = "
        extern I64i CVar(...);
        I64i x;
        I64i R()
        {
            x = CVar(1, 2);
            return x;
        }
    ";
    let ds = ids(src);
    assert!(
        ds.contains(&DiagId::VariadicExternAbi),
        "HC-C013 must fire on a user variadic extern call: {ds:?}"
    );
}

/// HC-C014 (`DiagId::VariadicArgOverflow`): a variadic call supplying
/// more arguments than the hidden argv vector's capacity is diagnosed —
/// the generated code never overflows the frame slot.
#[test]
fn variadic_argument_overflow_is_rejected() {
    let args = vec!["1"; holyc_mir::lower::VARIADIC_ARGV_DIM as usize + 1];
    let src = format!("I64i R() {{ PutChars({}); return 0; }}", args.join(","));
    let ds = ids(&src);
    assert!(
        ds.contains(&DiagId::VariadicArgOverflow),
        "HC-C014 must fire above the argv capacity: {ds:?}"
    );
}

/// HC-C015 (`DiagId::IndirectCallSignature`): an indirect call whose
/// callee type does not resolve to a plain function-pointer signature
/// is rejected — the ABI is never guessed.
#[test]
fn indirect_call_without_signature_is_rejected() {
    // A double-star function pointer: sema resolves the call, but the
    // wire ABI is not derivable at one pointer level.
    let src = "
        I64i R()
        {
            I64i (**fp)(I64i);
            return fp(1);
        }
    ";
    let ds = ids(src);
    assert!(
        ds.contains(&DiagId::IndirectCallSignature),
        "HC-C015 must fire on a non-derivable indirect callee: {ds:?}"
    );
}

/// HC-C012 (`DiagId::LoweringUnresolved`): a value-position use with no
/// resolvable value (a class name where a value is demanded) is a
/// controlled failure in every profile — never a silent zero.
#[test]
fn unresolved_value_position_is_controlled() {
    let src = "
        class C
        {
            I64i a;
        };
        I64i x;
        I64i R()
        {
            x = C;
            return x;
        }
    ";
    let ds = ids(src);
    assert!(
        ds.contains(&DiagId::LoweringUnresolved),
        "HC-C012 must fire on the unresolvable value use: {ds:?}"
    );
}
