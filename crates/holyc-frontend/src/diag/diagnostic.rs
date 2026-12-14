// SPDX-License-Identifier: AGPL-3.0-only
//! Diagnostic identities, classes, severities, and the `Diagnostic` type.

use crate::diag::span::Span;

/// Diagnostic class (`docs/01-architecture.md` §9, D9).
///
/// The class records the *governance* of a diagnostic: which rules decide
/// its wording and whether conformance tests may expect it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DiagnosticClass {
    /// **D — language/reference**: catalogued reference conditions with
    /// stable wording (the 82-condition catalogue, ZC-DIFF-08; HC-ERR-*).
    Language,
    /// **C — compiler-original**: ICEs, CLI/option errors, edges with no
    /// reference counterpart. Never expected by D-class conformance tests.
    Compiler,
    /// **R — runtime**: exception reporting owned by `holyc-runtime` and the
    /// host, not by the compiler. Represented here so reports can carry
    /// runtime diagnostics; the compiler never emits them.
    Runtime,
    /// **T — target/capability**: emitted only when a target-unsupported
    /// feature is used (capability table, `holyc-codegen`).
    Target,
}

impl DiagnosticClass {
    /// Single-letter tag used in human and JSON rendering.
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
///
/// Exactly two kinds, mirroring the reference compiler's aggregated
/// `error_cnt`/`warning_cnt` counters (`Compiler/CMain.HC` ~419–440).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Severity {
    /// Counted by the reference in `error_cnt`; drives nonzero exit status.
    Error,
    /// Counted by the reference in `warning_cnt`; suppressible via
    /// `nowarn` scopes where the reference allows suppression (HC-ERR-02).
    Warning,
}

impl Severity {
    /// Lowercase word used in rendering.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

/// Stable diagnostic identifier.
///
/// IDs are assigned by this project (they are *not* reference identifiers);
/// the reference-observable artifact is the message wording, which the
/// catalog preserves verbatim. IDs never change meaning once assigned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DiagnosticId(pub u16);

impl DiagnosticId {
    /// Formats the ID as `HC-<class><number>`, e.g. `HC-D001`.
    #[must_use]
    pub fn formatted(self, class: DiagnosticClass) -> String {
        format!("HC-{}{:03}", class.tag(), self.0)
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

/// A emitted diagnostic: catalog (or compiler-original) ID + severity +
/// span + template arguments (`docs/01-architecture.md` §9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Governance class of the diagnostic.
    pub class: DiagnosticClass,
    /// Stable ID; for D-class diagnostics this resolves through [`CATALOG`].
    ///
    /// [`CATALOG`]: crate::diag::CATALOG
    pub id: DiagnosticId,
    /// Error or warning.
    pub severity: Severity,
    /// Source location; `None` only for diagnostics not tied to a position
    /// (e.g. some option errors).
    pub span: Option<Span>,
    /// Template arguments filling `{}` placeholders in the message template.
    pub args: Vec<Arg>,
    /// Explicit message for diagnostics without catalogued reference
    /// wording (C/T classes). D-class diagnostics ignore this field and
    /// always resolve through the catalog.
    pub original_message: Option<String>,
}

impl Diagnostic {
    /// Creates a diagnostic.
    #[must_use]
    pub fn new(
        class: DiagnosticClass,
        id: DiagnosticId,
        severity: Severity,
        span: Option<Span>,
        args: Vec<Arg>,
    ) -> Self {
        Self {
            class,
            id,
            severity,
            span,
            args,
            original_message: None,
        }
    }

    /// Creates a compiler-/target-original diagnostic with an explicit
    /// message (no catalog entry; the message is rendered verbatim).
    #[must_use]
    pub fn original(
        class: DiagnosticClass,
        id: DiagnosticId,
        severity: Severity,
        span: Option<Span>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            original_message: Some(message.into()),
            ..Self::new(class, id, severity, span, Vec::new())
        }
    }
}
