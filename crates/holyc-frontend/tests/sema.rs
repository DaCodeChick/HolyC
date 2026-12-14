// SPDX-License-Identifier: AGPL-3.0-only
//! M2 semantic-analysis conformance tests.
//!
//! Every test asserts *independently derived* expectations: the gate
//! definitions in `research/holyc/conformance/` (HC-TYP/HC-FUN/HC-EXP/
//! HC-ERR) and the reference behavior they cite, not the analyzer's
//! current output. Adversarial cases (near-miss diagnostics, suppression,
//! permissive fallbacks) sit alongside the positive gates.

use holyc_frontend::diag::{Arg, DiagId, Diagnostic, Severity};
use holyc_frontend::dialect::{CompileMode, CompilerOptions, Dialect};
use holyc_frontend::lexer::Lexer;
use holyc_frontend::parser::Parser;
use holyc_frontend::sema::{self, Analysis, Linkage};

/// Runs parse + sema on `src`, returning the diagnostics and the
/// analyzer's query result.
fn analyze_with<T>(
    src: &str,
    mode: CompileMode,
    f: impl FnOnce(&mut Analysis) -> T,
) -> (Vec<Diagnostic>, T) {
    let mut lx = Lexer::new(CompilerOptions::new(Dialect::HolyC, mode));
    lx.push_str_source("t.hc", src);
    let unit = {
        let mut p = Parser::new(&mut lx);
        p.parse_unit()
    };
    let mut an = sema::analyze(&unit, &mut lx);
    let t = f(&mut an);
    (lx.diagnostics().to_vec(), t)
}

/// The diagnostics of one unit (JIT mode: the mode of the driver's
/// semantic lane).
fn diags(src: &str) -> Vec<Diagnostic> {
    analyze_with(src, CompileMode::Jit, |_| ()).0
}

/// The formatted diagnostic IDs in emission order.
fn ids(src: &str) -> Vec<String> {
    diags(src).iter().map(|d| d.id.formatted()).collect()
}

/// Asserts the exact ordered diagnostic-ID list.
fn expect_ids(src: &str, want: &[DiagId]) {
    let want: Vec<String> = want.iter().map(|d| d.formatted()).collect();
    let got = ids(src);
    assert_eq!(got, want, "source:\n{src}");
}

/// The single diagnostic for `src` (panics with the list otherwise).
fn one(src: &str) -> Diagnostic {
    let mut d = diags(src);
    assert_eq!(
        d.len(),
        1,
        "expected exactly one diagnostic, got {d:?} for:\n{src}"
    );
    d.pop().expect("length checked")
}

// ---------------------------------------------------------------------------
// HC-TYP: types, classes, layout goldens
// ---------------------------------------------------------------------------

/// HC-TYP-01/02/04: `I64i`-family spellings resolve; the plain kernel
/// names (`I64`, `U64`, `F32`) are *not* language built-ins (they are
/// embedder-declared unions in the reference), so a declaration using one
/// reports the missing type name.
#[test]
fn hc_typ_01_builtin_spellings() {
    expect_ids("I64i x;", &[]);
    expect_ids("U0 u;", &[]);
    expect_ids("I64 x;", &[DiagId::ExpectedType]);
    expect_ids("U64 x;", &[DiagId::ExpectedType]);
    expect_ids("F32 x;", &[DiagId::ExpectedType]);
}

/// HC-TYP-02/09/10: packed class layout — no alignment padding; member
/// offsets and the class size are compile-time facts.
#[test]
fn hc_typ_09_packed_layout_golden() {
    let src = "class A { U8 a; I64i b; U8 c; };";
    let (_, an) = analyze_with(src, CompileMode::Jit, |an| {
        (
            an.class_size("A"),
            an.offset_path("A", &["b".to_string()]),
            an.offset_path("A", &["c".to_string()]),
        )
    });
    assert_eq!(an.0, Some(10), "1 + 8 + 1 packed, no padding");
    assert_eq!(an.1, Some(1), "member b sits at offset 1");
    assert_eq!(an.2, Some(9));
    expect_ids(src, &[]);
}

