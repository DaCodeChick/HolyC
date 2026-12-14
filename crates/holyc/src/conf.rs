// SPDX-License-Identifier: AGPL-3.0-only
//! Conformance harness skeleton (`docs/03-conformance-and-testing.md` §4).
//!
//! # Status (M1)
//!
//! The harness *infrastructure* is real: manifest parsing, a command-kind
//! runner, status gating (active vs deferred/advisory), deterministic
//! ordering, and a JSON report artifact. From M1 the in-process
//! `kind = "unit"`/`"diag"` runner exists (lex + parse + diagnostic comparison via
//! [`holyc_frontend`]); the remaining compiler-driven modes (`--jit`,
//! `--aot`, `--bytes`) are recognized by the CLI but refuse to run until
//! the corresponding milestone exists — they are never faked.
//!
//! # Manifest format (M0 subset)
//!
//! One file per test, `*.toml`-shaped but parsed by a small purpose-built
//! reader (no TOML dependency at M0 — see `conformance/README.md`):
//!
//! ```text
//! id          = "SELFTEST-01"        # required; corpus ID verbatim for real tests
//! dialect     = "holyC"              # holyC | zealc | both
//! kind        = "command"            # command | unit | diag (M1) | sema (M2) | exec (M3)
//! targets     = ["any"]              # x86_64 | aarch64 | any
//! evidence    = "source-derived"     # source-derived | verified
//! status      = "active"             # active | deferred | advisory
//! command     = ["/bin/echo", "hi"]  # required for kind = "command"
//! expect_exit = 0
//! expect_stdout = "hi\n"             # optional; \n \" \\ escapes
//! source      = "fixtures/x.hc"      # required for kind = unit|diag|sema|exec (manifest-dir relative)
//! entry       = "T1"                 # optional; exec entry (default: __holyc_init)
//! expect_diag = ["HC-D044"]          # diag: exact ordered IDs; unit: optional
//! expect_diag_spans = ["3:1", "-"]   # optional: exact ordered `<line>:<col>` span starts (`-` = no span)
//! ```
//!
//! Lines starting with `#` are comments. Unknown keys are an error (the
//! schema is strict on purpose: manifests are conformance artifacts).

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use thiserror::Error;

/// Test status gating (`docs/03` §4): only `active` tests gate the suite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Gates the suite.
    Active,
    /// Reported, never gates (milestone not reached).
    Deferred,
    /// Reported, never gates (advisory fixtures pending ground truth).
    Advisory,
}

/// Dialect applicability of a test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialectApp {
    /// HolyC only.
    HolyC,
    /// ZealC only.
    ZealC,
    /// Both dialects (differential tests).
    Both,
}

/// One conformance test manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// Test ID (corpus ID verbatim for migrated tests).
    pub id: String,
    /// Dialect applicability.
    pub dialect: DialectApp,
    /// Test kind; `command` is the only kind executable at M0.
    pub kind: String,
    /// Target applicability tags (`any`, `x86_64`, `aarch64`, …).
    pub targets: Vec<String>,
    /// Evidence class of the expected result.
    pub evidence: String,
    /// Status gating.
    pub status: Status,
    /// Command argv (kind = `command`).
    pub command: Vec<String>,
    /// Expected process exit status.
    pub expect_exit: i32,
    /// Expected stdout, `None` = not asserted.
    pub expect_stdout: Option<String>,
    /// Source file for `kind = "unit"`/`"diag"` (manifest-directory relative).
    pub source: String,
    /// Entry function for `kind = "exec"` (defaults to the synthetic
    /// top-level init, `__holyc_init`).
    pub entry: Option<String>,
    /// Expected diagnostic IDs in emission order (required for `diag`).
    pub expect_diag: Vec<String>,
    /// Expected diagnostic span starts in emission order (`<line>:<col>`;
    /// `-` for a diagnostic without a span). Optional for `unit`/`diag`;
    /// when present it must match exactly (the span half of the conformance
    /// assertion requirement, `docs/03` §5).
    pub expect_diag_spans: Vec<String>,
    /// Source path (for report provenance).
    pub path: String,
}

