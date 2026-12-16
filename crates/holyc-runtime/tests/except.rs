// SPDX-License-Identifier: MIT OR Apache-2.0
//! Backend-independent tests for the M4 exception runtime
//! (`holyc-runtime` §5.4). These exercise the real capture/resume
//! assembly and the state machine on the host architecture — no
//! Cranelift, no JIT: the JIT lane pins the same contract separately
//! (`crates/holyc/tests/exec_jit.rs`).

use holyc_runtime::except::symbols;
use holyc_runtime::{
    CtxSlot, HC_CTX_WORDS, TASK_EXCEPT_CALLERS, root_install, session_reset, set_unhandled_hook,
    state_snapshot,
};

// The capture/resume primitives are raw assembly symbols by contract:
// the capture must be called *directly* from the frame that continues
// after a resume (no Rust wrapper — its frame would be stale by resume
// time). Tests declare them exactly as the JIT host does.
unsafe extern "C" {
    fn hc_ctx_capture(ctx: *mut CtxSlot) -> i64;
    fn hc_try_begin() -> i64;
    fn hc_ctx_resume(ctx: *const CtxSlot, marker: i64) -> !;
}

/// A protected region that throws into its own handler: the resume
/// marker reaches the capture call and the payload is visible.
#[test]
fn capture_resume_primitive_roundtrip() {
    // The frameless discipline, tested directly: capture at the probe's
    // own frame, resume with a marker, observe the marker at the probe's
    // post-call continuation.
    session_reset();
    fn probe() -> i64 {
        let mut ctx: CtxSlot = [0; HC_CTX_WORDS];
        // SAFETY: `ctx` is a live local for the whole frame.
        let m = unsafe { hc_ctx_capture(&mut ctx) };
        if m != 0 {
            return 500 + m;
        }
        // SAFETY: `ctx` was captured from this live frame.
        unsafe { hc_ctx_resume(&ctx, 7) };
    }
    assert_eq!(probe(), 507);
}

#[test]
fn throw_selects_own_handler_and_payload_visible() {
    session_reset();
    fn probe() -> (i64, i64) {
        let m = unsafe { hc_try_begin() };
        if m != 0 {
            // Resumed inside the handler: read the payload.
            return (100 + m, unsafe { holyc_runtime::except::hc_except_ch() });
        }
        // 'P1' packed — an 8-character payload fits the I64 (HC-STM-14).
        holyc_runtime::except::throw(0x3150);
    }
    let (marker, ch) = probe();
    assert_eq!(marker, 101);
    assert_eq!(ch, 0x3150);
    // The handler frame was popped at selection: no stale state.
    let (_, _, _, len) = state_snapshot();
    assert_eq!(len, 0);
}

/// Nested protected regions: the innermost handler is selected; after
/// the inner catch the outer region remains installed and its exit
/// pops it cleanly.
#[test]
fn nested_regions_innermost_first() {
    session_reset();
    fn outer() -> i64 {
        let m = unsafe { hc_try_begin() };
        if m != 0 {
            return 200 + m;
        }
        let inner = {
            let mi = unsafe { hc_try_begin() };
            if mi != 0 {
                1 // resumed in the inner catch
            } else {
                holyc_runtime::except::throw(5);
            }
        };
        // The inner region's normal exit popped its frame; the outer
        // is still installed here.
        let (_, _, _, len) = state_snapshot();
        assert_eq!(len, 1);
        unsafe { holyc_runtime::except::hc_untry() };
        inner
    }
    assert_eq!(outer(), 1);
    let (_, _, _, len) = state_snapshot();
    assert_eq!(len, 0);
}

/// A throw with no live handler runs the hook (payload + caller
/// capture) and resumes the session root — the controlled rendering of
/// the reference's `Panic("Unhandled Exception")`.
#[test]
fn unhandled_runs_hook_and_resumes_root() {
    session_reset();
    static HOOK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static CALLER0: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    unsafe extern "C" fn hook(ch: i64, callers: *const i64, count: usize) {
        HOOK.store(ch as u64, std::sync::atomic::Ordering::Relaxed);
        // SAFETY: the runtime passes a live 8-entry array.
        CALLER0.store(
            unsafe { *callers } as usize,
            std::sync::atomic::Ordering::Relaxed,
        );
        COUNT.store(count, std::sync::atomic::Ordering::Relaxed);
    }
    set_unhandled_hook(Some(hook));
    fn root_frame() -> i64 {
        let mut ctx: CtxSlot = [0; HC_CTX_WORDS];
        // SAFETY: `ctx` is a live local for the whole frame.
        let m = unsafe { hc_ctx_capture(&mut ctx) };
        if m != 0 {
            return 777; // resumed at the root after the unhandled throw
        }
        root_install(&ctx);
        holyc_runtime::except::throw(9);
    }
    assert_eq!(root_frame(), 777);
    // The hook ran on this thread before the assertions.
    assert_eq!(HOOK.load(std::sync::atomic::Ordering::Relaxed), 9);
    assert_eq!(
        COUNT.load(std::sync::atomic::Ordering::Relaxed),
        TASK_EXCEPT_CALLERS
    );
    // The first captured entry is the return address in the throwing
    // function's caller — always a code address.
    assert_ne!(CALLER0.load(std::sync::atomic::Ordering::Relaxed), 0);
    set_unhandled_hook(None);
    // The root was consumed; clear it so later tests start clean.
    holyc_runtime::root_clear();
}

/// `session_reset` clears all observable state (the JIT-session
/// boundary: no leakage across sessions).
#[test]
fn session_reset_clears_state() {
    session_reset();
    unsafe { hc_try_begin() };
    let (_, _, _, len) = state_snapshot();
    assert_eq!(len, 1);
    session_reset();
    let (_, _, _, len) = state_snapshot();
    assert_eq!(len, 0);
}

/// Host-thread isolation: each thread sees its own handler stack.
#[test]
fn thread_isolation() {
    session_reset();
    let h = std::thread::spawn(|| {
        session_reset();
        unsafe { hc_try_begin() };
        let (_, _, _, len) = state_snapshot();
        unsafe { holyc_runtime::except::hc_untry() };
        len
    });
    let other = h.join().expect("thread");
    assert_eq!(other, 1);
    // This thread never installed a handler.
    let (_, _, _, len) = state_snapshot();
    assert_eq!(len, 0);
}

/// The runtime symbol table resolves to non-null addresses (the driver
/// registers exactly these in the JIT session).
#[test]
fn runtime_symbols_resolve() {
    for f in [
        symbols::try_begin,
        symbols::untry,
        symbols::throw,
        symbols::caller,
        symbols::except_ch,
        symbols::ctx_capture,
    ] {
        assert!(!f().is_null());
    }
}
