// SPDX-License-Identifier: AGPL-3.0-only
//! `holyc` — command-line driver for the portable HolyC/ZealC compiler.
//!
//! # Scope (roadmap `docs/04-roadmap.md`)
//!
//! Per `docs/01-architecture.md` §11 this crate owns:
//!
//! - the CLI driver (argument handling, mode selection),
//! - the JIT session (`cranelift-jit`),
//! - the AOT pipeline orchestration (`cranelift-object` + system linker),
//! - `#ifaot`/`#ifjit` mode plumbing.
//!
//! At M1 the CLI surface and the parse-only driver lane exist; the
//! compilation pipeline lands with M2+ milestones. Nothing here pretends to
//! compile: requesting a compilation exits with an explicit "not
//! implemented" error.
//!
//! This crate also hosts the workspace boundary tests
//! (`tests/workspace_boundaries.rs`) that enforce the documented dependency
//! and licensing rules.

#![deny(rust_2018_idioms)]
// The Cranelift/workspace deps in Cargo.toml are deliberate M0 declarations
// (backend pin + boundary enforcement; tests/pins.rs, tests/workspace_boundaries.rs).
// They are consumed by the pipeline from M1/M3 onward; the unused-dependency
// lint is downgraded in Cargo.toml ([lints.cargo]) with this rationale
// rather than deleting pins.

pub mod conf;
/// M1 parse-only driver (lex + parse + diagnostic rendering) shared by the
/// CLI and the conformance harness.
pub mod driver;
/// M3 in-process JIT execution session (the full pipeline through the
/// entry call, with captured host-service output).
pub mod exec;
