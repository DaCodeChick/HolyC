// SPDX-License-Identifier: AGPL-3.0-only
//! M1 parse-only driver: lex + parse one translation unit and render the
//! collected diagnostics.
//!
//! Shared by the `holyc --parse-only` CLI mode (the `docs/03` §4 conformance
//! fast lane) and the conformance harness's `kind = "parse"` manifests.
//! Nothing beyond lexing, directives, and parsing happens here: semantic
//! analysis lands with M2 and the pipeline modes stay honestly unavailable
//! until their milestones.

use std::path::Path;

use holyc_frontend::diag::{Severity, render_human, render_json_array};
use holyc_frontend::dialect::{CompileMode, CompilerOptions, Dialect};
use holyc_frontend::lexer::Lexer;
use holyc_frontend::parser::{Parser, ast::Unit};

/// Outcome of one parse-only run.
#[derive(Debug)]
pub struct ParseRun {
    /// The (possibly partial, on error) parsed unit.
    pub unit: Unit,
    /// Rendered diagnostic lines in emission order.
    pub diagnostics: Vec<String>,
    /// The diagnostics as one deterministic JSON array (F9: arguments
    /// preserved without information loss versus the human form).
    pub diagnostics_json: String,
    /// Diagnostic IDs (`HC-D###` form) in emission order — the conformance
    /// harness's assertion surface.
    pub diag_ids: Vec<String>,
    /// Diagnostic locations (`<line>:<col>` of the span start) in emission
    /// order; `-` for a diagnostic without a span. The span half of the
    /// conformance assertion surface (`docs/03` §5).
    pub diag_spans: Vec<String>,
    /// Count of `Severity::Error` diagnostics (drives the exit status).
    pub errors: usize,
    /// Count of `Severity::Warning` diagnostics (never gates at M1).
    pub warnings: usize,
    /// Whether the parser latched its first-error abort.
    pub parser_failed: bool,
}

impl ParseRun {
    /// Process exit status for this run: 1 when any error-severity
    /// diagnostic was emitted, 0 otherwise (warnings never gate at M1;
    /// the warning/error-count exit status is M2).
    #[must_use]
    pub fn exit_code(&self) -> i32 {
        if self.errors > 0 { 1 } else { 0 }
    }
}

/// Dialect implied by a source file's extension (`.zc` → ZealC, anything
/// else → HolyC; the project picks by file extension at the CLI — an M1
/// project decision, not a language rule).
#[must_use]
pub fn dialect_for_path(path: &Path) -> Dialect {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zc"))
    {
        Dialect::ZealC
    } else {
        Dialect::HolyC
    }
}

/// Lexes and parses `text` under `name` (a virtual file name for spans and
/// diagnostics).
pub fn parse_str(name: &str, text: &str, dialect: Dialect) -> ParseRun {
    let opts = CompilerOptions::new(dialect, CompileMode::ParseOnly);
    let mut lx = Lexer::new(opts);
    lx.push_str_source(name, text);
    let mut p = Parser::new(&mut lx);
    let unit = p.parse_unit();
    finish(unit, p.failed(), &mut lx)
}

/// Lexes and parses the file at `path`.
///
/// Returns `None` when the file cannot be read (the caller reports it).
pub fn parse_file(path: &Path, dialect: Dialect) -> Option<ParseRun> {
    let opts = CompilerOptions::new(dialect, CompileMode::ParseOnly);
    let mut lx = Lexer::new(opts);
    let file = lx.push_file(path)?;
    let _ = file;
    let mut p = Parser::new(&mut lx);
    let unit = p.parse_unit();
    Some(finish(unit, p.failed(), &mut lx))
}

/// Renders the lexer's diagnostics and counts severities.
fn finish(unit: Unit, parser_failed: bool, lx: &mut Lexer) -> ParseRun {
    let names = lx.source().file_names();
    let diagnostics_json = render_json_array(lx.diagnostics(), &names);
    let diagnostics: Vec<String> = lx
        .diagnostics()
        .iter()
        .map(|d| render_human(d, &names))
        .collect();
    let diag_ids: Vec<String> = lx.diagnostics().iter().map(|d| d.id.formatted()).collect();
    let diag_spans: Vec<String> = lx
        .diagnostics()
        .iter()
        .map(|d| match d.span {
            Some(s) => format!("{}:{}", s.start.line, s.start.col),
            None => "-".to_string(),
        })
        .collect();
    let errors = lx
        .diagnostics()
        .iter()
        .filter(|d| d.severity() == Severity::Error)
        .count();
    let warnings = lx
        .diagnostics()
        .iter()
        .filter(|d| d.severity() == Severity::Warning)
        .count();
    ParseRun {
        unit,
        diagnostics,
        diagnostics_json,
        diag_ids,
        diag_spans,
        errors,
        warnings,
        parser_failed,
    }
}
