// SPDX-License-Identifier: AGPL-3.0-only
//! `holyc-codegen` — Cranelift lowering and the target layer
//! (`docs/01-architecture.md` §5, §7, §8.1).
//!
//! # Status
//!
//! At M0 the **target layer** is implemented: [`target`] provides the
//! target data (triple-derived pointer width / endianness / architecture —
//! never hardcoded) and the capability table as *data* (D10: "capability
//! table, not `cfg`"), seeded with the facts experimentally verified at M0
//! (`research/notes/backend-verification.md`). Cranelift lowering, the
//! codegen configuration invariants (`docs/01` §13.8), and asm-island
//! stubs land with M3/M7.
//!
//! # Codegen configuration invariants (fixed at M0, verified)
//!
//! From `research/notes/backend-verification.md` §9 — these bind the
//! future lowering code:
//!
//! 1. AOT output is **PIC** (`is_pic=true`); non-PIC emits absolute text
//!    relocations that ld64 rejects.
//! 2. `log2_min_function_alignment = 4` (ld64 chained-fixups requirement).
//! 3. `preserve_frame_pointers = true` (islands, `GetRBP`/`GetRFlags`,
//!    runtime EH machinery).
//! 4. Class values never use `ArgumentPurpose::StructArgument` (unsupported
//!    on aarch64, stack-passed on x86-64): scalarize ≤ 8 bytes, sret > 8.

#![deny(rust_2018_idioms)]

pub mod codegen;
pub mod target;
