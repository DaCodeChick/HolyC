// SPDX-License-Identifier: AGPL-3.0-only
//! `holy-asm` — **Holy Assembler**: an independent, table-driven assembler
//! library.
//!
//! # Status
//!
//! M0 establishes the crate boundary, license, and API shape constraints;
//! the opcode tables and encoder land with M7 (inline asm) — with the
//! x86-64 module behind the `asm-x86` feature. There are deliberately no
//! placeholder encoders yet.
//!
//! # Independence (M0 decision)
//!
//! - **No HolyC compiler dependencies.** This crate depends on nothing in
//!   the workspace (enforced by
//!   `crates/holyc/tests/workspace_boundaries.rs`). It assembles the
//!   documented HolyC asm *language* (corpus `holyc/10`, `Doc/Asm.DD`
//!   semantics) but knows nothing about the compiler that may drive it.
//! - **Standalone CLI is possible.** Nothing in the design requires a
//!   compiler embedder; a future `holy-asm` binary (asm source in, object
//!   or raw bytes out) would sit on top of this library. Whether to build
//!   one is an open decision, not a commitment.
//! - **Additional instruction sets are possible.** ISA backends are
//!   feature-gated modules (`asm-x86` first). The public API is ISA-neutral
//!   where it can be; x86-specific constructs live behind the feature.
//!
//! # API shape constraints (fixed at M0, `docs/01` §13.3)
//!
//! The public API separates **island code generation** from **image-mode
//! output**:
//!
//! - *Island mode* (the M7 consumer): encode instruction/data blocks
//!   relative to an origin base, producing raw bytes plus fixup/patch
//!   records — no file format knowledge.
//! - *Image mode* (deferred `.BIN` generation): placement policy over the
//!   same encoder — `ORG`/exports/patch table — added later without
//!   reworking the core.
//!
//! # Fidelity requirement
//!
//! The HolyC asm language is non-standard *by design* ("They're not
//! standard. Some invalid insts are not flagged and some valid insts are
//! not implemented" — `Doc/Asm.DD`, Verified). Permissiveness — silently
//! accepting invalid forms where the reference does — is a fidelity
//! requirement of this library, not an oversight to fix. Documented
//! encoder quirks (U3 MOVHLPS/MOVLHPS `XMM128` kludge, U10 REX
//! from-register-number without clamping) are part of the contract until
//! the owner decides otherwise.
