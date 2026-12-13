// SPDX-License-Identifier: AGPL-3.0-only
//! `holyc-mir` — the typed, block-structured MIR between frontend and
//! codegen (`docs/01-architecture.md` §5.2).
//!
//! # Status
//!
//! M0 establishes the crate boundary and the semantic distinctions below;
//! the MIR itself lands with M3. There are deliberately no placeholder node
//! types yet.
//!
//! # Design invariants (fixed at M0)
//!
//! - **Target-independent.** No MIR type may hardcode pointer width,
//!   endianness, or instruction-set facts; those live in the target layer
//!   (`holyc-codegen::target`) as data, never as `cfg`.
//! - **Spans on every node** from the first milestone MIR ships
//!   (`docs/01` §13.5) — retrofitting is not an option.
//! - **Explicit conversions only**: every implicit HolyC conversion is a
//!   visible `SExt`/`ZExt`/`Trunc`/`Bitcast` node (§5.2).
//!
//! # Carry semantics: two distinct layers (M0 decision)
//!
//! HolyC exposes both an *arithmetic* carry notion and *physical flag*
//! dependencies; they are deliberately kept apart:
//!
//! 1. **Arithmetic carry — representable explicitly in MIR.** A carry-out
//!    of an n-bit addition (or borrow of a subtraction) is a pure function
//!    of the operand values. MIR may represent it as an explicit value —
//!    e.g. a widening add whose high half *is* the carry-out — with no
//!    reference to any processor flag. This layer is target-independent and
//!    fully specified by the language semantics (the corpus value model,
//!    `docs/01` §5.5).
//!
//! 2. **Physical flag state — architecture-specific lowering only.** The
//!    `_intern` builtins `Carry`/`GetRFlags`/`SetRFlags` (F24) and the
//!    reference optimizer's flag-branch fusion (`IC_BR_CARRY`,
//!    `OptLib.HC`:260–268) observe the *machine condition codes* produced
//!    by a *specific* preceding instruction. No portable MIR value can
//!    capture "the flags as they exist right now on this CPU"; these
//!    lower exclusively through architecture-specific mechanisms — on
//!    x86-64, flag-adjacent fusion islands (`docs/01` §7.5, D15); on other
//!    targets, T-class capability diagnostics. MIR marks flag-dependent
//!    constructs as opaque, fusion-eligible regions; it never pretends a
//!    physical flag is a first-class value.
//!
//! The rule of thumb: if the result is computable from operand values
//! alone, it is layer 1 (MIR-representable); if it depends on *how* the
//! previous operation was implemented, it is layer 2 (backend-only).
