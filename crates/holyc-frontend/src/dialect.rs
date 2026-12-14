// SPDX-License-Identifier: AGPL-3.0-only
//! Dialect specifications and compiler options (`docs/01-architecture.md` §4).
//!
//! One frontend, two dialect specs: TempleOS-dialect HolyC and ZealOS-dialect
//! ZealC share grammar, precedence, layout, statement semantics, the exception
//! model and the ABI. The only dialect-aware points are the three kinds
//! catalogued in §4:
//!
//! 1. **Dialect constants** — default source extensions and `PTR_STARS_NUM`
//!    ([`DialectSpec`]).
//! 2. **Diagnostic templates** — per-entry ZealC rewords live in the catalog
//!    ([`crate::diag::CATALOG`]); [`Dialect`] selects the template column.
//! 3. **Compiler options** — [`CompilerOptions`] (compile mode for
//!    `#ifaot`/`#ifjit`, the ZealC-documented `--decimal-only` flag, default
//!    off in both dialects).
//!
//! Nothing else in the frontend may branch on the dialect. The M6 ZealC
//! extensions (builtins, module extension, differential suite) are *not*
//! implemented here; this module only carries the boundary.

use crate::diag::Dialect as MessageDialect;

/// Source dialect selecting message templates and dialect constants.
///
/// This is the canonical dialect type; [`MessageDialect`] (re-exported from
/// the diagnostics renderer for M0 path stability) is an alias kept so
/// `holyc_frontend::diag::Dialect` keeps resolving.
pub type Dialect = MessageDialect;

/// Compile-time dialect constant table (`docs/01-architecture.md` §4).
///
/// Deliberately tiny at M1: only the values the lexer/parser actually read.
/// The ZealC module extension (`ZXE`), the `PopCount` builtin and the
/// pointer-star enforcement (`PTR_STARS_NUM` 4 vs 3) land with M6/roadmap and
/// are marked `[U]`/deferred in the M1 implementation record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DialectSpec {
    /// Message-template dialect.
    pub dialect: Dialect,
    /// Default extension appended by `#include` when the name has none
    /// (`ExtDft`: `HC` for HolyC, `ZC` for ZealC — `Kernel/BlkDev/DskStrA.HC`
    /// adds `.ext` only when `FileExtDot(name)` is null). Source-derived.
    pub include_default_ext: &'static str,
    /// Default extension for `#help_file` targets (`.DD` in both dialects).
    pub help_file_default_ext: &'static str,
    /// Maximum pointer stars per declarator (`PTR_STARS_NUM`).
    ///
    /// HolyC 4, ZealC 3 (F13, source-derived). The lexer/parser *stores* the
    /// star count; the "Too many *'s at " diagnostic compares against this
    /// value in `PrsType` (reference site `Compiler/PrsVar.HC`).
    pub ptr_stars_num: u8,
}

impl DialectSpec {
    /// HolyC (TempleOS) constants — the primary dialect.
    #[must_use]
    pub const fn holy_c() -> Self {
        Self {
            dialect: Dialect::HolyC,
            include_default_ext: "HC",
            help_file_default_ext: "DD",
            ptr_stars_num: 4,
        }
    }

    /// ZealC (ZealOS) constants.
    ///
    /// `ptr_stars_num: 3` is source-derived from the ZealOS tree
    /// (`compiler.h`); M6 confirms the enforcement behavior differentially.
    #[must_use]
    pub const fn zeal_c() -> Self {
        Self {
            dialect: Dialect::ZealC,
            include_default_ext: "ZC",
            help_file_default_ext: "DD",
            ptr_stars_num: 3,
        }
    }

    /// Returns the spec for `dialect`.
    #[must_use]
    pub const fn for_dialect(dialect: Dialect) -> Self {
        match dialect {
            Dialect::HolyC => Self::holy_c(),
            Dialect::ZealC => Self::zeal_c(),
        }
    }
}

/// Compile mode visible to the lexer (`#ifaot`/`#ifjit`, F2/HC-LEX-29).
///
/// `ParseOnly` is a project extension for the conformance harness
/// (`docs/03-conformance-and-testing.md` §3): it is neither AOT nor JIT, so
/// `#ifaot` and `#ifjit` are both *false* — recorded as a documented
/// divergence decision in `research/notes/m1-implementation.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CompileMode {
    /// Ahead-of-time: `#ifaot` regions compile, `#ifjit` regions are skipped.
    Aot,
    /// JIT/interactive: `#ifjit` regions compile, `#ifaot` regions are skipped.
    Jit,
    /// Parse-only conformance mode (project extension; both mode predicates
    /// false).
    #[default]
    ParseOnly,
}

/// Frontend compiler options (`docs/01-architecture.md` §3/§4).
///
/// The mode is part of the options (not a global) because the lexer needs it
/// for `#ifaot`/`#ifjit`; everything else here is lexer/parser-visible at M1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompilerOptions {
    /// Dialect constant table in use.
    pub dialect_spec: DialectSpec,
    /// Compile mode (drives `#ifaot`/`#ifjit`).
    pub mode: CompileMode,
    /// `--decimal-only` (ZealC `OPTf_DECIMAL_ONLY`, ZC-DIFF-03): disables
    /// `0x`/`0b` literal prefixes; the prefix character is consumed and a
    /// `0` token is produced (the remainder lexes as a separate token).
    /// Default off for both dialects (it is opt-in in ZealOS too).
    pub decimal_only: bool,
    /// Maximum `#include` nesting depth before a C-class diagnostic aborts
    /// the compile (defensive guard; the reference has no bound and can
    /// exhaust its file table — recorded as a project decision).
    pub max_include_depth: usize,
    /// Maximum `#define` expansion chain depth before a C-class diagnostic
    /// aborts the compile (defensive guard against self-referential macros;
    /// the reference has no bound — project decision).
    pub max_define_depth: usize,
}

impl Default for CompilerOptions {
    fn default() -> Self {
        Self {
            dialect_spec: DialectSpec::holy_c(),
            mode: CompileMode::default(),
            decimal_only: false,
            max_include_depth: 64,
            max_define_depth: 256,
        }
    }
}

impl CompilerOptions {
    /// Options for `dialect` in `mode`, all other defaults.
    #[must_use]
    pub fn new(dialect: Dialect, mode: CompileMode) -> Self {
        Self {
            dialect_spec: DialectSpec::for_dialect(dialect),
            mode,
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Default options are HolyC/ParseOnly with the documented defaults.
    #[test]
    fn defaults_are_holyc_parse_only() {
        let o = CompilerOptions::default();
        assert_eq!(o.dialect_spec.dialect, Dialect::HolyC);
        assert_eq!(o.mode, CompileMode::ParseOnly);
        assert!(!o.decimal_only);
        assert_eq!(o.dialect_spec.include_default_ext, "HC");
        assert_eq!(o.dialect_spec.ptr_stars_num, 4);
    }

    /// ZealC spec constants differ only where §4 catalogues them.
    #[test]
    fn zealc_constants() {
        let s = DialectSpec::zeal_c();
        assert_eq!(s.dialect, Dialect::ZealC);
        assert_eq!(s.include_default_ext, "ZC");
        assert_eq!(s.ptr_stars_num, 3);
    }
}