/// A manifest parse failure.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ManifestError {
    /// File could not be read.
    #[error("reading {path}: {source}")]
    Io {
        /// Path of the manifest.
        path: String,
        /// Underlying I/O error.
        source: std::io::Error,
    },
    /// A required key is missing.
    #[error("{path}: missing required key {key:?}")]
    MissingKey {
        /// Manifest path.
        path: String,
        /// Missing key.
        key: &'static str,
    },
    /// A key/value is malformed or out of schema.
    #[error("{path}:{line}: {message}")]
    Parse {
        /// Manifest path.
        path: String,
        /// 1-based line number.
        line: usize,
        /// What is wrong.
        message: String,
    },
}

/// Parses one manifest file (strict schema, M0 subset).
///
/// # Errors
///
/// [`ManifestError`] on I/O failure, missing required keys, or any schema
/// violation. Unknown keys are rejected so manifests cannot silently drift.
pub fn parse_manifest(path: &Path) -> Result<Manifest, ManifestError> {
    let text = std::fs::read_to_string(path).map_err(|e| ManifestError::Io {
        path: path.display().to_string(),
        source: e,
    })?;
    let p = path.display().to_string();

    let mut id = None;
    let mut dialect = None;
    let mut kind = None;
    let mut targets = None;
    let mut evidence = None;
    let mut status = None;
    let mut command = None;
    let mut expect_exit = None;
    let mut expect_stdout = None;
    let mut entry = None;
    let mut source = None;
    let mut expect_diag = None;
    let mut expect_diag_spans = None;

    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line_no = i + 1;
        let Some((key, value)) = line.split_once('=') else {
            return Err(ManifestError::Parse {
                path: p.clone(),
                line: line_no,
                message: format!("expected `key = value`, got {line:?}"),
            });
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "id" => id = Some(norm_id(&parse_string(&p, line_no, value)?)),
            "dialect" => {
                dialect = Some(parse_dialect(
                    &p,
                    line_no,
                    &parse_string(&p, line_no, value)?,
                )?)
            }
            "kind" => kind = Some(parse_string(&p, line_no, value)?),
            "targets" => targets = Some(parse_string_array(&p, line_no, value)?),
            "evidence" => evidence = Some(parse_string(&p, line_no, value)?),
            "status" => {
                status = Some(parse_status(
                    &p,
                    line_no,
                    &parse_string(&p, line_no, value)?,
                )?)
            }
            "command" => command = Some(parse_string_array(&p, line_no, value)?),
            "expect_exit" => {
                expect_exit = Some(value.parse::<i32>().map_err(|_| ManifestError::Parse {
                    path: p.clone(),
                    line: line_no,
                    message: format!("expect_exit must be an integer, got {value:?}"),
                })?)
            }
            "expect_stdout" => {
                expect_stdout = Some(parse_string(&p, line_no, value)?);
            }
            "source" => source = Some(parse_string(&p, line_no, value)?),
            "entry" => entry = Some(parse_string(&p, line_no, value)?),
            "expect_diag" => expect_diag = Some(parse_string_array(&p, line_no, value)?),
            "expect_diag_spans" => {
                expect_diag_spans = Some(parse_string_array(&p, line_no, value)?)
            }
            other => {
                return Err(ManifestError::Parse {
                    path: p.clone(),
                    line: line_no,
                    message: format!("unknown key {other:?} (strict schema)"),
                });
            }
        }
    }

    Ok(Manifest {
        id: id.ok_or_else(|| ManifestError::MissingKey {
            path: p.clone(),
            key: "id",
        })?,
        dialect: dialect.ok_or_else(|| ManifestError::MissingKey {
            path: p.clone(),
            key: "dialect",
        })?,
        kind: kind.ok_or_else(|| ManifestError::MissingKey {
            path: p.clone(),
            key: "kind",
        })?,
        targets: targets.ok_or_else(|| ManifestError::MissingKey {
            path: p.clone(),
            key: "targets",
        })?,
        evidence: evidence.ok_or_else(|| ManifestError::MissingKey {
            path: p.clone(),
            key: "evidence",
        })?,
        status: status.ok_or_else(|| ManifestError::MissingKey {
            path: p.clone(),
            key: "status",
        })?,
        command: command.unwrap_or_default(),
        entry,
        expect_exit: expect_exit.unwrap_or(0),
        expect_stdout,
        source: source.unwrap_or_default(),
        expect_diag: expect_diag.unwrap_or_default(),
        expect_diag_spans: expect_diag_spans.unwrap_or_default(),
        path: p,
    })
}

