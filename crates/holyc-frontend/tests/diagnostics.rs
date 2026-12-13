// SPDX-License-Identifier: AGPL-3.0-only
//! Diagnostics-infrastructure tests (M0 acceptance).

use holyc_frontend::diag::{
    self, Arg, CATALOG, Diagnostic, DiagnosticClass, DiagnosticId, Dialect, FileId, Position,
    Severity, Span,
};

fn diag(id: u16, args: Vec<Arg>, span: Option<Span>) -> Diagnostic {
    Diagnostic::new(
        DiagnosticClass::Language,
        DiagnosticId(id),
        Severity::Error,
        span,
        args,
    )
}

fn span() -> Span {
    Span {
        file: FileId(0),
        start: Position { line: 12, col: 5 },
        end: Position { line: 12, col: 9 },
    }
}

#[test]
fn catalog_ids_are_unique_and_ordered() {
    let mut ids: Vec<u16> = CATALOG.iter().map(|e| e.id.0).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "duplicate catalog IDs");
    assert!(
        ids.iter()
            .enumerate()
            .all(|(i, &id)| u64::from(id) == u64::try_from(i).unwrap() + 1),
        "catalog IDs must be dense from 1"
    );
}

#[test]
fn catalog_messages_are_nonempty_and_citations_present() {
    for e in CATALOG {
        assert!(!e.message.is_empty(), "empty message for {:?}", e.id);
        assert!(!e.source.is_empty(), "missing citation for {:?}", e.id);
        assert!(!e.condition.is_empty(), "missing condition for {:?}", e.id);
    }
}

#[test]
fn catalog_seed_covers_documented_conditions() {
    // The M0 seed covers the 41 messages grouped in
    // research/holyc/conformance/06-errors.md §§2–6 (of 82 total reference
    // messages; the remainder is enumerated at M1/M2). Spot-check the
    // conformance-critical ones called out across the docs.
    for expected in [
        "Missing 'end' at ",
        "switch range error at ",
        "Too many *'s at ",
        "Duplicate case at ",
        "Use TempleOS postfix typecasting at ",
    ] {
        assert!(
            CATALOG.iter().any(|e| e.message == expected),
            "catalog missing conformance-critical message {expected:?}"
        );
    }
}

#[test]
fn lookup_roundtrips() {
    let e = diag::lookup(DiagnosticId(19)).unwrap();
    assert_eq!(e.message, "switch range error at ");
    assert!(diag::lookup(DiagnosticId(999)).is_none());
}

#[test]
fn zealc_postfix_typecast_reword() {
    let d = diag(10, vec![], None);
    let holy = diag::render_human(&d, Dialect::HolyC, &["t.hc"]);
    let zeal = diag::render_human(&d, Dialect::ZealC, &["t.hc"]);
    assert!(holy.contains("Use TempleOS postfix typecasting at "));
    assert!(zeal.contains("Use ZealOS postfix typecasting at "));
}

#[test]
fn human_render_preserves_reference_prefix_and_location() {
    let d = diag(21, vec![], Some(span()));
    let s = diag::render_human(&d, Dialect::HolyC, &["t.hc"]);
    assert_eq!(s, "error[HC-D021]: Missing 'end' at  t.hc:12:5");
}

#[test]
fn human_render_appends_unfilled_args() {
    let d = diag(1, vec![Arg::Text("Foo".into())], None);
    let s = diag::render_human(&d, Dialect::HolyC, &[]);
    assert!(
        s.ends_with("Foo"),
        "argument must not be silently dropped: {s}"
    );
}

#[test]
fn json_render_is_deterministic_and_minimally_escaped() {
    let d = diag(3, vec![], Some(span()));
    let a = diag::render_json(&d, Dialect::HolyC, &["a\"b.hc"]);
    let b = diag::render_json(&d, Dialect::HolyC, &["a\"b.hc"]);
    assert_eq!(a, b);
    assert!(a.starts_with("{\"class\":\"D\",\"id\":\"HC-D003\""));
    assert!(a.contains("\\\""), "quote in file name must be escaped");
    assert!(a.contains("\"line\":12"), "line must be a JSON number");
    assert!(a.contains("\"col\":5"));
    // No span → no location keys.
    let d2 = diag(3, vec![], None);
    let j = diag::render_json(&d2, Dialect::HolyC, &[]);
    assert!(!j.contains("\"line\""));
}

#[test]
fn json_array_render() {
    let ds = [diag(1, vec![], None), diag(2, vec![], Some(span()))];
    let j = diag::render_json_array(&ds, Dialect::HolyC, &["t.hc"]);
    assert!(j.starts_with("[{"), "{j}");
    assert!(j.ends_with("}]"), "{j}");
    assert_eq!(j.matches("\"class\":\"D\"").count(), 2);
}

#[test]
fn non_language_class_renders_placeholder_with_id() {
    let d = Diagnostic::new(
        DiagnosticClass::Target,
        DiagnosticId(1),
        Severity::Error,
        None,
        vec![],
    );
    let s = diag::render_human(&d, Dialect::HolyC, &[]);
    assert!(s.contains("error[HC-T001]"), "{s}");
    assert!(s.contains("T-class"), "{s}");
}
