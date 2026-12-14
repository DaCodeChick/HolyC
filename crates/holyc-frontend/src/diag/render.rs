// SPDX-License-Identifier: AGPL-3.0-only
//! Human and JSON diagnostic rendering.
//!
//! Human output preserves the catalogued reference message wording as a
//! prefix (so golden conformance tests can match documented strings
//! exactly) and appends the ID, class, and span. JSON output is the
//! machine-readable form for the conformance harness (`docs/03` §3/§4);
//! rendering is hand-rolled and deterministic — no serialization
//! dependency, stable key order, minimal escaping.

use std::fmt::Write as _;

use crate::diag::catalog;
use crate::diag::diagnostic::{Arg, Diagnostic, DiagnosticClass};

/// Source dialect selecting the message template.
///
/// The two dialects share the same 82-condition set (ZC-DIFF-08); wording
/// deltas are recorded per catalog entry where verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Dialect {
    /// TempleOS-dialect HolyC (primary).
    #[default]
    HolyC,
    /// ZealOS-dialect ZealC.
    ZealC,
}

/// Renders `d` as human-readable text without a trailing newline.
///
/// Format:
///
/// ```text
/// <severity>[HC-D019]: <message> <file>:<line>:<col>
/// ```
///
/// `<message>` is the dialect's catalogued wording (the verbatim reference
/// string, including its trailing `"at "` fragment when present). Arguments
/// fill `{}` placeholders in order; any arguments beyond the placeholder
/// count are appended space-separated so information is never silently
/// dropped (silent drops would hide renderer bugs in goldens).
#[must_use]
pub fn render_human(d: &Diagnostic, dialect: Dialect, file_names: &[&str]) -> String {
    let template = message_for(d, dialect);
    let mut out = format!("{}[{}]: ", d.severity.as_str(), d.id.formatted(d.class));
    out.push_str(&fill(&template, &d.args));
    let placeholders = template.matches("{}").count();
    if placeholders < d.args.len() {
        for arg in d.args.iter().skip(placeholders) {
            match arg {
                Arg::Text(t) => {
                    let _ = write!(out, " {t}");
                }
                Arg::Int(i) => {
                    let _ = write!(out, " {i}");
                }
            }
        }
    }
    if let Some(span) = d.span {
        let _ = write!(
            out,
            " {}:{}:{}",
            file_name(span.file, file_names),
            span.start.line,
            span.start.col
        );
    }
    out
}

/// Renders one diagnostic as a compact JSON object with deterministic key
/// order: `class`, `id`, `severity`, `message`, then `file`, `line`, `col`
/// when a span is present.
///
/// Strings are escaped minimally (`\"`, `\\`, `\n`, `\r`, `\t`, and other
/// control characters as `\uXXXX`).
#[must_use]
pub fn render_json(d: &Diagnostic, dialect: Dialect, file_names: &[&str]) -> String {
    let mut fields: Vec<String> = vec![
        json_field("class", d.class.tag()),
        json_field("id", &d.id.formatted(d.class)),
        json_field("severity", d.severity.as_str()),
        json_field("message", &message_for(d, dialect)),
    ];
    if let Some(span) = d.span {
        fields.push(json_field("file", file_name(span.file, file_names)));
        fields.push(format!("\"line\":{}", span.start.line));
        fields.push(format!("\"col\":{}", span.start.col));
    }
    format!("{{{}}}", fields.join(","))
}

/// Renders a batch of diagnostics as a JSON array (harness report shape).
#[must_use]
pub fn render_json_array(
    diagnostics: &[Diagnostic],
    dialect: Dialect,
    file_names: &[&str],
) -> String {
    let items: Vec<String> = diagnostics
        .iter()
        .map(|d| render_json(d, dialect, file_names))
        .collect();
    format!("[{}]", items.join(","))
}

/// Resolves the message template for `d` in `dialect`, unfilled.
///
/// D-class diagnostics resolve through the catalog (ZealC uses the verified
/// per-entry reword when present). Other classes carry an explicit
/// `original_message` supplied by the emitting stage; without one the stable
/// artifact is the ID and a marked placeholder is rendered.
fn message_for(d: &Diagnostic, dialect: Dialect) -> String {
    if let (DiagnosticClass::Language, Some(entry)) = (d.class, catalog::lookup(d.id)) {
        return match dialect {
            Dialect::HolyC => entry.message.to_string(),
            Dialect::ZealC => entry.message_zealc.unwrap_or(entry.message).to_string(),
        };
    }
    if let Some(m) = &d.original_message {
        return m.clone();
    }

    format!(
        "<{}-class diagnostic: message supplied by emitting stage>",
        d.class.tag()
    )
}

fn file_name<'a>(file: crate::diag::span::FileId, file_names: &[&'a str]) -> &'a str {
    file_names
        .get(usize::try_from(file.0).unwrap_or(usize::MAX))
        .copied()
        .unwrap_or("<unknown>")
}

/// Fills `{}` placeholders left-to-right; surplus placeholders stay literal.
fn fill(template: &str, args: &[Arg]) -> String {
    if !template.contains('{') || args.is_empty() {
        return template.to_string();
    }
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    for arg in args {
        match rest.split_once("{}") {
            Some((before, after)) => {
                out.push_str(before);
                match arg {
                    Arg::Text(t) => out.push_str(t),
                    Arg::Int(i) => {
                        let _ = write!(out, "{i}");
                    }
                }
                rest = after;
            }
            None => break,
        }
    }
    out.push_str(rest);
    out
}

fn json_field(key: &str, value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 8);
    out.push('"');
    out.push_str(key);
    out.push_str("\":\"");
    for c in value.chars() {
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