fn parse_dialect(path: &str, line: usize, s: &str) -> Result<DialectApp, ManifestError> {
    match s {
        "holyC" => Ok(DialectApp::HolyC),
        "zealc" => Ok(DialectApp::ZealC),
        "both" => Ok(DialectApp::Both),
        other => Err(ManifestError::Parse {
            path: path.to_string(),
            line,
            message: format!("dialect must be holyC|zealc|both, got {other:?}"),
        }),
    }
}

fn parse_status(path: &str, line: usize, s: &str) -> Result<Status, ManifestError> {
    match s {
        "active" => Ok(Status::Active),
        "deferred" => Ok(Status::Deferred),
        "advisory" => Ok(Status::Advisory),
        other => Err(ManifestError::Parse {
            path: path.to_string(),
            line,
            message: format!("status must be active|deferred|advisory, got {other:?}"),
        }),
    }
}

fn parse_string(path: &str, line: usize, value: &str) -> Result<String, ManifestError> {
    let inner = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .ok_or_else(|| ManifestError::Parse {
            path: path.to_string(),
            line,
            message: format!("expected a quoted string, got {value:?}"),
        })?;
    unescape(inner).ok_or_else(|| ManifestError::Parse {
        path: path.to_string(),
        line,
        message: "bad escape sequence (allowed: \\n \\r \\t \\\" \\\\)".into(),
    })
}

fn parse_string_array(path: &str, line: usize, value: &str) -> Result<Vec<String>, ManifestError> {
    let inner = value
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .ok_or_else(|| ManifestError::Parse {
            path: path.to_string(),
            line,
            message: format!("expected a [string, ...] array, got {value:?}"),
        })?
        .trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for item in inner.split(',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        out.push(parse_string(path, line, item)?);
    }
    Ok(out)
}

fn unescape(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    loop {
        match chars.next() {
            None => return Some(out),
            Some('\\') => match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(_) | None => return None,
            },
            Some(c) => out.push(c),
        }
    }
}

/// Normalization for IDs (report keys); keeps report output deterministic.
fn norm_id(s: &str) -> String {
    s.trim().to_string()
}

/// Outcome of running one manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Test ran and matched expectations.
    Pass,
    /// Test ran and mismatched.
    Fail(Vec<String>),
    /// Test was skipped (deferred/advisory status, or kind not executable).
    Skipped(String),
}

