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
//! At M1 the frontend carries the lexer + directives/conditional
//! compilation (incl. the injectable source-stream stack, §13.1), the
//! dialect boundary ([`dialect`]), and the M0 diagnostics infrastructure
//! (§9 of the architecture doc). The parser/AST and semantic analysis land
//! within M1/M2 per the roadmap.

#![deny(rust_2018_idioms)]

pub mod diag;
pub mod dialect;
pub mod lexer;
pub mod parser;

pub use diag::{Arg, Diagnostic, DiagnosticClass, DiagnosticId, Dialect, Severity};
pub use dialect::{CompileMode, CompilerOptions, DialectSpec};
pub use lexer::{Lexer, Token, TokenKind};
pub use parser::ast;
