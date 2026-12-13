// SPDX-License-Identifier: AGPL-3.0-only
//! `holyc-frontend` — HolyC/ZealC frontend.
//!
//! # Scope (roadmap `docs/04-roadmap.md`)
//!
//! Per `docs/01-architecture.md` §11 this crate owns the lexer + directives,
//! parser, AST, semantic analysis, layout, the diagnostics registry and
//! rendering, `DialectSpec`, `CompilerOptions`, and the public `Diagnostic`
//! type.
//!
//! At M0 the diagnostics infrastructure (§9 of the architecture doc) is
//! implemented: diagnostic classes, severities, spans, the seeded reference
//! condition catalog, and human/JSON rendering. The lexer/parser/sema modules
//! land with M1/M2; this crate root intentionally contains no placeholders
//! for them.

#![deny(rust_2018_idioms)]

pub mod diag;
