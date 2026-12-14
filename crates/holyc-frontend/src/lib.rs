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
//! Currently implemented: the lexer + directives/conditional compilation
//! (including the injectable source-stream stack), the parser + AST, the
//! dialect boundary ([`dialect`]), and semantic analysis ([`sema`],
//! milestone M2).

#![deny(rust_2018_idioms)]

pub mod diag;
pub mod dialect;
pub mod lexer;
pub mod parser;
pub mod sema;

pub use diag::{Arg, DiagId, Diagnostic, DiagnosticClass, Severity};
pub use dialect::{CompileMode, CompilerOptions, Dialect, DialectSpec};
pub use lexer::{Lexer, Token, TokenKind};
pub use parser::ast;