/// Runs one manifest and compares against expectations.
///
/// `parse_only` enables the `unit`/`diag` kinds (the `docs/03` §4 fast
/// lane); without it they are skipped with an explicit reason.
pub fn run_manifest(m: &Manifest, parse_only: bool) -> Outcome {
    if m.status != Status::Active {
        return Outcome::Skipped(format!("status = {:?}", m.status));
    }
    if m.kind == "unit" || m.kind == "diag" {
        if !parse_only {
            return Outcome::Skipped("kind unit|diag requires the --parse-only runner mode".into());
        }
        return run_parse_manifest(m);
    }
    if m.kind == "exec" {
        // The execution lane (M3): the full in-process JIT pipeline.
        if parse_only {
            return Outcome::Skipped(
                "kind exec requires the default runner mode (not --parse-only)".into(),
            );
        }
        return run_exec_manifest(m);
    }
    if m.kind == "sema" {
        // The semantic lane (lex + parse + M2 sema) runs in the default
        // runner mode; `--parse-only` refuses it explicitly.
        if parse_only {
            return Outcome::Skipped(
                "kind sema requires the default runner mode (not --parse-only)".into(),
            );
        }
        return run_sema_manifest(m);
    }
    if m.kind != "command" {
        return Outcome::Skipped(format!(
            "kind {:?} requires the compiler pipeline (roadmap M3+); the runner executes kind = \"command\", kind = \"unit\"/\"diag\" (with --parse-only), and kind = \"sema\" (default mode)",
            m.kind
        ));
    }
    if m.command.is_empty() {
        return Outcome::Fail(vec!["active command test with empty command".into()]);
    }
    let output = Command::new(&m.command[0]).args(&m.command[1..]).output();
    let output = match output {
        Ok(o) => o,
        Err(e) => return Outcome::Fail(vec![format!("spawn failed: {e}")]),
    };
    let mut failures = Vec::new();
    let code = output.status.code().unwrap_or(-1);
    if code != m.expect_exit {
        failures.push(format!("exit: expected {}, got {code}", m.expect_exit));
    }
    if let Some(expected) = &m.expect_stdout {
        let got = String::from_utf8_lossy(&output.stdout);
        if &got != expected {
            failures.push(format!("stdout: expected {expected:?}, got {got:?}"));
        }
    }
    if failures.is_empty() {
        Outcome::Pass
    } else {
        Outcome::Fail(failures)
    }
}

/// One line of a run report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportLine {
    /// Test ID.
    pub id: String,
    /// Outcome.
    pub outcome: Outcome,
    /// Manifest path.
    pub path: String,
}

/// Runs one `kind = "unit"`/`"diag"` manifest in-process: lex + parse the
/// source file and compare the exit-status rule (any error-severity
/// diagnostic) and, when asserted, the exact ordered diagnostic-ID list.
fn run_parse_manifest(m: &Manifest) -> Outcome {
    if m.source.is_empty() {
        return Outcome::Fail(vec!["unit|diag test without `source`".into()]);
    }
    if m.kind == "diag" && m.expect_diag.is_empty() {
        return Outcome::Fail(vec!["diag test without `expect_diag`".into()]);
    }
    let manifest_dir = Path::new(&m.path)
        .parent()
        .unwrap_or(Path::new("."))
        .to_path_buf();
    let source = manifest_dir.join(&m.source);
    let dialect = match m.dialect {
        DialectApp::HolyC => holyc_frontend::dialect::Dialect::HolyC,
        DialectApp::ZealC => holyc_frontend::dialect::Dialect::ZealC,
        // Differential parse manifests run the HolyC pass; ZealC deltas are
        // M6 (no premature dialect behavior at M1).
        DialectApp::Both => holyc_frontend::dialect::Dialect::HolyC,
    };
    let run = match crate::driver::parse_file(&source, dialect) {
        Some(r) => r,
        None => return Outcome::Fail(vec![format!("cannot read source {}", source.display())]),
    };
    let mut failures = Vec::new();
    let code = run.exit_code();
    if code != m.expect_exit {
        failures.push(format!(
            "exit: expected {}, got {} (diagnostics: {:?})",
            m.expect_exit, code, run.diagnostics
        ));
    }
    if !m.expect_diag.is_empty() && run.diag_ids != m.expect_diag {
        failures.push(format!(
            "diag: expected {:?}, got {:?}",
            m.expect_diag, run.diag_ids
        ));
    }
    if !m.expect_diag_spans.is_empty() && run.diag_spans != m.expect_diag_spans {
        failures.push(format!(
            "diag spans: expected {:?}, got {:?}",
            m.expect_diag_spans, run.diag_spans
        ));
    }
    if failures.is_empty() {
        Outcome::Pass
    } else {
        Outcome::Fail(failures)
    }
}