/// HC-TYP-18 (`$$=` offset operator): the explicit offset applies to the
/// *next* member; the automatic offset resumes from there.
#[test]
fn hc_typ_18_dollar_offset_golden() {
    let src = "class A { U8 a; $$=4; U8 b; $$=1; U8 c; };";
    let (_, an) = analyze_with(src, CompileMode::Jit, |an| {
        (
            an.offset_path("A", &["a".to_string()]),
            an.offset_path("A", &["b".to_string()]),
            an.offset_path("A", &["c".to_string()]),
            an.class_size("A"),
        )
    });
    assert_eq!(an.0, Some(0));
    assert_eq!(an.1, Some(4), "$$=4 moves the next member to offset 4");
    assert_eq!(an.2, Some(1), "$$=1 moves the next member back to 1");
    assert_eq!(an.3, Some(5), "size follows the furthest member end (4+1)");
    expect_ids(src, &[]);
}

/// HC-TYP-08 + inherited layout: derived members start after the base;
/// multi-level member paths resolve through the chain (HC-TYP-11).
#[test]
fn hc_typ_08_inherited_layout_golden() {
    let src = "class B { U8 x; }; class C : B { I64i y; }; class D { C c; };";
    let (_, an) = analyze_with(src, CompileMode::Jit, |an| {
        (
            an.class_size("B"),
            an.class_size("C"),
            an.offset_path("C", &["x".to_string()]),
            an.offset_path("C", &["y".to_string()]),
            an.offset_path("D", &["c".to_string(), "y".to_string()]),
            an.class_size("D"),
        )
    });
    assert_eq!(an.0, Some(1));
    assert_eq!(an.1, Some(9), "base size 1 + derived member 8");
    assert_eq!(an.2, Some(0), "base member keeps its offset");
    assert_eq!(an.3, Some(1), "derived member starts after the base");
    assert_eq!(an.4, Some(1), "multi-level path folds the intermediate");
    assert_eq!(an.5, Some(9));
    expect_ids(src, &[]);
}

/// HC-TYP-17 (`union`): union layout is unsupported — the declaration is
/// catalogued and the union carries no members.
#[test]
fn hc_typ_17_union_unsupported() {
    let d = one("union U { U8 a; I64i b; };");
    assert_eq!(d.id, DiagId::StaticUnionUnsupported);
    assert_eq!(d.severity(), Severity::Error);
    // The record exists with zero size and no members.
    let (_, an) = analyze_with("union U { U8 a; };", CompileMode::Jit, |an| {
        an.class_size("U")
    });
    assert_eq!(an, Some(0));
}

/// HC-TYP-07/10/14/19: `sizeof`/`offset` surface and array dimensions.
#[test]
fn hc_typ_sizeof_offset_expressions() {
    let src = "class A { U8 a; I64i b; U8 arr[4]; }; \
               I64i g; \
               U0 f() { \
                 sizeof(A); \
                 sizeof(A.b); \
                 sizeof(A*); \
                 sizeof(g); \
                 offset(A.b); \
               }";
    expect_ids(src, &[]);
    let (_, an) = analyze_with("class A { U8 a; U8 arr[4]; };", CompileMode::Jit, |an| {
        (
            an.sizeof_path("A", &[], 0),
            an.sizeof_path("A", &["arr".to_string()], 0),
            an.sizeof_path("A", &[], 1),
        )
    });
    assert_eq!(an.0, Some(5));
    assert_eq!(an.1, Some(4), "array member: 4 bytes");
    assert_eq!(an.2, Some(8), "starred sizeof is pointer-sized");
}

