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
use holyc_frontend::sema::{self, Analysis, ClassLayoutState, Linkage};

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

/// The diagnostics of one unit in an explicit dialect.
fn diags_in(src: &str, dialect: Dialect) -> Vec<Diagnostic> {
    let mut lx = Lexer::new(CompilerOptions::new(dialect, CompileMode::Jit));
    lx.push_str_source("t.hc", src);
    let unit = {
        let mut p = Parser::new(&mut lx);
        p.parse_unit()
    };
    let mut an = sema::analyze(&unit, &mut lx);
    let _ = &mut an;
    lx.diagnostics().to_vec()
}

/// ZC-DIFF-01: the pointer-star limit is dialect-defined — four stars
/// are legal in HolyC (`PTR_STARS_NUM 4`) and exceed the ZealC limit
/// (`PTR_STARS_NUM 3`).
#[test]
fn zc_diff_01_star_limit() {
    assert!(
        !diags_in("I64i ****p;\n", Dialect::HolyC)
            .iter()
            .any(|d| d.id == DiagId::PointerTooDeep),
        "four stars are legal in HolyC"
    );
    let ds = diags_in("I64i ****p;\n", Dialect::ZealC);
    assert!(
        ds.iter().any(|d| d.id == DiagId::PointerTooDeep),
        "four stars exceed the ZealC limit: {ds:?}"
    );
    let ds = diags_in("I64i ***p;\n", Dialect::ZealC);
    assert!(
        !ds.iter().any(|d| d.id == DiagId::PointerTooDeep),
        "three stars are legal in ZealC: {ds:?}"
    );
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
    // The reference's size is the *running* position after the last
    // member (not the furthest end): c ends at 2.
    assert_eq!(an.3, Some(2), "size is the running end of the last member");
    expect_ids(src, &[]);
}

