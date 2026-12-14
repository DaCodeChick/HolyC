// SPDX-License-Identifier: AGPL-3.0-only
//! `pad` / `reserved` class-member identity regressions.
//!
//! Verified against the reference compiler (`TempleOS/Compiler`,
//! read-only): `Compiler/LexLib.HC` `MemberAdd` exempts the member names
//! `pad`, `reserved` (and its internal `_anon_` anonymous-member slot)
//! from the duplicate-member condition, which is otherwise a hard error
//! (`LexExcept`, chain-walking `MemberFind`); `Compiler/PrsVar.HC`
//! `PrsVarLst` assigns every declared member its own offset — including
//! exempt duplicates, so repeated `pad`/`reserved` members contribute
//! independently to the packed layout. Both names are ordinary
//! identifiers (neither appears in the reference keyword table).

use holyc_frontend::diag::{DiagId, Severity};
use holyc_frontend::dialect::{CompileMode, CompilerOptions, Dialect};
use holyc_frontend::lexer::Lexer;
use holyc_frontend::parser::Parser;
use holyc_frontend::sema;

/// Runs parse + sema and returns the diagnostics.
fn diags(src: &str) -> Vec<holyc_frontend::diag::Diagnostic> {
    let mut lx = Lexer::new(CompilerOptions::new(Dialect::HolyC, CompileMode::Jit));
    lx.push_str_source("t.hc", src);
    let unit = {
        let mut p = Parser::new(&mut lx);
        p.parse_unit()
    };
    let mut an = sema::analyze(&unit, &mut lx);
    let _ = &mut an;
    lx.diagnostics().to_vec()
}

/// The diagnostic IDs of one unit.
fn ids(src: &str) -> Vec<DiagId> {
    diags(src).iter().map(|d| d.id).collect()
}

/// Runs a query over the completed analysis.
fn with_analysis<T>(src: &str, f: impl FnOnce(&mut sema::Analysis) -> T) -> T {
    let mut lx = Lexer::new(CompilerOptions::new(Dialect::HolyC, CompileMode::Jit));
    lx.push_str_source("t.hc", src);
    let unit = {
        let mut p = Parser::new(&mut lx);
        p.parse_unit()
    };
    let mut an = sema::analyze(&unit, &mut lx);
    f(&mut an)
}

// -- The exempt names repeat cleanly --------------------------------------

/// Repeated `pad` members raise no diagnostic (the reference exempts the
/// name from the duplicate condition).
#[test]
fn repeated_pad_is_clean() {
    let src = "class A { U8 a; U8 pad; U8 b; U8 pad; };\n";
    assert_eq!(ids(src), Vec::new());
}

/// Repeated `reserved` members raise no diagnostic.
#[test]
fn repeated_reserved_is_clean() {
    let src = "class A { I64i x; U32i reserved; U32i reserved; U32i reserved; };\n";
    assert_eq!(ids(src), Vec::new());
}

/// Repeated exempt names and an ordinary repeat in the same class: only
/// the ordinary duplicate is diagnosed (HC-C011, error severity).
#[test]
fn exempt_repeats_do_not_mask_ordinary_duplicates() {
    let src =
        "class A {\n  U8 pad; U8 pad;\n  U8 res2; U8 res2;\n  U8 reserved; U8 reserved;\n};\n";
    let d = diags(src);
    let dups: Vec<_> = d
        .iter()
        .filter(|x| x.id == DiagId::DuplicateMember)
        .collect();
    assert_eq!(dups.len(), 1, "only the `res2` repeat is a duplicate");
    assert!(dups.iter().all(|x| x.severity() == Severity::Error));
}

// -- Independent layout contributions -------------------------------------

/// Every declared member — including exempt duplicates — takes its own
/// slice of the packed layout (the reference assigns an offset per
/// declaration, never deduplicating).
#[test]
fn repeated_pad_contributes_to_layout() {
    let src = "class A { U8 a; U8 pad; U8 b; U8 pad; };\n";
    let (size, offsets) = with_analysis(src, |an| {
        let info = an.class("A").expect("class A");
        (
            info.published_size(),
            (0..info.members.len())
                .map(|i| {
                    (
                        info.members[i].name.to_string(),
                        info.member_offset_idx(i).expect("published"),
                    )
                })
                .collect::<Vec<_>>(),
        )
    });
    assert_eq!(size, Some(4), "four one-byte members, packed");
    assert_eq!(
        offsets,
        vec![
            ("a".to_string(), 0),
            ("pad".to_string(), 1),
            ("b".to_string(), 2),
            ("pad".to_string(), 3),
        ],
        "each declaration keeps its own offset"
    );
}

/// A differently-typed repeat of an exempt name still lays out
/// independently (the type drives the size; the name drives nothing).
#[test]
fn repeated_pad_types_are_independent() {
    let src = "class A { U8 pad; U32i pad; };\n";
    let (size, second_off) = with_analysis(src, |an| {
        let info = an.class("A").expect("class A");
        (info.published_size(), info.member_offset_idx(1))
    });
    assert_eq!(size, Some(5), "1 + 4 packed");
    assert_eq!(second_off, Some(1));
    assert_eq!(ids(src), Vec::new());
}

/// Repeated `reserved` members accumulate into the size.
#[test]
fn repeated_reserved_contributes_to_layout() {
    let src = "class A { U16i x; U32i reserved; U32i reserved; };\n";
    let size = with_analysis(src, |an| an.class("A").unwrap().published_size());
    assert_eq!(size, Some(10), "2 + 4 + 4 packed");
    assert_eq!(ids(src), Vec::new());
}

