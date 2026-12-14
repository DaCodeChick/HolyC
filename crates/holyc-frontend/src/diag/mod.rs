// SPDX-License-Identifier: AGPL-3.0-only
//! Diagnostics infrastructure (`docs/01-architecture.md` §9).
//!
//! Diagnostics are identified by a typed [`DiagId`] — the single source of
//! truth for each condition's stable code, governance class, severity, and
//! original message. Four governance classes exist:
//!
//! | Class | Contents |
//! |-------|----------|
//! | [`DiagnosticClass::Language`] (D) | catalogued language conditions; conformance-tested by identity |
//! | [`DiagnosticClass::Compiler`] (C) | internal compiler conditions (resource limits, unsupported directives) |
//! | [`DiagnosticClass::Runtime`] (R) | exception reporting owned by the runtime + host (never emitted by the compiler) |
//! | [`DiagnosticClass::Target`] (T) | unsupported-feature diagnostics from the capability table |
//!
//! Message text is original and informative — it never reproduces reference
//! wording or whitespace (`AGENTS.md`, Design principles). Conformance
//! asserts diagnostic identity, condition, severity, and span.

mod diagnostic;
mod ids;
mod render;
mod span;

pub use diagnostic::{Arg, Diagnostic, DiagnosticClass, Severity};
pub use ids::DiagId;
pub use render::{render_human, render_json, render_json_array};
pub use span::{FileId, Position, Span};