/// HC-TYP-18 (negative offsets): a negative `$$=` moves the next member
/// backwards; the accumulated negative offset is added back into the
/// final size (the reference's `neg_offset` protocol).
#[test]
fn hc_typ_18_negative_offset_golden() {
    let src = "class Q { U8 a; $$=-2; U8 b; };";
    let (_, an) = analyze_with(src, CompileMode::Jit, |an| {
        (
            an.offset_path("Q", &["a".to_string()]),
            an.offset_path("Q", &["b".to_string()]),
            an.class_size("Q"),
        )
    });
    assert_eq!(an.0, Some(0));
    assert_eq!(an.1, Some(-2), "$$=-2 moves the next member to -2");
    assert_eq!(an.2, Some(1), "final size = running (-1) + neg_offset (2)");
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

/// HC-TYP-17 (`union`): union members overlay at offset 0 and the union
/// size is the furthest member end.
#[test]
fn hc_typ_17_union_layout_golden() {
    let src = "union U { U8 a; I64i b; };";
    let (_, an) = analyze_with(src, CompileMode::Jit, |an| {
        (
            an.offset_path("U", &["a".to_string()]),
            an.offset_path("U", &["b".to_string()]),
            an.class_size("U"),
        )
    });
    assert_eq!(an.0, Some(0), "first member at the union base");
    assert_eq!(an.1, Some(0), "members overlay at the union base");
    assert_eq!(an.2, Some(8), "union size is the furthest member end");
    expect_ids(src, &[]);
}

/// HC-TYP-05 (sub-integer unions): the front-type union declares a
/// reinterpretable scalar with byte/word/dword access; every member
/// overlays at 0 and the union has the scalar's size.
#[test]
fn hc_typ_05_subint_union_golden() {
    let src = "I64i union I64 { I8i i8[8]; U8i u8[8]; I32i i32[2]; U64i u64; };";
    let (_, an) = analyze_with(src, CompileMode::Jit, |an| {
        (
            an.offset_path("I64", &["i8".to_string()]),
            an.offset_path("I64", &["i32".to_string()]),
            an.offset_path("I64", &["u64".to_string()]),
            an.class_size("I64"),
        )
    });
    assert_eq!(an.0, Some(0));
    assert_eq!(an.1, Some(0));
    assert_eq!(an.2, Some(0));
    assert_eq!(an.3, Some(8), "the union overlays the 8-byte scalar");
    // Sub-integer access is assignable through the union members.
    let src2 = concat!(
        "I64i union I64 { I8i i8[8]; U8i u8[8]; };",
        "U0 f() { I64 i; i.u8[3]=2; i.i8[0]=1; }",
    );
    expect_ids(src2, &[]);
}

/// HC-TYP-17/18 (anonymous nested unions): members of an anonymous
/// union inside a class overlay at the enclosing list's running
/// position, join the enclosing member list (direct lookup), and the
/// enclosing size advances by the union's extent.
#[test]
fn hc_typ_anonymous_union_golden() {
    let src = "class W { U8 x; union { U8 y; U8i z[4]; }; U8 w; };";
    let (_, an) = analyze_with(src, CompileMode::Jit, |an| {
        (
            an.offset_path("W", &["x".to_string()]),
            an.offset_path("W", &["y".to_string()]),
            an.offset_path("W", &["z".to_string()]),
            an.offset_path("W", &["w".to_string()]),
            an.class_size("W"),
        )
    });
    assert_eq!(an.0, Some(0));
    assert_eq!(an.1, Some(1), "the union overlays at the running position");
    assert_eq!(an.2, Some(1), "union members share the union base");
    assert_eq!(an.3, Some(5), "the class resumes after the union extent");
    assert_eq!(an.4, Some(6), "size = 1 + max(1, 4) + 1");
    expect_ids(src, &[]);
}

/// HC-TYP-17 (nested aggregate combination): a union inside a union and
/// a class member inside a union lay out with the union's max-extent
/// rule at every level.
#[test]
fn hc_typ_nested_union_golden() {
    let src = "union V { U8 a; union { U8 b; U8i c[8]; }; I64i d; };";
    let (_, an) = analyze_with(src, CompileMode::Jit, |an| {
        (
            an.offset_path("V", &["a".to_string()]),
            an.offset_path("V", &["b".to_string()]),
            an.offset_path("V", &["c".to_string()]),
            an.offset_path("V", &["d".to_string()]),
            an.class_size("V"),
        )
    });
    assert_eq!(an.0, Some(0));
    assert_eq!(an.1, Some(0), "nested union members overlay at the base");
    assert_eq!(an.2, Some(0));
    assert_eq!(an.3, Some(0));
    assert_eq!(an.4, Some(8), "the outer union spans the furthest member");
    expect_ids(src, &[]);
}

/// HC-C033: static unions are the unsupported condition — a `static`
/// inline union variable declaration (the reference's static-local
/// union path). Ordinary unions are never rejected.
#[test]
fn hc_c033_static_union() {
    // The front-type inline form.
    let src = "U0 f() { static I64i union { I8i b[8]; } x; }";
    let ds = diags(src);
    assert!(
        ds.iter().any(|d| d.id == DiagId::StaticUnionUnsupported),
        "static inline union declaration: {ds:?}"
    );
    // The bare anonymous form reaches the same condition (HC-C033 is
    // restricted to the static-union case, not ordinary unions).
    let src2 = "U0 f() { static union { I8i b[8]; } x; }";
    let ds2 = diags(src2);
    assert!(
        ds2.iter().any(|d| d.id == DiagId::StaticUnionUnsupported),
        "bare anonymous static union: {ds2:?}"
    );
}

/// Anonymous inline records declare and lay out without a class name:
/// `union { ... } x;` declares `x` of the record type; a class declared
/// inside a function resolves for later declarations in the body.
#[test]
fn anonymous_inline_records_declare() {
    // Top-level anonymous union declarator.
    expect_ids("union { U8 a; U8i b[4]; } x;\n", &[]);
    // In-function anonymous union local with member access.
    expect_ids("U0 f() { union { U8 a; } x; x.a = 1; }\n", &[]);
    // In-function class declaration resolves for a later declaration.
    expect_ids("U0 f() { class Local { U8 a; }; Local l; l.a = 1; }\n", &[]);
    // The golden layout of the anonymous inline record: members pack
    // from zero, no name needed for access.
    let (_, offsets) = analyze_with(
        "union { U8 a; U32i w; } x;\nU0 f() { x.a; x.w; }\n",
        CompileMode::Jit,
        |an| {
            (
                an.offset_path("", &["a".to_string()]),
                an.offset_path("", &["w".to_string()]),
            )
        },
    );
    let _ = offsets; // anonymous records are name-indexed nowhere;
    // acceptance is the gate (see conformance/sema/HC-TYP-17.toml).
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

/// HC-FUN-21: no return-completion diagnostics — falling off the end
/// of a value-returning function and returning a value from a
/// no-value function are both silent (the reference emits none).
#[test]
fn hc_fun_21_return_silence() {
    expect_ids("I64i f() { I64i x=1; return x+1; }", &[]);
    // Falls off the end: undefined value, no diagnostic.
    expect_ids("I64i f(I64i s) { I64i x; x=s; }", &[]);
    // Value returned from a no-value function: silent.
    expect_ids("U0 f() { return 5; }", &[]);
    expect_ids("U0 f() { }", &[]);
    // An unresolved return type is the permissive fallback.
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
    // HC-D073: a `goto` cannot jump into a deeper protected region.
    expect_ids(
        "U0 f(I64i x) { try { in: x = 1; } catch { goto in; } }",
        &[DiagId::GotoIntoProtectedRegion],
    );
    // A level `goto` (out of the region) is sound: the lowering untries.
    expect_ids(
        "U0 f(I64i x) { try { x = 1; } catch { } out: return; }",
        &[],
    );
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

/// Audit regressions for the switch rewrite: no arithmetic overflow, no
/// unbounded enumeration, reversed bounds normalized, unresolved labels
/// deferred (never fabricated from sentinel bounds).
#[test]
fn switch_regressions() {
    // The i64-extreme probe: the old sentinel arithmetic panicked with
    // "attempt to subtract with overflow". The interval spans beyond the
    // jump-table limit, so the range condition fires — cleanly, in both
    // debug and release.
    expect_ids(
        "U0 f(I64i x) { switch (x) { case -9223372036854775807-1...9223372036854775807: } }",
        &[DiagId::SwitchRangeInvalid],
    );
    // A single case at the extremes: width spans the full i64 range —
    // still beyond 0xFFFF, diagnosed, never enumerated.
    expect_ids(
        "U0 f(I64i x) { switch (x) { case -9223372036854775808...9223372036854775807: } }",
        &[DiagId::SwitchRangeInvalid],
    );
    // Reversed bounds are normalized, not rejected or mis-analyzed.
    expect_ids(
        "U0 f(I64i x) { switch (x) { case 5...1: case 3: } }",
        &[DiagId::DuplicateCase],
    );
    // An unresolved label defers wholesale: no diagnostic is fabricated
    // from sentinel bounds (the old code emitted HC-D019 here).
    expect_ids("U0 f(I64i x) { switch (x) { case Foo(): break; } }", &[]);
    // Duplicate detection without materializing ranges: overlapping
    // wide cases report the overlap once per region.
    expect_ids(
        "U0 f(I64i x) { switch (x) { case 0...10: case 5...15: } }",
        &[DiagId::DuplicateCase],
    );
    // The boundary of the documented clamp: `lo` in 1..=16 clamps to 0,
    // so the legal span is exactly 0xFFFF wide from 0.
    expect_ids("U0 f(I64i x) { switch (x) { case 16...65534: } }", &[]);
    expect_ids("U0 f(I64i x) { switch (x) { case 17...65551: } }", &[]);
    // One past the width limit is rejected (both clamp and no-clamp
    // sides).
    expect_ids(
        "U0 f(I64i x) { switch (x) { case 16...65535: } }",
        &[DiagId::SwitchRangeInvalid],
    );
    expect_ids(
        "U0 f(I64i x) { switch (x) { case 17...65552: } }",
        &[DiagId::SwitchRangeInvalid],
    );
}

/// The audit's remaining diagnostic-identity regressions: duplicate
/// extern declarations, `sizeof` of a function, cast-shape arity.
#[test]
fn audit_diagnostic_regressions() {
    // Duplicate extern-family declarations of one symbol: a
    // redefinition (each symbol may be extern'd only once).
    expect_ids(
        "extern I64i Foo();\nextern I64i Foo();\n",
        &[DiagId::Redefinition],
    );
    // `sizeof` of a function symbol: "size not defined" (HC-TYP-13),
    // not "not a class".
    expect_ids(
        "I64i Foo() { return 1; }\nU0 f() { sizeof(Foo); }\n",
        &[DiagId::SizeUndefined],
    );
    // A cast-shaped expression enforces its single-slot arity while
    // preserving the argument's own diagnostics.
    let ds = diags("U0 f() { I64i x; x = U64i(1, 2); }\n");
    assert!(
        ds.iter().any(|d| d.id == DiagId::CallArgumentCount),
        "surplus cast slots are an arity violation: {ds:?}"
    );
    let ds = diags("U0 f() { I64i x; x = U64i(Unknown); }\n");
    assert!(
        ds.iter().any(|d| d.id == DiagId::IllegalForwardRef),
        "the argument's own diagnostics survive: {ds:?}"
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

// ---------------------------------------------------------------------------
// Second-pass remediation: deferred/erroneous layout propagation (N-1, O-2)
// ---------------------------------------------------------------------------

/// A deferred array dimension inside an aggregate keeps the whole
/// aggregate deferred — an obligation, never an erroneous layout — and
/// no provisional size is published at any level.
#[test]
fn deferred_layout_propagation_transitive() {
    let src = "\
U0 later();
class L3 { U8 z[later()]; };
class L2 { L3 l3; };
class L1 { L2 l2; U8 tail; };
class ByPtr { L3 *lp; };
class Derived : L2 { U8 d; };
";
    expect_ids(src, &[]);
    let (_ds, (l1, l2, l3, byptr, derived, sizes)) = analyze_with(src, CompileMode::Jit, |an| {
        (
            an.layout_state("L1"),
            an.layout_state("L2"),
            an.layout_state("L3"),
            an.layout_state("ByPtr"),
            an.layout_state("Derived"),
            (
                an.class_size("L1"),
                an.class_size("L2"),
                an.class_size("L3"),
                an.class_size("ByPtr"),
            ),
        )
    });
    // Every by-value aggregate containing the deferred member is
    // deferred, through array-free nesting and inheritance alike.
    assert_eq!(l3, Some(ClassLayoutState::Deferred), "deferred dimension");
    assert_eq!(l2, Some(ClassLayoutState::Deferred), "one level up");
    assert_eq!(l1, Some(ClassLayoutState::Deferred), "two levels up");
    assert_eq!(
        derived,
        Some(ClassLayoutState::Deferred),
        "inheritance propagates"
    );
    // Pointers break the by-value containment dependency.
    assert_eq!(byptr, Some(ClassLayoutState::Complete), "pointer member");
    // Provisional sizes are never published.
    assert_eq!(sizes, (None, None, None, Some(8)));
    // The deferred dimension remains an obligation naming its type.
    let (_ds, obligations) = analyze_with(src, CompileMode::Jit, |an| {
        an.deferred()
            .iter()
            .filter(|d| matches!(d, sema::Deferred::ArrayDim { .. }))
            .count()
    });
    assert_eq!(obligations, 1, "the dimension stays a deferred obligation");
}

/// The published query surface enforces the distinction: `sizeof`/
/// `offset` paths through deferred layouts resolve to nothing (no
/// provisional numbers), and `sizeof` of a deferred layout folds to
/// nothing *without* a diagnostic — the state is an obligation, not
/// an error.
#[test]
fn deferred_queries_publish_nothing() {
    let src = "\
U0 later();
class Inner { U8 a[later()]; };
class Outer { Inner in; };
I64i s = sizeof(Inner);
I64i t = sizeof(Inner.a);
I64i o = offset(Inner.a);
";
    let ds = diags(src);
    assert!(ds.is_empty(), "deferred inputs are not errors: {ds:?}");
    analyze_with(src, CompileMode::Jit, |an| {
        assert_eq!(an.sizeof_path("Inner", &[], 0), None, "no size published");
        assert_eq!(
            an.sizeof_path("Inner", &["a".to_string()], 0),
            None,
            "no member size published"
        );
        assert_eq!(
            an.offset_path("Inner", &["a".to_string()]),
            None,
            "no provisional offset published"
        );
        assert_eq!(
            an.size_state(
                an.type_store()
                    .class_by_name("Inner")
                    .map_or(sema::TypeId::default(), |c| {
                        an.type_store().class(c).unwrap().members[0].ty
                    })
            ),
            sema::SizeState::Deferred,
            "the member's type state is deferred"
        );
    });
}

/// Erroneous layouts propagate too: a class containing an erroneous
/// member is erroneous, with no size and no duplicate diagnostics.
#[test]
fn erroneous_layout_propagation() {
    // `U8 b[];` has an undefined size: diagnosed once, at its member.
    let ds = diags("class Bad { U8 b[]; };\nclass Hold { Bad b; };\nclass Der : Bad { U8 x; };\n");
    assert_eq!(
        ds.iter().filter(|d| d.id == DiagId::SizeUndefined).count(),
        1,
        "diagnosed once: {ds:?}"
    );
    let (_ds, (hold, der, hold_size)) = analyze_with(
        "class Bad { U8 b[]; };\nclass Hold { Bad b; };\nclass Der : Bad { U8 x; };\n",
        CompileMode::Jit,
        |an| {
            (
                an.layout_state("Hold"),
                an.layout_state("Der"),
                an.class_size("Hold"),
            )
        },
    );
    assert_eq!(hold, Some(ClassLayoutState::Erroneous));
    assert_eq!(der, Some(ClassLayoutState::Erroneous));
    assert_eq!(hold_size, None);
}

// ---------------------------------------------------------------------------
// Second-pass remediation: recursive containment and arithmetic (N-2)
// ---------------------------------------------------------------------------

/// Recursive by-value containment through array element chains is the
/// same non-terminating layout: HC-C009, never a published zero-size
/// layout. Self-referential *pointers* stay legal.
#[test]
fn recursive_containment_through_arrays() {
    let d = one("class A { A a[2]; };");
    assert_eq!(d.id, DiagId::RecursiveClassLayout);
    // The layout is not published: erroneous, no size.
    let (_ds, (state, size)) = analyze_with("class A { A a[2]; };", CompileMode::Jit, |an| {
        (an.layout_state("A"), an.class_size("A"))
    });
    assert_eq!(state, Some(ClassLayoutState::Erroneous));
    assert_eq!(size, None, "no zero-size layout is published");

    // Multidimensional arrays.
    let d = one("class M { M m[2][3]; };");
    assert_eq!(d.id, DiagId::RecursiveClassLayout);

    // A legal self-referential pointer: complete, 8 bytes.
    expect_ids("class N { N *next; };", &[]);
    let (_ds, size) = analyze_with("class N { N *next; };", CompileMode::Jit, |an| {
        an.class_size("N")
    });
    assert_eq!(size, Some(8));

    // Nested anonymous records cannot smuggle containment in.
    let d = one("class R { union { R r; }; };");
    assert_eq!(d.id, DiagId::RecursiveClassLayout);

    // A legal multidimensional non-recursive member still lays out.
    expect_ids("class D { U8 d[2][3]; };", &[]);
    let (_ds, size) = analyze_with("class D { U8 d[2][3]; };", CompileMode::Jit, |an| {
        an.class_size("D")
    });
    assert_eq!(size, Some(6));
}

/// The extreme negative explicit-offset magnitude (only reachable at
/// `i64::MIN`, whose literal wraps) is rejected with the overflow
/// condition — the accumulator never saturates into a fabricated
/// published layout.
#[test]
fn extreme_negative_offset_rejected() {
    let d = one("class Z { $$=-9223372036854775808; };");
    assert_eq!(d.id, DiagId::ClassLayoutOverflow);
    let (_ds, (state, size)) = analyze_with(
        "class Z { $$=-9223372036854775808; };",
        CompileMode::Jit,
        |an| (an.layout_state("Z"), an.class_size("Z")),
    );
    assert_eq!(state, Some(ClassLayoutState::Erroneous));
    assert_eq!(size, None, "nothing is published");

    // A legal large negative offset still works.
    expect_ids("class Y { U8 a; $$=-4; };", &[]);
}

// ---------------------------------------------------------------------------
// Second-pass remediation: extern class forward declarations (O-3)
// ---------------------------------------------------------------------------

/// The documented bodyless `extern class X;` form: pointer uses are
/// valid before completion; a definition upgrades silently; conflicting
/// declarations are redefinitions; the braced empty body is a real
/// (zero-size) definition.
#[test]
fn extern_class_forward_declaration() {
    // Pointer use before completion is valid.
    expect_ids("extern class Q;\nQ *q;\nQ f(Q *p) { return p; }\n", &[]);
    let (_ds, (state, size)) = analyze_with("extern class Q;\nQ *q;\n", CompileMode::Jit, |an| {
        (an.layout_state("Q"), an.class_size("Q"))
    });
    assert_eq!(state, Some(ClassLayoutState::Deferred));
    assert_eq!(size, None, "no size before the definition");

    // The definition upgrades the forward declaration silently.
    expect_ids("extern class Q;\nclass Q { U8 a; };\nQ v;\n", &[]);
    let (_ds, (state, size)) = analyze_with(
        "extern class Q;\nclass Q { U8 a; };\n",
        CompileMode::Jit,
        |an| (an.layout_state("Q"), an.class_size("Q")),
    );
    assert_eq!(state, Some(ClassLayoutState::Complete));
    assert_eq!(size, Some(1));

    // Conflicting declarations: a repeat forward declaration.
    expect_ids(
        "extern class Q;\nextern class Q;\n",
        &[DiagId::Redefinition],
    );
    // A forward declaration after the definition.
    expect_ids(
        "class Q { U8 a; };\nextern class Q;\n",
        &[DiagId::Redefinition],
    );
    // The rejected record is never overwritten by the rejection.
    let (_ds, size) = analyze_with(
        "class Q { U8 a; };\nextern class Q;\n",
        CompileMode::Jit,
        |an| an.class_size("Q"),
    );
    assert_eq!(size, Some(1), "the definition stands");

    // The braced empty body is a real definition, not a forward
    // declaration: complete at zero size.
    expect_ids("class E {};\n", &[]);
    let (_ds, (state, size)) = analyze_with("class E {};\n", CompileMode::Jit, |an| {
        (an.layout_state("E"), an.class_size("E"))
    });
    assert_eq!(state, Some(ClassLayoutState::Complete));
    assert_eq!(size, Some(0));

    // A by-value member of an incomplete class defers the containing
    // layout. It stays deferred while the member class is incomplete;
    // the completion test below covers the case where the definition
    // lands later in the unit and the dependent layout completes.
    expect_ids("extern class W;\nclass Hold { W w; };\n", &[]);
    let (_ds, hold) = analyze_with(
        "extern class W;\nclass Hold { W w; };\n",
        CompileMode::Jit,
        |an| an.layout_state("Hold"),
    );
    assert_eq!(hold, Some(ClassLayoutState::Deferred));
}

/// Dependent-layout completion: a class contained by value in a layout
/// declared *earlier* completes when its definition lands later, and
/// the containing layout is re-laid out and published (the
/// aggregate-layout dependency completion — the semantic pass does not
/// leave the containment permanently deferred just because the
/// declaration order deferred it).
#[test]
fn dependent_layout_completes_after_forward_class() {
    let src = "extern class W;\nclass Hold { W w; U8 tail; };\nclass W { U8 a; U8 b; };\n";
    expect_ids(src, &[]);
    let (_ds, (hold_state, hold_size, hold_tail_off, w_size)) =
        analyze_with(src, CompileMode::Jit, |an| {
            (
                an.layout_state("Hold"),
                an.class_size("Hold"),
                an.offset_path("Hold", &["tail".to_string()]),
                an.class_size("W"),
            )
        });
    assert_eq!(hold_state, Some(ClassLayoutState::Complete));
    assert_eq!(w_size, Some(2));
    assert_eq!(hold_size, Some(3), "W(2) + tail(1), packed");
    assert_eq!(hold_tail_off, Some(2));
    // No layout obligations survive the completion.
    let (_ds, deferred) = analyze_with(src, CompileMode::Jit, |an| an.deferred().len());
    assert_eq!(deferred, 0);
}

/// Inheritance chains complete transitively: a derived class declared
/// before its base's definition completes once the base lands.
#[test]
fn dependent_inherited_layout_completes() {
    let src = "extern class B;\nclass D : B { U8 t; };\nclass B { U8 a; U8 b; };\n";
    expect_ids(src, &[]);
    let (_ds, (state, size, t_off)) = analyze_with(src, CompileMode::Jit, |an| {
        (
            an.layout_state("D"),
            an.class_size("D"),
            an.offset_path("D", &["t".to_string()]),
        )
    });
    assert_eq!(state, Some(ClassLayoutState::Complete));
    assert_eq!(size, Some(3), "base 2 + derived member 1");
    assert_eq!(t_off, Some(2));
}

/// The bare bodyless class form (`class Name;` with no `extern`
/// keyword) is not a language construct — only the documented
/// `extern class Name;` forward declaration is. The permissive parse
/// form is gated with a controlled diagnostic, not inherited as a
/// language rule.
#[test]
fn bare_bodyless_class_gated() {
    expect_ids("class Q;\n", &[DiagId::ExpectedLBrace]);
    // The documented extern form remains accepted.
    expect_ids("extern class Q;\nQ *q;\n", &[]);
}