/// HC-TYP-11 (adversarial): unknown members and non-class paths are
/// catalogued, not silently accepted.
#[test]
fn hc_typ_adversarial_member_errors() {
    expect_ids(
        "class A { U8 a; }; U0 f() { sizeof(A.z); }",
        &[DiagId::UnknownMember],
    );
    expect_ids("I64i g; U0 f() { sizeof(g.z); }", &[DiagId::NotAClass]);
    expect_ids(
        "class A { U8 a; }; U0 f() { offset(A); }",
        &[DiagId::OffsetNeedsDotMember],
    );
    // sizeof operand paths are dot-only at parse level (`p->a` is not a
    // sizeof operand); a class-instance member path resolves.
    expect_ids("class A { U8 a; }; A p; U0 f() { sizeof(p.a); }", &[]);
}

/// HC-TYP-12 (adversarial): a non-positive explicit array dimension is
/// invalid; an unspecified `[]` stays unspecified without error.
#[test]
fn hc_typ_array_dimensions() {
    expect_ids("I64i a[0];", &[DiagId::InvalidArraySize]);
    expect_ids("I64i a[-1];", &[DiagId::InvalidArraySize]);
    expect_ids("I64i a[];", &[]);
    expect_ids("I64i a[1+1];", &[]);
}

/// HC-TYP-22: sema reinterprets `x(Type)` calls whose callee is a type
/// name; a value symbol of the same name wins (a real call).
#[test]
fn hc_typ_22_reinterpret_cast() {
    expect_ids("class A { U8 a; }; U0 f(A a) { a(I64i); }", &[]);
    expect_ids("class A { U8 a; }; U0 A() { } U0 f() { A(); }", &[]);
    // Calling an unresolved name is an expression-level violation, not a
    // cast: IllegalForwardRef (HC-D012).
    expect_ids("U0 f() { zz(); }", &[DiagId::IllegalForwardRef]);
}

/// HC-TYP-15: member metadata (`format "..."`) is recorded and never
/// diagnosed.
#[test]
fn hc_typ_15_member_metadata() {
    expect_ids("class A { U8 b format \"x\"; };", &[]);
}

// ---------------------------------------------------------------------------
// HC-FUN: functions, signatures, linkage
// ---------------------------------------------------------------------------

/// HC-FUN-03/HC-EXP-14: default arguments and empty argument slots.
#[test]
fn hc_fun_03_default_args() {
    // `f(,3)` skips a *required* parameter: CallArgumentCount.
    // `f(1,,,)` supplies an empty slot beyond the declaration: also
    // CallArgumentCount.
    expect_ids(
        "I64i f(I64i a, I64i b=5, I64i c=6); \
         U0 g() { f(1); f(1,2); f(1,2,3); f(,3); f(1,,,); }",
        &[DiagId::CallArgumentCount, DiagId::CallArgumentCount],
    );
}

/// HC-FUN-16 (adversarial): too many arguments for a fixed declaration;
/// a variadic declaration absorbs the extras.
#[test]
fn hc_fun_16_too_many_args() {
    expect_ids(
        "I64i f(I64i a); U0 g() { f(1,2); }",
        &[DiagId::CallArgumentCount],
    );
    expect_ids("I64i f(I64i a, ...); U0 g() { f(1,2,3); }", &[]);
}

/// HC-TYP-16: `lastclass` is a default-argument keyword (the method-self
/// convention); declarations using it are clean.
#[test]
fn hc_typ_16_lastclass() {
    expect_ids("class K { U8 a; }; U0 m(K *k, I64i x=lastclass);", &[]);
}

/// HC-FUN-17/HC-EXP-15: variadic functions materialize `argc`/`argv`.
#[test]
fn hc_fun_17_variadics() {
    expect_ids("I64i v(I64i a, ...) { return argc+argv[0]; }", &[]);
    // Without a variadic declaration, argc/argv do not exist.
    expect_ids("U0 f() { argc; }", &[DiagId::IllegalForwardRef]);
}