/// Runs one `kind = "exec"` manifest in-process: the full M3 pipeline
/// (parse → sema → const-eval → MIR → codegen → JIT) with the captured
/// host-service output; asserts the exit-status rule and, when present,
/// the exact expected stdout.
fn run_exec_manifest(m: &Manifest) -> Outcome {
    if m.source.is_empty() {
        return Outcome::Fail(vec!["exec test without `source`".into()]);
    }
    let manifest_dir = Path::new(&m.path)
        .parent()
        .unwrap_or(Path::new("."))
        .to_path_buf();
    let source = manifest_dir.join(&m.source);
    let Ok(text) = std::fs::read_to_string(&source) else {
        return Outcome::Fail(vec![format!("cannot read source {}", source.display())]);
    };
    let dialect = match m.dialect {
        DialectApp::HolyC => holyc_frontend::dialect::Dialect::HolyC,
        DialectApp::ZealC => holyc_frontend::dialect::Dialect::ZealC,
        // Differential execution manifests run the HolyC pass; ZealC
        // deltas arrive with the differential suite (M6).
        DialectApp::Both => holyc_frontend::dialect::Dialect::HolyC,
    };
    let run = crate::exec::exec_str(
        &source.display().to_string(),
        &text,
        dialect,
        m.entry.as_deref(),
    );
    let mut failures = Vec::new();
    let code = run.exit_code();
    if code != m.expect_exit {
        failures.push(format!(
            "exit: expected {}, got {} (diagnostics: {:?}, fatal: {:?})",
            m.expect_exit, code, run.diagnostics, run.fatal
        ));
    }
    if let Some(expected) = &m.expect_stdout {
        let got = String::from_utf8_lossy(&run.output);
        if &got != expected {
            failures.push(format!("stdout: expected {expected:?}, got {got:?}"));
        }
    }
    if !m.expect_diag.is_empty() && run.diag_ids != m.expect_diag {
        failures.push(format!(
            "diag: expected {:?}, got {:?}",
            m.expect_diag, run.diag_ids
        ));
    }
    if failures.is_empty() {
        Outcome::Pass
    } else {
        Outcome::Fail(failures)
    }
}

/// Runs one `kind = "sema"` manifest in-process: lex + parse + M2 semantic
/// analysis (JIT compile mode — the mode drives `#ifaot`/`#ifjit` and the
/// `import`-in-JIT condition; Aot-only conditions are covered by frontend
/// tests), then the same exit-status and diagnostic assertions as the parse
/// lane.
fn run_sema_manifest(m: &Manifest) -> Outcome {
    if m.source.is_empty() {
        return Outcome::Fail(vec!["sema test without `source`".into()]);
    }
    // An empty `expect_diag` asserts a clean run (exact-list comparison).
    let manifest_dir = Path::new(&m.path)
        .parent()
        .unwrap_or(Path::new("."))
        .to_path_buf();
    let source = manifest_dir.join(&m.source);
    let dialect = match m.dialect {
        DialectApp::HolyC => holyc_frontend::dialect::Dialect::HolyC,
        DialectApp::ZealC => holyc_frontend::dialect::Dialect::ZealC,
        // Differential semantic manifests run the HolyC pass; ZealC deltas
        // arrive with the differential suite (M6).
        DialectApp::Both => holyc_frontend::dialect::Dialect::HolyC,
    };
    let run =
        match crate::driver::sema_file(&source, dialect, holyc_frontend::dialect::CompileMode::Jit)
        {
            Some(r) => r,
            None => return Outcome::Fail(vec![format!("cannot read source {}", source.display())]),
        };
    let mut failures = Vec::new();
    let code = run.exit_code();
    if code != m.expect_exit {
        failures.push(format!(
            "exit: expected {}, got {} (diagnostics: {:?})",
            m.expect_exit, code, run.diagnostics
        ));
    }
    if run.diag_ids != m.expect_diag {
        failures.push(format!(
            "diag: expected {:?}, got {:?}",
            m.expect_diag, run.diag_ids
        ));
    }
    if !m.expect_diag_spans.is_empty() && run.diag_spans != m.expect_diag_spans {
        failures.push(format!(
            "diag spans: expected {:?}, got {:?}",
            m.expect_diag_spans, run.diag_spans
        ));
    }
    if failures.is_empty() {
        Outcome::Pass
    } else {
        Outcome::Fail(failures)
    }
}

