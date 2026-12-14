// SPDX-License-Identifier: AGPL-3.0-only
//! Human and JSON diagnostic rendering.
//!
//! Rendering is hand-rolled and deterministic (no serialization dependency):
//! stable key order, minimal escaping. Human output is
//! `<severity>[<code>]: <message> <file>:<line>:<col>`; the message is the
//! diagnostic's original text (location is appended, never baked into the
//! message). JSON is the machine-readable form for the conformance harness.

use std::fmt::Write as _;

use crate::diag::diagnostic::{Arg, Diagnostic};

/// Renders `d` as human-readable text without a trailing newline.
///
/// Format:
///
/// ```text
/// <severity>[HC-D021]: <message> <file>:<line>:<col>
/// ```
///
/// Any template arguments beyond the message's placeholders are appended
/// space-separated so information is never silently dropped.
#[must_use]
pub fn render_human(d: &Diagnostic, file_names: &[&str]) -> String {
    let message = d.id.message();
    let mut out = format!("{}[{}]: ", d.severity().as_str(), d.id.formatted());
    out.push_str(&fill(message, &d.args));
    let placeholders = message.matches("{}").count();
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
pub fn render_json(d: &Diagnostic, file_names: &[&str]) -> String {
    let mut fields: Vec<String> = vec![
        json_field("class", d.class().tag()),
        json_field("id", &d.id.formatted()),
        json_field("severity", d.severity().as_str()),
        json_field("message", d.id.message()),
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
pub fn render_json_array(diagnostics: &[Diagnostic], file_names: &[&str]) -> String {
    let items: Vec<String> = diagnostics
        .iter()
        .map(|d| render_json(d, file_names))
        .collect();
    format!("[{}]", items.join(","))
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