/// HC-FUN-21: a value-returning function that may complete without a
/// value warns; a no-value function returning a value warns the other
/// way; the permissive fallback never cascades.
#[test]
fn hc_fun_21_return_warnings() {
    expect_ids("I64i f() { I64i x=1; return x+1; }", &[]);
    expect_ids(
        "I64i f() { I64i x=1; }",
        &[DiagId::UnusedLocalVariable, DiagId::MissingReturnValue],
    );
    expect_ids("U0 f() { return 5; }", &[DiagId::UnnecessaryReturnValue]);
    expect_ids("U0 f() { }", &[]);
    // An unresolved return type is the permissive fallback: no warning
    // cascade.
    expect_ids("ZZ f() { }", &[DiagId::ExpectedType]);
}

/// HC-FUN-09 + no_warn: lexical scopes, lvalue/addressability checks,
/// and unused-local warnings with `no_warn` suppression.
#[test]
fn hc_fun_09_scopes_and_no_warn() {
    // Assignment to a literal: not assignable (HC-EXP-12).
    expect_ids("U0 f() { 5 = 3; }", &[DiagId::NotAssignable]);
    // `&` of a non-addressable value (HC-EXP-13).
    expect_ids("U0 f() { &5; }", &[DiagId::NotAddressable]);
    // Indexing a scalar ("Not array or ptr").
    expect_ids("I64i g; U0 f() { g[0]; }", &[DiagId::NotIndexable]);
    // Unused local warns; `no_warn` suppresses it.
    expect_ids("U0 f() { I64i x; }", &[DiagId::UnusedLocalVariable]);
    expect_ids("U0 f() { I64i x; no_warn x; x=1; }", &[]);
    // no_warn on an unknown name is itself undefined (HC-D058).
    expect_ids("U0 f() { no_warn zz; }", &[DiagId::UndefinedIdentifier]);
    // Inner-block variables shadow; the inner one still warns when
    // unused (shadowing does not suppress the check).
    expect_ids("I64i f() { I64i x=1; { I64i x=2; x+=1; } return x; }", &[]);
    expect_ids(
        "I64i f() { I64i x=1; { I64i x=2; } return x; }",
        &[DiagId::UnusedLocalVariable],
    );
}

/// HC-EXP: unresolved identifiers in expressions are forward-reference
/// violations, and analysis continues permissively.
#[test]
fn hc_exp_forward_refs() {
    expect_ids("U0 f() { zz; }", &[DiagId::IllegalForwardRef]);
    // The Error fallback keeps the statement walk alive: a second
    // unresolved name reports once more.
    expect_ids(
        "U0 f() { zz; yy; }",
        &[DiagId::IllegalForwardRef, DiagId::IllegalForwardRef],
    );
}

/// HC-FUN-13/14 + HC-ERR: linkage forms — extern/import/underscore
/// family — record linkage and populate the unresolved-extern table.
#[test]
fn hc_fun_13_14_linkage_and_externs() {
    let src = "extern I64i Foo(); \
               import I64i Bar(); \
               _extern _WinMain I64i WinMain(); \
               static I64i sfunc() { return 1; } \
               public I64i pfunc() { return 2; }";
    let (_, an) = analyze_with(src, CompileMode::Jit, |an| {
        (
            an.externs().to_vec(),
            an.function("Foo").map(|f| f.linkage),
            an.function("sfunc").map(|f| f.linkage),
            an.function("pfunc").map(|f| f.linkage),
        )
    });
    // `import` in JIT mode: catalogued (HC-D017).
    expect_ids(src, &[DiagId::ImportNotNeeded]);
    assert_eq!(an.1, Some(Linkage::Extern));
    assert_eq!(an.2, Some(Linkage::Static));
    assert_eq!(an.3, Some(Linkage::Public));
    let names: Vec<&str> = an.0.iter().map(|e| &*e.name).collect();
    assert!(names.contains(&"Foo"));
    assert!(names.contains(&"WinMain"));
    let wm =
        an.0.iter()
            .find(|e| &*e.name == "WinMain")
            .expect("recorded");
    assert_eq!(wm.system_name.as_deref(), Some("_WinMain"));
    assert_eq!(wm.linkage, Linkage::UnderscoreExtern);
}

