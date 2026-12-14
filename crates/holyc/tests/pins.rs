// SPDX-License-Identifier: AGPL-3.0-only
//! Dependency-pin guard.
//!
//! The Cranelift crates are declared workspace dependencies from M0 even
//! though the pipeline lands later, so that (a) the pin is part of the
//! build graph and boundary tests from day one, and (b) any upgrade is a
//! visible manifest change. These tests touch one type per pinned crate so
//! the declarations are exercised, not decorative. **Any Cranelift version
//! bump must re-run the probe suite in `verify/m0/` first** (see
//! `research/notes/backend-verification.md`).

#[test]
fn pinned_crates_resolve() {
    // Type-level references only; nothing is executed.
    fn _jit() {
        let _ = core::any::type_name::<cranelift_jit::JITBuilder>();
    }
    // Workspace crates in the driver's dependency graph.
    use holyc_mir as _; // declared per §11; no public items until M3
    assert!(!holyc_frontend::diag::DiagId::ALL.is_empty());
    assert!(holyc_codegen::target::TargetInfo::parse("x86_64-unknown-linux-gnu").is_ok());
}
