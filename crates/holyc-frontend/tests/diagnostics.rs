// SPDX-License-Identifier: AGPL-3.0-only
//! Diagnostics-infrastructure tests.

use holyc_frontend::diag::{
    Arg, DiagId, Diagnostic, DiagnosticClass, FileId, Position, Severity, Span, render_human,
    render_json, render_json_array,
};

fn span() -> Span {
    Span {
        file: FileId(0),
        start: Position { line: 12, col: 5 },
        end: Position { line: 12, col: 9 },
    }
}

/// A `Diagnostic` derives its class and severity from its typed identity; a
/// diagnostic can never carry a class/severity that contradicts its identity.
#[test]
fn diagnostic_derives_class_and_severity() {
    let d = Diagnostic::new(DiagId::MissingSwitchEnd, Some(span()), Vec::new());
    assert_eq!(d.class(), DiagnosticClass::Language);
    assert_eq!(d.severity(), Severity::Error);
    assert_eq!(d.id.formatted(), "HC-D021");

    let w = Diagnostic::new(DiagId::AssertFailed, None, Vec::new());
    assert_eq!(w.severity(), Severity::Warning);

    let c = Diagnostic::new(DiagId::IncludeOpen, None, Vec::new());
    assert_eq!(c.class(), DiagnosticClass::Compiler);
    assert_eq!(c.id.formatted(), "HC-C001");
}

/// Human rendering is `<severity>[<code>]: <message> <file>:<line>:<col>`.
#[test]
fn human_render_format() {
    let d = Diagnostic::new(DiagId::MissingSwitchEnd, Some(span()), Vec::new());
    let s = render_human(&d, &["t.hc"]);
    assert!(s.starts_with("error[HC-D021]: "), "{s}");
    assert!(s.ends_with(" t.hc:12:5"), "{s}");
    assert!(s.contains("switch 'start:'"), "{s}");
}

/// Surplus template arguments are appended, never silently dropped.
#[test]
fn human_render_appends_unfilled_args() {
    let d = Diagnostic::new(DiagId::IdentTooLong, None, vec![Arg::Text("Foo".into())]);
    let s = render_human(&d, &[]);
    assert!(s.ends_with("Foo"), "argument must not be dropped: {s}");
}

/// JSON rendering is deterministic and minimally escaped.
#[test]
fn json_render_is_deterministic_and_minimally_escaped() {
    let d = Diagnostic::new(DiagId::NotAssignable, Some(span()), Vec::new());
    let a = render_json(&d, &["a\"b.hc"]);
    let b = render_json(&d, &["a\"b.hc"]);
    assert_eq!(a, b);
    assert!(a.starts_with("{\"class\":\"D\",\"id\":\"HC-D003\""), "{a}");
    assert!(a.contains("\\\""), "quote in file name must be escaped");
    assert!(a.contains("\"line\":12"), "line must be a JSON number");
    assert!(a.contains("\"col\":5"));
    // No span → no location keys.
    let d2 = Diagnostic::new(DiagId::NotAssignable, None, Vec::new());
    let j = render_json(&d2, &[]);
    assert!(!j.contains("\"line\""));
}

/// JSON array rendering.
#[test]
fn json_array_render() {
    let ds = [
        Diagnostic::new(DiagId::IdentTooLong, None, Vec::new()),
        Diagnostic::new(DiagId::CharConstTooLong, Some(span()), Vec::new()),
    ];
    let j = render_json_array(&ds, &["t.hc"]);
    assert!(j.starts_with("[{"), "{j}");
    assert!(j.ends_with("}]"), "{j}");
    assert_eq!(j.matches("\"class\":\"D\"").count(), 2);
}