/// HC-FUN-22: `_intern`-bound declarations do not resolve the opcode
/// expression (it is lowering data, not a name); the built-in intrinsic
/// family is pre-declared and callable.
#[test]
fn hc_fun_22_intern_intrinsics() {
    expect_ids("_intern IC_CARRY I64i Carry();", &[]);
    expect_ids(
        "I64i f() { I64i c=Carry(); I64i fl=GetRFlags(); SetRFlags(fl); return c; }",
        &[],
    );
    expect_ids(
        "I64i f() { I64i b=ToBool(1); I64i f2=ToF64(1); I64i i2=ToI64(1.5); return b+f2+i2; }",
        &[],
    );
}

/// HC-FUN-04: recursion — the function name is bound before its body.
#[test]
fn hc_fun_04_recursion() {
    expect_ids(
        "I64i fact(I64i n) { if (n<2) return 1; return n*fact(n-1); }",
        &[],
    );
}

/// HC-FUN-12/HC-ERR: duplicate global definitions are catalogued; a
/// prototype followed by a definition is not.
#[test]
fn hc_err_redefinitions() {
    expect_ids("I64i f(); I64i f() { return 1; }", &[]);
    expect_ids(
        "I64i f() { return 1; } I64i f() { return 2; }",
        &[DiagId::Redefinition],
    );
    expect_ids("I64i g; I64i g;", &[DiagId::Redefinition]);
    expect_ids(
        "class A { U8 a; }; class A { U8 b; };",
        &[DiagId::Redefinition],
    );
}

/// HC-ERR: defining a symbol declared `import`.
#[test]
fn hc_err_define_imported() {
    // Under JIT the import itself is already catalogued; the definition
    // adds DefineImportedSymbol.
    expect_ids(
        "import I64i Bar(); I64i Bar() { return 1; }",
        &[DiagId::ImportNotNeeded, DiagId::DefineImportedSymbol],
    );
    // Under AOT the import is legitimate; only the definition is not.
    let got = analyze_with(
        "import I64i Bar(); I64i Bar() { return 1; }",
        CompileMode::Aot,
        |_| (),
    )
    .0;
    assert_eq!(
        got.iter().map(|d| d.id).collect::<Vec<_>>(),
        vec![DiagId::DefineImportedSymbol]
    );
}

/// HC-EXP (adversarial): taking the address of an extern function is
/// catalogued; a locally defined function is addressable.
#[test]
fn hc_exp_addr_of_extern_fun() {
    expect_ids(
        "extern I64i Ext(); U0 f() { &Ext; }",
        &[DiagId::AddrOfExternFun],
    );
    expect_ids("I64i loc() { return 1; } U0 f() { &loc; }", &[]);
}

/// F19: top-level statements collect into the synthetic init block in
/// source order (declarations do not).
#[test]
fn f19_init_block_collection() {
    let src = "I64i g=1; U0 f() { } g=2; \"x\";";
    let (_, an) = analyze_with(src, CompileMode::Jit, |an| an.init().stmts.len());
    assert_eq!(an, 2, "the assignment and the implicit call only");
    expect_ids(src, &[]);
}

/// Implicit statement-led calls: string heads target Print, char-const
/// heads target PutChars; both built-in declarations resolve cleanly.
#[test]
fn implicit_call_targets() {
    expect_ids("\"hello\";", &[]);
    expect_ids("\"%d\", 1;", &[]);
    expect_ids("'\\n';", &[]);
    // A user declaration shadows the built-in without redefinition.
    expect_ids("U0 Print(U8 *f, ...); \"x\";", &[]);
}

/// Built-in float constants resolve as F64 values; the set is closed.
#[test]
fn builtin_float_constants() {
    expect_ids(
        "I64i f() { I64i x=pi; I64i y=log2_10; I64i z=log2_e; I64i w=log10_2; I64i v=loge_2; return x+y+z+w+v; }",
        &[],
    );
    expect_ids(
        "I64i f() { I64i x=tau; return x; }",
        &[DiagId::IllegalForwardRef],
    );
}

