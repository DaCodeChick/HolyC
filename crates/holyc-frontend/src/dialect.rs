// SPDX-License-Identifier: AGPL-3.0-only
//! Dialect specifications and compiler options (`docs/01-architecture.md` §4).
//!
//! One frontend serves two dialects — HolyC and ZealC — which share grammar,
//! precedence, layout, statement semantics, the exception model, and the ABI.
//! The dialect-aware surface is intentionally small:
//!
//! 1. **Dialect constants** — default source extensions and the pointer-star
//!    limit ([`DialectSpec`]).
//! 2. **Compiler options** — [`CompilerOptions`] (compile mode for
//!    `#ifaot`/`#ifjit`, the opt-in decimal-only literal mode, default off).
//!
//! Diagnostic messages are dialect-independent (see `AGENTS.md`, Design
//! principles). Nothing else in the frontend may branch on the dialect. The
//! ZealC-specific extensions (builtins, module extension, differential suite)
//! are not implemented here; this module carries only the boundary.

/// The source dialect.
///
/// HolyC and ZealC share the language core; the dialect selects constant
/// tables and options, not message wording (diagnostics are
/// dialect-independent).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Dialect {
    /// HolyC — the primary dialect.
    #[default]
    HolyC,
    /// ZealC.
    ZealC,
}

/// Compile-time dialect constant table (`docs/01-architecture.md` §4).
///
/// Deliberately tiny at M1: only the values the lexer/parser actually read.
/// Pointer-star enforcement reads `ptr_stars_num` (4 HolyC / 3 ZealC) from
/// this table today. The ZealC module extension (`ZXE`) and the `PopCount`
/// builtin land with M6/roadmap and are marked `[U]`/deferred in the M1
/// implementation record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DialectSpec {
    /// Message-template dialect.
    pub dialect: Dialect,
    /// Default extension appended by `#include` when the name has none
    /// (`HC` for HolyC, `ZC` for ZealC).
    pub include_default_ext: &'static str,
    /// Default extension for `#help_file` targets (`.DD` in both dialects).
    pub help_file_default_ext: &'static str,
    /// Maximum pointer depth per declarator (HolyC 4, ZealC 3). A declarator
    /// exceeding this raises the pointer-depth diagnostic; enforcement is
    /// wired in the parser's type-declarator path.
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

    /// ZealC constants.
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
    /// `--decimal-only`: disables `0x`/`0b` literal prefixes; the prefix is
    /// consumed and a `0` token is produced (the remainder lexes as a separate
    /// token). Default off.
    pub decimal_only: bool,
    /// Maximum `#include` nesting depth before a compiler diagnostic aborts
    /// the compile (defensive guard against runaway inclusion).
    pub max_include_depth: usize,
    /// Maximum `#define` expansion chain depth before a compiler diagnostic
    /// aborts the compile (defensive guard against self-referential macros).
    pub max_define_depth: usize,
    /// Maximum nesting depth of recursive syntactic constructs before a
    /// compiler diagnostic aborts the compile (stack-overflow guard; an
    /// implementation limitation, not a language rule — the language defines
    /// no nesting bound).
    ///
    /// The default is chosen conservatively against real stack usage: the
    /// deepest parser recursion path (a parenthesized expression descends
    /// through the whole precedence ladder per level) uses a few KB of stack
    /// per level in debug builds, so 128 concurrent levels stay far below
    /// the smallest thread stack any supported platform guarantees
    /// (1 MiB on the Windows main thread) even in debug builds. The same
    /// bound applies to the lexer's conditional-directive dispatch and
    /// constant-expression evaluation.
    pub max_nesting_depth: usize,
    /// Maximum *structural* depth of a constructed expression tree before a
    /// compiler diagnostic aborts the compile (an implementation limitation,
    /// not a language rule).
    ///
    /// This bound is **distinct from [`Self::max_nesting_depth`]**: the
    /// nesting guard bounds the parser's *recursion* depth, while this guard
    /// bounds the *depth of the AST itself*. The binary-operator levels and
    /// the postfix loop parse *iteratively* — a flat 200 000-term sum uses
    /// O(1) parser recursion — yet builds a left-deep tree whose derived
    /// recursive `Drop`/`Clone`/comparison/`Debug` recursion is linear in
    /// the chain length. This limit is enforced **at construction time**
    /// (before an over-deep node is built), tracked incrementally in O(1)
    /// per node without subtree traversal, so every parser-produced tree
    /// (and every tree derived from one) has bounded structural depth and
    /// every recursive consumer of the AST stays within stack bounds.
    ///
    /// The default is chosen conservatively against the largest recursive
    /// per-node stack frame any consumer may use: the derived `Clone`/`Debug`
    /// recursions of a debug build measure ≈1.6 KiB per level (overflow
    /// threshold measured between 1 200 and 1 400 levels on a 2 MiB stack),
    /// so 512 levels keep even the worst consumer under the smallest thread
    /// stack any supported platform guarantees (1 MiB, the Windows main
    /// thread) — the same floor [`Self::max_nesting_depth`] is calibrated
    /// against. Recursive `Drop` frames are far smaller (≈0.2 KiB/level),
    /// and the parse-only lane never formats or clones trees. Embedders may
    /// raise the limit, but only with a stack guarantee sized for the
    /// heaviest recursive consumer they run (≈1.6 KiB per level in debug
    /// builds).
    pub max_ast_depth: usize,
}

impl Default for CompilerOptions {
    fn default() -> Self {
        Self {
            dialect_spec: DialectSpec::holy_c(),
            mode: CompileMode::default(),
            decimal_only: false,
            max_include_depth: 64,
            max_define_depth: 256,
            max_nesting_depth: 128,
            max_ast_depth: 512,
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

    /// The nesting guard defaults to the documented conservative bound.
    #[test]
    fn nesting_depth_default() {
        assert_eq!(CompilerOptions::default().max_nesting_depth, 128);
    }

    /// The AST structural-depth guard defaults to the documented bound.
    #[test]
    fn ast_depth_default() {
        assert_eq!(CompilerOptions::default().max_ast_depth, 512);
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
