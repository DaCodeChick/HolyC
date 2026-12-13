// SPDX-License-Identifier: AGPL-3.0-only
//! Diagnostics infrastructure (`docs/01-architecture.md` §9).
//!
//! Four diagnostic classes with different governance:
//!
//! | Class | Contents | Governance |
//! |-------|----------|------------|
//! | [`DiagnosticClass::Language`] (D) | the catalogued reference conditions ([`CATALOG`]) | stable IDs; per-dialect templates; exact reference message wording; conformance-tested |
//! | [`DiagnosticClass::Compiler`] (C) | ICEs, CLI/option errors, compiler-original diagnostics | marked compiler-original; never expected by D-class tests |
//! | [`DiagnosticClass::Runtime`] (R) | exception reporting owned by `holyc-runtime` + host | not emitted by the compiler |
//! | [`DiagnosticClass::Target`] (T) | unsupported-feature diagnostics from the capability table | emitted only when the feature is used |
//!
//! Permissiveness rule (D9): the reference silently accepts a great deal, so
//! D-class output stays exactly catalogued and C-class extras are opt-in
//! (`--extra-warnings`, off by default) — conformance goldens remain stable.

mod catalog;
mod diagnostic;
mod render;
mod span;

pub use catalog::{CATALOG, CatalogEntry, lookup};
pub use diagnostic::{Arg, Diagnostic, DiagnosticClass, DiagnosticId, Severity};
pub use render::{Dialect, render_human, render_json, render_json_array};
pub use span::{FileId, Position, Span};