/// Runs every `*.toml` manifest in `dir`, sorted by ID (deterministic).
pub fn run_dir(dir: &Path, filter: Option<&str>, parse_only: bool) -> Vec<ReportLine> {
    let mut manifests = Vec::new();
    let entries = std::fs::read_dir(dir).expect("manifest dir must be readable");
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().is_some_and(|x| x == "toml") {
            manifests.push(
                parse_manifest(&path)
                    .unwrap_or_else(|e| panic!("manifest {}: {e}", path.display())),
            );
        }
    }
    manifests.sort_by(|a, b| a.id.cmp(&b.id));
    manifests
        .into_iter()
        .filter(|m| filter.is_none_or(|f| m.id.contains(f)))
        .map(|m| {
            let outcome = run_manifest(&m, parse_only);
            ReportLine {
                id: m.id,
                outcome,
                path: m.path,
            }
        })
        .collect()
}

/// Renders the JSON report artifact (deterministic key order).
#[must_use]
pub fn report_json(lines: &[ReportLine]) -> String {
    let items: Vec<String> = lines
        .iter()
        .map(|l| {
            let (status, detail) = match &l.outcome {
                Outcome::Pass => ("\"pass\"", String::new()),
                Outcome::Fail(fs) => {
                    let esc: Vec<String> = fs.iter().map(|f| json_string(f)).collect();
                    ("\"fail\"", format!(",\"detail\":[{}]", esc.join(",")))
                }
                Outcome::Skipped(why) => {
                    ("\"skipped\"", format!(",\"detail\":{}", json_string(why)))
                }
            };
            format!(
                "{{\"id\":{},\"status\":{},\"path\":{}{detail}}}",
                json_string(&l.id),
                status,
                json_string(&l.path)
            )
        })
        .collect();
    let mut s = format!("{{\"tests\":[{}]", items.join(","));
    let passed = lines.iter().filter(|l| l.outcome == Outcome::Pass).count();
    let failed = lines
        .iter()
        .filter(|l| matches!(l.outcome, Outcome::Fail(_)))
        .count();
    let skipped = lines.len() - passed - failed;
    let _ = write!(
        s,
        ",\"passed\":{passed},\"failed\":{failed},\"skipped\":{skipped}}}"
    );
    s
}

fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unescape_roundtrip() {
        assert_eq!(unescape(r#"a\nb\tc\"d\\e"#).unwrap(), "a\nb\tc\"d\\e");
        assert!(unescape(r"\q").is_none());
    }

    #[test]
    fn string_array_parsing() {
        assert_eq!(
            parse_string_array("t", 1, r#"["any", "x86_64"]"#).unwrap(),
            vec!["any".to_string(), "x86_64".to_string()]
        );
        assert!(parse_string_array("t", 1, "[unquoted]").is_err());
        assert_eq!(
            parse_string_array("t", 1, "[]").unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn report_json_shape() {
        let lines = vec![ReportLine {
            id: "X-1".into(),
            outcome: Outcome::Pass,
            path: "x.toml".into(),
        }];
        let j = report_json(&lines);
        assert!(
            j.starts_with("{\"tests\":[{\"id\":\"X-1\",\"status\":\"pass\""),
            "{j}"
        );
        assert!(
            j.ends_with(",\"passed\":1,\"failed\":0,\"skipped\":0}"),
            "{j}"
        );
    }
}