// -- Lookup: last declaration wins ----------------------------------------

/// With two members sharing an exempt name, name lookup resolves to the
/// last declaration — the reference's member find reaches the most
/// recently inserted equal-name node (its BST insert/lookup both send
/// equal names left).
#[test]
fn lookup_resolves_to_the_last_repeat() {
    let src = "class A { U8 pad; U32i pad; };\n";
    let off = with_analysis(src, |an| an.offset_path("A", &["pad".to_string()]));
    assert_eq!(off, Some(1), "the second (U32i) pad is at offset 1");
    let size = with_analysis(src, |an| {
        an.class("A").unwrap().member("pad").map(|m| m.size)
    });
    assert_eq!(
        size.flatten(),
        Some(4),
        "lookup sees the last declaration's type"
    );
}

// -- Ordinary duplicates are diagnosed -------------------------------------

/// An ordinary repeated member name is the reference's duplicate-member
/// condition (HC-C011): a hard error, not a silent acceptance.
#[test]
fn ordinary_duplicate_member_is_diagnosed() {
    let src = "class A { U8 a; U8 a; };\n";
    assert_eq!(
        ids(src),
        vec![DiagId::DuplicateMember],
        "the second `a` repeats an existing member"
    );
}

/// A repeated member in a comma list (`U8 a, a;`) is the same condition.
#[test]
fn ordinary_duplicate_in_member_list() {
    let src = "class A { U8 a, a; };\n";
    assert!(ids(src).contains(&DiagId::DuplicateMember));
}

/// Three declarations of one ordinary name: the second and third each
/// repeat the name.
#[test]
fn ordinary_duplicate_repeats_cumulate() {
    let src = "class A { I64i m; I64i m; I64i m; };\n";
    let n = ids(src)
        .iter()
        .filter(|i| **i == DiagId::DuplicateMember)
        .count();
    assert_eq!(n, 2);
}

// -- Inheritance -------------------------------------------------------------

/// A duplicate of a base-class member name is the same condition (the
/// reference's member find walks the base chain).
#[test]
fn ordinary_duplicate_against_base_member() {
    let src = "class B { U8 a; };\nclass D: B { U8 a; };\n";
    assert!(
        ids(src).contains(&DiagId::DuplicateMember),
        "re-declaring the base's member name is the duplicate condition"
    );
}

/// Exempt names cross the base boundary cleanly: a `pad` in the base and
/// a `pad` in the derived class are both legal, each with its own
/// storage (the derived layout starts after the base).
#[test]
fn repeated_pad_across_inheritance() {
    let src = "class B { U8 pad; };\nclass D: B { U8 x; U8 pad; };\n";
    assert_eq!(ids(src), Vec::new());
    let d_size = with_analysis(src, |an| an.class("D").unwrap().published_size());
    assert_eq!(d_size, Some(3), "base pad (1) + x (1) + derived pad (1)");
}

/// An exempt name in the base still shadows for *lookup* through the
/// derived class when the derived class re-declares it (the derived
/// member is found first — the chain walk stops at the first hit).
#[test]
fn derived_repeat_shadows_base_for_lookup() {
    let src = "class B { U8 pad; };\nclass D: B { U32i pad; };\n";
    assert_eq!(ids(src), Vec::new());
    let off = with_analysis(src, |an| an.offset_path("D", &["pad".to_string()]));
    assert_eq!(off, Some(1), "the derived pad sits after the base's byte");
}

// -- Unions -------------------------------------------------------------------

/// Repeated exempt names inside a union are legal (the reference's
/// duplicate condition applies to union members through the same
/// `MemberAdd` path); the union's size is the maximum extent.
#[test]
fn repeated_pad_in_union_is_clean() {
    let src = "union U { U8 pad; U32i pad; U16i x; };\n";
    assert_eq!(ids(src), Vec::new());
    let size = with_analysis(src, |an| an.class("U").unwrap().published_size());
    assert_eq!(size, Some(4), "union extent = max(1, 4, 2)");
}

/// An ordinary duplicate inside a union is the same condition.
#[test]
fn ordinary_duplicate_in_union() {
    let src = "union U { U8 a; U8 a; };\n";
    assert!(ids(src).contains(&DiagId::DuplicateMember));
}

// -- Ordinary identifiers -------------------------------------------------------

/// `pad` and `reserved` remain ordinary identifiers everywhere else:
/// variables, function names, and parameters named either are clean.
#[test]
fn names_stay_ordinary_identifiers() {
    let src = "\nI64i pad;\nI64i reserved;\n\
               U0 pad() { \"x\\n\"; }\n\
               U0 f(I64i reserved) { \"y\\n\"; }\n";
    // `pad` is both a global variable and a function name in HolyC's
    // separate namespaces — neither is a keyword conflict.
    let d = diags(src);
    assert!(
        d.iter().all(|x| x.id != DiagId::DuplicateMember),
        "no member condition can fire outside a class: {d:?}"
    );
    assert!(
        !d.iter().any(|x| x.severity() == Severity::Error
            && x.id != DiagId::DuplicateMember
            && !matches!(x.id, DiagId::Redefinition)),
        "no error beyond any redefinition condition: {d:?}"
    );
}

/// A class member named `pad` does not collide with a global `pad`
/// variable (member names live in the class's own namespace).
#[test]
fn member_pad_vs_global_pad() {
    let src = "I64i pad;\nclass A { U8 pad; };\nU0 T() { \"p=%d\\n\",pad; }\n";
    let d = diags(src);
    assert!(!d.iter().any(|x| x.id == DiagId::DuplicateMember));
}
