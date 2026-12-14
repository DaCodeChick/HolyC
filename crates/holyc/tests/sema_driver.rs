// SPDX-License-Identifier: AGPL-3.0-only
//! End-to-end semantic-lane tests: the driver's `--sema` lane (lex,
//! parse, and M2 analysis), its diagnostic identities, and the
//! exit-status rule (any error-severity diagnostic ⇒ exit 1; warnings
//! alone ⇒ exit 0 — `docs/03-conformance-and-testing.md` §5).

use holyc::driver;
use holyc_frontend::dialect::{CompileMode, Dialect};

/// A warnings-only semantic run exits zero (the exit-status rule).
#[test]
fn warnings_alone_exit_zero() {
    let run = driver::sema_str(
        "t.hc",
        "I64i f() { I64i x; }\n",
        Dialect::HolyC,
        CompileMode::Jit,
    );
    assert_eq!(
        run.diag_ids,
        vec!["HC-D066".to_string(), "HC-D067".to_string()],
        "unused local + missing return value"
    );
    assert_eq!(run.warnings, 2);
    assert_eq!(run.errors, 0);
    assert_eq!(run.exit_code(), 0, "warnings never gate the exit status");
}

/// A semantic error exits nonzero.
#[test]
fn semantic_error_exits_one() {
    let run = driver::sema_str(
        "t.hc",
        "U0 f() { 5 = 3; }\n",
        Dialect::HolyC,
        CompileMode::Jit,
    );
    assert_eq!(run.diag_ids, vec!["HC-D003".to_string()]);
    assert_eq!(run.exit_code(), 1);
}

/// A cleanly analyzed unit emits nothing.
#[test]
fn clean_unit_sema_clean() {
    let src = "class P { I64i x; I64i y; };\n\
               I64i mid(P *p) { return p->x + p->y; }\n\
               \"%d\", mid;\n";
    let run = driver::sema_str("t.hc", src, Dialect::HolyC, CompileMode::Jit);
    assert!(run.diag_ids.is_empty(), "unexpected: {:?}", run.diag_ids);
    assert_eq!(run.exit_code(), 0);
}

/// Sema does not run on a partially parsed unit (the parser latches at
/// its first error; analyzing a partial tree would cascade).
#[test]
fn parse_errors_suppress_sema() {
    // The parse error (HC-D044) is present; a *second* construct that
    // would add a semantic diagnostic on a clean parse does not.
    let run = driver::sema_str(
        "t.hc",
        "U0 f() { I64i x;\n", // missing '}' — parse error
        Dialect::HolyC,
        CompileMode::Jit,
    );
    assert!(
        !run.diag_ids.is_empty(),
        "the parse error must be reported: {:?}",
        run.diag_ids
    );
    assert!(
        !run.diag_ids.iter().any(|d| d == "HC-D066"),
        "sema must not run on a partial unit: {:?}",
        run.diag_ids
    );
}

/// The `import`-in-JIT condition fires in the driver's JIT-mode semantic
/// lane (mode-sensitive sema).
#[test]
fn import_jit_lane() {
    let run = driver::sema_str(
        "t.hc",
        "import I64i Foo();\n",
        Dialect::HolyC,
        CompileMode::Jit,
    );
    assert_eq!(run.diag_ids, vec!["HC-D017".to_string()]);
    // The same source under AOT is clean at declaration level.
    let run = driver::sema_str(
        "t.hc",
        "import I64i Foo();\n",
        Dialect::HolyC,
        CompileMode::Aot,
    );
    assert!(run.diag_ids.is_empty(), "{:?}", run.diag_ids);
}

/// CLI: `--sema` runs the semantic lane; `--json` renders diagnostics with
/// preserved arguments; the exit status reflects severity.
#[test]
fn cli_sema_lane_end_to_end() {
    let dir = std::env::temp_dir().join("holyc-cli-sema-test");
    std::fs::create_dir_all(&dir).expect("temp dir");
    // Warnings only: exit 0, diagnostics still rendered.
    let warn = dir.join("warn.hc");
    std::fs::write(&warn, "I64i f() { I64i x; }\n").expect("write");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_holyc"))
        .args(["--sema", "--json"])
        .arg(&warn)
        .output()
        .expect("run holyc");
    assert_eq!(out.status.code(), Some(0), "warnings exit 0");
    let json = String::from_utf8(out.stdout).expect("utf-8");
    assert!(
        json.contains("HC-D066") && json.contains("HC-D067"),
        "{json}"
    );
    // Error: exit 1 with the argument preserved.
    let err = dir.join("err.hc");
    std::fs::write(&err, "I64i f(I64i a); U0 g() { f(1,2); }\n").expect("write");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_holyc"))
        .args(["--sema", "--json"])
        .arg(&err)
        .output()
        .expect("run holyc");
    assert_eq!(out.status.code(), Some(1));
    let json = String::from_utf8(out.stdout).expect("utf-8");
    assert!(
        json.contains("\"id\":\"HC-D065\"") && json.contains("\"args\":[{\"int\":2},{\"int\":1}]"),
        "argument-preserving JSON: {json}"
    );
    // Flag combination refused.
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_holyc"))
        .args(["--parse-only", "--sema"])
        .arg(&warn)
        .output()
        .expect("run holyc");
    assert!(
        matches!(out.status.code(), Some(1) | Some(2)),
        "refused flag combination exits nonzero"
    );
    std::fs::remove_dir_all(&dir).ok();
}
