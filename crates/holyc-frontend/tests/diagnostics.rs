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

/// F9: JSON output preserves diagnostic arguments without information loss
/// relative to the human-readable output — every argument (text and
/// integer) appears in the JSON `args` array in order, correctly escaped
/// and deterministically serialized.
#[test]
fn json_preserves_arguments() {
    // Text argument: the undefined-identifier name.
    let d = Diagnostic::new(
        DiagId::UndefinedIdentifier,
        Some(span()),
        vec![Arg::Text("MY_NAME".into())],
    );
    let j = render_json(&d, &["t.hc"]);
    assert!(j.contains("\"args\":[{\"text\":\"MY_NAME\"}]"), "{j}");
    // The human form must carry the same information.
    let h = render_human(&d, &["t.hc"]);
    assert!(h.contains("MY_NAME"), "{h}");
    // Integer argument: the nesting context + limit pair.
    let d = Diagnostic::new(
        DiagId::NestingTooDeep,
        Some(span()),
        vec![Arg::Text("expression".into()), Arg::Int(128)],
    );
    let j = render_json(&d, &["t.hc"]);
    assert!(
        j.contains("\"args\":[{\"text\":\"expression\"},{\"int\":128}]"),
        "{j}"
    );
    // Determinism: repeated renders are byte-identical.
    assert_eq!(j, render_json(&d, &["t.hc"]));
    // No arguments: the `args` key is omitted (not an empty array).
    let d = Diagnostic::new(DiagId::MissingSwitchEnd, Some(span()), Vec::new());
    assert!(!render_json(&d, &["t.hc"]).contains("\"args\""));
}

/// F9: argument escaping — quotes, backslashes, and control characters in
/// argument text survive a JSON round-trip exactly.
#[test]
fn json_argument_escaping() {
    let tricky = "a\"b\\c\n\u{7f}";
    let d = Diagnostic::new(
        DiagId::UndefinedIdentifier,
        Some(span()),
        vec![Arg::Text(tricky.into())],
    );
    let j = render_json(&d, &["t.hc"]);
    // The escaped forms appear verbatim in the output.
    assert!(j.contains("a\\\"b\\\\c\\n"), "{j}");
    // Round-trip: extract the text value and compare.
    let key = "{\"text\":\"";
    let start = j.find(key).expect("text arg") + key.len();
    let rest = &j[start..];
    let end = rest.find("\"}]").expect("closing");
    let decoded = rest[..end]
        .replace("\\\\", "\u{0}")
        .replace("\\\"", "\"")
        .replace("\\n", "\n")
        .replace('\u{0}', "\\");
    assert_eq!(decoded, tricky);
    // The human form carries the same argument text (appended form).
    let h = render_human(&d, &["t.hc"]);
    assert!(h.contains(tricky), "{h}");
}

/// F9 end-to-end: a lexer include-file failure renders in JSON with its
/// argument (the resolved target name) intact.
#[test]
fn json_include_failure_keeps_arguments() {
    use holyc_frontend::dialect::CompilerOptions;
    use holyc_frontend::lexer::Lexer;
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.set_file_reader(Box::new(|_| None));
    lx.push_str_source("main.hc", "#include \"nope\"\n");
    let _: Vec<_> = lx.token_names().collect();
    let j = render_json_array(lx.diagnostics(), &["main.hc"]);
    assert!(j.contains("\"id\":\"HC-C001\""), "{j}");
    assert!(j.contains("\"args\":[{\"text\":\"nope.HC\"}]"), "{j}");
    // Human form carries the same argument.
    let h = render_human(&lx.diagnostics()[0], &["main.hc"]);
    assert!(h.contains("nope.HC"), "{h}");
}

/// Lexer-side exception to single-error reporting: the parser latches at
/// the first error, but the lexer records *every* condition instance it
/// encounters (constant-expression errors are recoverable; lexical errors
/// continue past the offending literal). A single run therefore may carry
/// multiple lexer diagnostics — conformance manifests pin the exact
/// ordered list (`docs/03` §5).
#[test]
fn lexer_reports_multiple_errors() {
    use holyc_frontend::dialect::CompilerOptions;
    use holyc_frontend::lexer::Lexer;
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source(
        "t.hc",
        "#if NOPE1\n1\n#endif\n#if NOPE2\n2\n#endif\n'aaaaaaaaaa'\n",
    );
    let _: Vec<_> = lx.token_names().collect();
    let ids: Vec<_> = lx.diagnostics().iter().map(|d| d.id).collect();
    assert_eq!(
        ids,
        [
            DiagId::UndefinedIdentifier,
            DiagId::UndefinedIdentifier,
            DiagId::CharConstTooLong,
        ],
        "each condition instance must be reported, in order"
    );
    assert_eq!(lx.error_count(), 3);
}
