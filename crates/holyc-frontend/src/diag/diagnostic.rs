// SPDX-License-Identifier: AGPL-3.0-only
//! Diagnostic governance types and the emitted-`Diagnostic` value.

use crate::diag::ids::DiagId;
use crate::diag::span::Span;

/// The governance class of a diagnostic.
///
/// The class records who decides a diagnostic's wording and whether
/// conformance tests may expect it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DiagnosticClass {
    /// **D — language**: a catalogued language condition with a stable code.
    /// Conformance tests may expect these by identity.
    Language,
    /// **C — compiler-original**: internal compiler conditions (resource
    /// limits, unsupported directives) with no language-level counterpart.
    /// Never expected by language conformance tests.
    Compiler,
    /// **R — runtime**: exception reporting owned by the runtime and host,
    /// not by the compiler. Represented so reports can carry runtime
    /// diagnostics; the compiler never emits these.
    Runtime,
    /// **T — target/capability**: emitted only when a target-unsupported
    /// feature is used.
    Target,
}

impl DiagnosticClass {
    /// The single-letter tag used in rendered identifiers (`HC-D001`, …).
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Language => "D",
            Self::Compiler => "C",
            Self::Runtime => "R",
            Self::Target => "T",
        }
    }
}

/// Whether a diagnostic stops the build or merely annotates it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Severity {
    /// Stops the build; contributes to a nonzero exit status.
    Error,
    /// Annotates the build; suppressible in `no_warn` scopes and never
    /// gating on its own.
    Warning,
}

impl Severity {
    /// The lowercase word used in rendering.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

/// One template placeholder value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    /// Textual argument (identifier, type name, …).
    Text(String),
    /// Numeric argument (counts, limits, …).
    Int(i64),
}

/// An emitted diagnostic: a typed identity plus its source location and any
/// template arguments.
///
/// The governance class and severity are properties of the identity
/// ([`DiagId`]), not stored separately, so a `Diagnostic` can never carry a
/// class/severity that contradicts its diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// The diagnostic condition.
    pub id: DiagId,
    /// Source location; `None` only for diagnostics not tied to a position
    /// (e.g. some option errors).
    pub span: Option<Span>,
    /// Template arguments filling `{}` placeholders in the message.
    pub args: Vec<Arg>,
}

impl Diagnostic {
    /// Creates a diagnostic for `id` at `span` with `args`.
    #[must_use]
    pub fn new(id: DiagId, span: Option<Span>, args: Vec<Arg>) -> Self {
        Self { id, span, args }
    }

    /// The governance class of this diagnostic.
    #[must_use]
    pub fn class(&self) -> DiagnosticClass {
        self.id.class()
    }

    /// The severity of this diagnostic.
    #[must_use]
    pub fn severity(&self) -> Severity {
        self.id.severity()
    }
}
