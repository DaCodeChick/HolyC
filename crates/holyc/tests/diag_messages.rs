// SPDX-License-Identifier: AGPL-3.0-only
//! End-to-end diagnostic-identity tests: each construct below must emit the
//! expected diagnostic condition (its stable `HC-D###` code), and the run's
//! exit status must reflect error severity.
//!
//! These assert diagnostic *identity* and exit behavior — never message
//! wording. Messages are original and are not part of the conformance
//! surface (see `AGENTS.md`, Design principles); the stable codes are.

use holyc::driver;
use holyc_frontend::dialect::Dialect;

/// `(fixture source, expected diagnostic code)`.
const CASES: &[(&str, &str)] = &[
    (
        "U0 F(I64 x) { switch (x) { start: a=1; } }\n",
        "HC-D021", // switch 'start:' group without 'end:'
    ),
    ("U0 F() { try { a=1; } }\n", "HC-D022"), // try without catch
    ("break;\n", "HC-D024"),                  // break outside loop/switch
    ("return 1;\n", "HC-D025"),               // return-with-value at file scope
    ("F32 x;\n", "HC-D034"),                  // unimplemented type -> expected type
    ("U0 Bad(U8 arr[10]) { }\n", "HC-D030"),  // array parameter
    ("class A { U8 a; };\nclass C : A, B { U8 c; };\n", "HC-D015"), // second base class
    ("top:\n", "HC-D027"),                    // label at global scope
    ("U0 F() { extern void G(); }\n", "HC-D029"), // global-only decl in function
    ("U0 F() { I64 ***** x; }\n", "HC-D032"), // pointer too deep
    ("U0 F() { x=(I64i)y; }\n", "HC-D010"),   // prefix cast
    ("U0 F() { I64 i; do i++ while (i<10) }\n", "HC-D044"), // do..while missing trailing ';'
    ("#define FOO(a) a+1\n", "HC-D060"),      // function-like #define
];

/// Each case emits its expected diagnostic identity and exits nonzero.
#[test]
fn constructs_emit_expected_diagnostic_identities() {
    for (src, want) in CASES {
        let run = driver::parse_str("t.hc", src, Dialect::HolyC);
        assert!(
            run.diag_ids.iter().any(|id| id == want),
            "{src:?}: expected {want} among {:?}\nrendered: {:?}",
            run.diag_ids,
            run.diagnostics
        );
        assert_eq!(
            run.exit_code(),
            1,
            "{src:?}: an error-severity diagnostic must exit 1"
        );
    }
}

/// A clean program emits no diagnostics and exits zero.
#[test]
fn clean_program_exits_zero() {
    let run = driver::parse_str("t.hc", "U0 F(I64 x) { return x; }\n", Dialect::HolyC);
    assert!(run.diag_ids.is_empty(), "unexpected: {:?}", run.diag_ids);
    assert_eq!(run.exit_code(), 0);
}

/// Every case's diagnostic identity resolves through the registry to a
/// non-empty condition and error severity (the identity/condition/severity
/// half of the docs/03 §5 assertion requirement; the span half is asserted
/// by `spans_match_expected_positions` and the conformance manifests).
#[test]
fn case_identities_have_conditions_and_severity() {
    use holyc_frontend::diag::{DiagId, Severity};
    for (_, want) in CASES {
        let id = DiagId::ALL
            .iter()
            .copied()
            .find(|v| v.formatted() == *want)
            .unwrap_or_else(|| panic!("{want} is not a registry condition"));
        assert!(!id.condition().is_empty(), "{want} has no condition");
        assert_eq!(id.severity(), Severity::Error, "{want} severity");
    }
}

/// Diagnostic spans are reported for every case and point inside the
/// fixture (line ≥ 1, column ≥ 1); the exact positions for the conformance
/// fixtures are pinned by `expect_diag_spans` in the manifests.
#[test]
fn spans_match_expected_positions() {
    for (src, want) in CASES {
        let run = driver::parse_str("t.hc", src, Dialect::HolyC);
        let idx = run
            .diag_ids
            .iter()
            .position(|id| id == want)
            .unwrap_or_else(|| panic!("{src:?}: {want} missing"));
        let span = &run.diag_spans[idx];
        assert_ne!(span, "-", "{src:?}: {want} must carry a span");
        let (line, col) = span.split_once(':').expect("line:col");
        let line: u32 = line.parse().expect("line number");
        let col: u32 = col.parse().expect("column number");
        assert!(line >= 1 && col >= 1, "{src:?}: {want} span {span}");
    }
    // A known exact position: the unclosed `start:` group is reported at
    // the next top-level construct — hand-derived from the fixture text.
    let run = driver::parse_str(
        "t.hc",
        "U0 F(I64 i) { switch (i) { start: case 1: break; } }\n",
        Dialect::HolyC,
    );
    assert_eq!(run.diag_spans, ["1:50"], "switch `}}` at column 50");
}

/// CLI `--json` (F9): the JSON form preserves every diagnostic argument
/// without information loss versus the human-readable form, including for
/// an include-file failure, and the exit status still reflects severity.
#[test]
fn cli_json_preserves_arguments() {
    let dir = std::env::temp_dir().join("holyc-cli-json-test");
    std::fs::create_dir_all(&dir).expect("temp dir");
    let src = dir.join("incfail.hc");
    std::fs::write(&src, "#include \"nope\"\n").expect("write fixture");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_holyc"))
        .args(["--parse-only", "--json"])
        .arg(&src)
        .output()
        .expect("run holyc");
    assert_eq!(out.status.code(), Some(1), "error severity exits 1");
    let json = String::from_utf8(out.stdout).expect("utf-8 stdout");
    // The include-failure argument (resolved target name) survives JSON.
    assert!(
        json.contains("\"id\":\"HC-C001\"") && json.contains("\"args\":[{\"text\":\"nope.HC\"}]"),
        "JSON must preserve the argument: {json}"
    );
    // Determinism: a second run is byte-identical.
    let out2 = std::process::Command::new(env!("CARGO_BIN_EXE_holyc"))
        .args(["--parse-only", "--json"])
        .arg(&src)
        .output()
        .expect("run holyc");
    assert_eq!(json, String::from_utf8(out2.stdout).expect("utf-8"));
    std::fs::remove_dir_all(&dir).ok();
}

/// CLI `--json` with an integer-argument diagnostic (nesting limit) and a
/// clean run (empty array).
#[test]
fn cli_json_int_args_and_clean_run() {
    let dir = std::env::temp_dir().join("holyc-cli-json-test2");
    std::fs::create_dir_all(&dir).expect("temp dir");
    // Deep unary chain: HC-C006 with text + int arguments.
    let deep = dir.join("deep.hc");
    std::fs::write(&deep, format!("I64 x = {}x;\n", "- ".repeat(4096))).expect("write");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_holyc"))
        .args(["--parse-only", "--json"])
        .arg(&deep)
        .output()
        .expect("run holyc");
    let json = String::from_utf8(out.stdout).expect("utf-8");
    assert!(
        json.contains("\"args\":[{\"text\":\"expression\"},{\"int\":128}]"),
        "int argument must survive JSON: {json}"
    );
    // Clean run: empty JSON array, exit 0.
    let clean = dir.join("clean.hc");
    std::fs::write(&clean, "U0 F(I64 x) { return x; }\n").expect("write");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_holyc"))
        .args(["--parse-only", "--json"])
        .arg(&clean)
        .output()
        .expect("run holyc");
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8(out.stdout).expect("utf-8").trim(), "[]");
    std::fs::remove_dir_all(&dir).ok();
}