/// HC-ERR-01/02: diagnostic identities carry their catalogued conditions
/// and severities (the warning/error counts drive the exit status in the
/// driver — asserted end-to-end in the `holyc` crate's tests).
#[test]
fn hc_err_identity_and_severity() {
    let d = one("U0 f() { I64i x; }");
    assert_eq!(d.id, DiagId::UnusedLocalVariable);
    assert_eq!(d.severity(), Severity::Warning);
    assert_eq!(d.args, vec![Arg::Text("x".to_string())]);
    let e = one("5 = 3;");
    assert_eq!(e.id, DiagId::NotAssignable);
    assert_eq!(e.severity(), Severity::Error);
}

// ---------------------------------------------------------------------------
// Statements: labels, switch
// ---------------------------------------------------------------------------

/// HC-STM: duplicate and undefined goto labels.
#[test]
fn labels() {
    expect_ids("I64i f() { a: goto a; return 0; }", &[]);
    expect_ids("I64i f() { a: a: return 0; }", &[DiagId::DuplicateLabel]);
    expect_ids(
        "I64i f() { goto missing; return 0; }",
        &[DiagId::UndefinedLabel],
    );
    // A `goto` at file scope has no function to resolve against.
    expect_ids("goto anywhere;", &[DiagId::UndefinedLabel]);
}

/// HC-STM-06/08/09: switch case values, ranges, duplicates, null cases.
#[test]
fn switch_cases() {
    expect_ids(
        "U0 f(I64i x) { switch (x) { case 1: case 2: break; } }",
        &[],
    );
    expect_ids(
        "U0 f(I64i x) { switch (x) { case 1: case 1: } }",
        &[DiagId::DuplicateCase],
    );
    // HC-STM-08: a case span beyond the 0xFFFF jump-table limit.
    expect_ids(
        "U0 f(I64i x) { switch (x) { case 0...0x10001: } }",
        &[DiagId::SwitchRangeInvalid],
    );
    // HC-STM-09: small positive `lo` clamps to 0 (no range error).
    expect_ids("U0 f(I64i x) { switch (x) { case 5...100: } }", &[]);
    // The null case: "one plus the previous value" — a null case that
    // lands on an explicit case value is a duplicate.
    expect_ids(
        "U0 f(I64i x) { switch (x) { case 1: case 2: case: case 3: } }",
        &[DiagId::DuplicateCase],
    );
}

// ---------------------------------------------------------------------------
// Layout limitation guards (implementation limitations, HC-C class)
// ---------------------------------------------------------------------------

/// A class cannot contain itself directly (the reference recurses forever;
/// the compiler guards).
#[test]
fn recursive_class_guard() {
    let d = one("class A { A a; };");
    assert_eq!(d.id, DiagId::RecursiveClassLayout);
    assert_eq!(d.severity(), Severity::Error);
}

// ---------------------------------------------------------------------------
// Diagnostics arguments (the F9 no-information-loss surface)
// ---------------------------------------------------------------------------

/// Catalogued conditions carry their structured arguments.
#[test]
fn diagnostic_arguments() {
    let d = one("I64i a[0];");
    assert_eq!(d.id, DiagId::InvalidArraySize);
    assert_eq!(d.args, vec![Arg::Int(0)]);
    let d = one("I64i f(I64i a); U0 g() { f(1,2); }");
    assert_eq!(d.id, DiagId::CallArgumentCount);
    assert_eq!(d.args, vec![Arg::Int(2), Arg::Int(1)]);
    let d = one("U0 f(I64i x) { switch (x) { case 1: case 1: } }");
    assert_eq!(d.id, DiagId::DuplicateCase);
    assert_eq!(d.args, vec![Arg::Int(1)]);
}
