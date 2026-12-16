// SPDX-License-Identifier: MIT OR Apache-2.0
//! `holyc-runtime` — permissively licensed runtime for compiled
//! HolyC/ZealC programs (D10/D11, `docs/01-architecture.md` §8, §10).
//!
//! # Status
//!
//! M0 establishes the crate boundary, license, and the constraints below;
//! the exception machinery lands with M4 and host glue with the driver
//! milestones. There are deliberately no placeholder services yet.
//!
//! # Constraints (fixed at M0)
//!
//! - **`no_std`, zero dependencies.** No standard library, no allocator,
//!   no filesystem, no hosted operating system. Freestanding targets must
//!   be able to use this crate; anything requiring allocation or OS
//!   services goes behind host-provided hooks, never behind a hard
//!   dependency.
//! - **No TempleOS/ZealOS OS APIs.** The runtime is independent of both
//!   reference operating systems. Kernel-flavored semantics that the
//!   language surface actually requires (e.g. the KExcept-compatible
//!   exception state machine) are reimplemented from *documented
//!   behavior*, and OS-facing services arrive as embedder-provided host
//!   hooks over a versioned ABI (`docs/01` §13.4), not as imports.
//! - **License boundary.** `MIT OR Apache-2.0`; consequently this crate
//!   must never depend on Cranelift or any AGPL-3.0-only workspace crate
//!   (enforced by
//!   `crates/holyc/tests/workspace_boundaries.rs`).
//!
//! # Planned contents (later milestones, documented here so the boundary
//! # is reviewable now)
//!
//! - `PopCount` fallbacks and other `_intern`-bound helpers as the
//!   capability table requires.
//! - `_start`/startup shims for AOT images and the JIT host-hook ABI.

#![no_std]
#![deny(rust_2018_idioms)]

pub mod except;

pub use except::{
    CtxSlot, HC_CTX_WORDS, TASK_EXCEPT_CALLERS, root_clear, root_install, session_reset,
    set_unhandled_hook, state_snapshot,
};
