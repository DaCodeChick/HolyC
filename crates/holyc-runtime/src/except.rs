// SPDX-License-Identifier: MIT OR Apache-2.0
//! Library-level KExcept-compatible exception machinery (M4, F22,
//! `docs/01-architecture.md` §5.4).
//!
//! # Model
//!
//! The reference mechanism (TempleOS `Kernel/KExcept.HC`) is *library*
//! code: `throw` is an ordinary function, `SysTry`/`SysUntry` manage a
//! per-task handler queue, and the assembly island `_TEST_EXCEPT`
//! restores a saved context and jumps into the handler. This module
//! reimplements the same observable contract from documented behavior:
//!
//! - **Per-host-thread task state** ([`ExceptState`]): `except_ch`
//!   (the thrown payload — an `I64` carrying up to 8 characters,
//!   HC-STM-14), the eight-entry `except_callers` capture
//!   (`TASK_EXCEPT_CALLERS`), the `catch_except` stop flag, the
//!   innermost-first handler stack, and the session-root boundary.
//! - **Context transfer** is a setjmp-style capture/resume implemented
//!   as **whole-function assembly per target** (the M0 lesson: a Rust
//!   `asm!` body gets a compiler-created stack frame that corrupts the
//!   captured SP on resume — `research/notes/backend-verification.md`
//!   §4.8). The saved set is the platform callee-saved set: AArch64
//!   `x19–x28`, `x29/x30`, SP, `d8–d15`; x86-64 `rbx`, `rbp`,
//!   `r12–r15`, SP, and the return address. The reference's extra
//!   saves (RSI/RDI/R10–R15/RFLAGS, saved under TempleOS's own
//!   register convention) are *caller-saved* under the ABIs Cranelift
//!   actually uses, so restoring them is unnecessary; RFLAGS in
//!   particular is volatile across a call in both SysV and AAPCS64.
//!   The divergence is recorded in `research/notes/m4-implementation.md`.
//! - **`throw`** sets the payload, captures up to eight caller return
//!   addresses from its own anchor frame (the reference's
//!   `except_callers[i] = Caller(i+1)` arithmetic: entry `i` is the
//!   return address `i` frames above the throw site), clears the stop
//!   flag, pops the innermost live handler (plus everything above it),
//!   and resumes inside the protected frame with a nonzero marker —
//!   the JIT's `try` lane branches to the catch block, which **ends
//!   the enclosing function** (the reference's catch path terminates
//!   with `RET`). With no live handler the unhandled hook runs and the
//!   session root is resumed — the host renders the reference's
//!   `Panic("Unhandled Exception")` as a controlled program
//!   termination: never a Rust panic, never unwinding across the
//!   FFI/JIT boundary.
//! - **No jumps into expired frames**: a handler frame is popped when
//!   its protected region exits (`hc_untry` — the compiler emits it on
//!   *every* static exit edge of a protected region), and a throw pops
//!   the selected frame before resuming, so no frame outlives its
//!   function's stack and repeated handling leaves no stale state.
//!
//! # Host-thread isolation
//!
//! State lives in a fixed slot table keyed by `pthread_self()` (a
//! hand-rolled FFI declaration — the crate keeps zero dependencies).
//! A claimed slot belongs to its thread for the slot's lifetime; a
//! reused thread identity re-finds its slot and the driver's session
//! reset clears whatever the previous occupant left. Threads beyond
//! the table size get a controlled halt rather than shared state.
//!
//! # Unsafe invariants
//!
//! Every `unsafe` boundary is local and documented: the assembly
//! saves/restores exactly the ABI callee-saved set; the frame-pointer
//! walk validates each link (nonzero, strictly decreasing, bounded
//! steps) before dereferencing; the slot table is guarded by a spin
//! lock that is always released before a context transfer (a transfer
//! never unwinds Rust frames).

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// The reference's caller-capture depth (`Kernel/KExcept.HC`,
/// `TASK_EXCEPT_CALLERS`).
pub const TASK_EXCEPT_CALLERS: usize = 8;

/// Maximum concurrent JIT-running host threads (slot table size).
/// Sized for test-harness thread pools (one slot per harness thread —
/// the pool scales with the machine's core count); a compiler host
/// runs a single JIT thread. Slot memory is BSS (touched pages only).
const MAX_THREADS: usize = 64;

/// Maximum nested protected regions per thread.
const MAX_HANDLERS: usize = 64;

/// Frame-pointer chain walk bound (corrupt-chain defense; the assembly
/// uses the same literal `32767`).
const MAX_WALK_STEPS: u64 = 32767;

/// The captured-context size in 64-bit words, per target. AArch64:
/// `x19–x28` (10), `x29`, `x30`, SP (3), `d8–d15` (8) = 21 words.
/// x86-64: `rbx`, `rbp`, `r12–r15`, SP, return address = 8 words.
#[cfg(target_arch = "aarch64")]
pub const HC_CTX_WORDS: usize = 21;

/// The captured-context size in 64-bit words (see the module docs).
#[cfg(target_arch = "x86_64")]
pub const HC_CTX_WORDS: usize = 8;

#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
compile_error!("holyc-runtime supports AArch64 and x86-64 only (docs/01 §7)");

/// A captured machine context (see [`HC_CTX_WORDS`]).
pub type CtxSlot = [u64; HC_CTX_WORDS];
// ---------------------------------------------------------------------------
// Target context transfer — whole-function assembly.
//
// The M0-verified lesson (§4.8): these bodies must be whole functions.
// A Rust `asm!` block gets a compiler-created stack frame (`sub sp,
// sp, #0x10` observed) whose size the captured SP cannot account for
// after a resume. On Mach-O the symbols carry the leading underscore —
// including the references this assembly makes to the Rust cores
// (`hc_install_core`, `hc_throw_core`).
//
// Frameless-capture discipline: `hc_ctx_capture` and `hc_try_begin`
// record the link register / return address *at entry*, before
// establishing any frame, so a resume lands on the caller's
// continuation with the marker in the return register. No Rust
// wrapper may call them on a path a resume must rejoin: the wrapper's
// frame would be stale by resume time (its stack region is reused by
// the throwing path).
//
// `hc_throw` establishes the anchor frame and hands `(ch, anchor)` to
// `hc_throw_core`, which never returns (handler resume or the
// unhandled path). The trailing `brk`/`ud2` is a defensive trap only.
// ---------------------------------------------------------------------------

#[cfg(all(target_arch = "aarch64", target_vendor = "apple"))]
core::arch::global_asm! {
".globl _hc_ctx_capture\n_hc_ctx_capture:\n\tstp\tx19, x20, [x0, #0]\n\tstp\tx21, x22, [x0, #16]\n\tstp\tx23, x24, [x0, #32]\n\tstp\tx25, x26, [x0, #48]\n\tstp\tx27, x28, [x0, #64]\n\tstp\tx29, x30, [x0, #80]\n\tmov\tx9, sp\n\tstr\tx9, [x0, #96]\n\tstp\td8, d9, [x0, #104]\n\tstp\td10, d11, [x0, #120]\n\tstp\td12, d13, [x0, #136]\n\tstp\td14, d15, [x0, #152]\n\tmov\tw0, #0\n\tret\n.globl _hc_try_begin\n_hc_try_begin:\n\tmov\tx9, sp\n\tsub\tsp, sp, #176\n\tstp\tx19, x20, [sp, #0]\n\tstp\tx21, x22, [sp, #16]\n\tstp\tx23, x24, [sp, #32]\n\tstp\tx25, x26, [sp, #48]\n\tstp\tx27, x28, [sp, #64]\n\tstp\tx29, x30, [sp, #80]\n\tstr\tx9, [sp, #96]\n\tstp\td8, d9, [sp, #104]\n\tstp\td10, d11, [sp, #120]\n\tstp\td12, d13, [sp, #136]\n\tstp\td14, d15, [sp, #152]\n\tmov\tx0, sp\n\tbl\t_hc_install_core\n\tldr\tx30, [sp, #88]\n\tadd\tsp, sp, #176\n\tmov\tw0, #0\n\tret\n.globl _hc_ctx_resume\n_hc_ctx_resume:\n\tldr\tx9, [x0, #96]\n\tstp\td8, d9, [x0, #104]\n\tstp\td10, d11, [x0, #120]\n\tstp\td12, d13, [x0, #136]\n\tstp\td14, d15, [x0, #152]\n\tldp\tx19, x20, [x0, #0]\n\tldp\tx21, x22, [x0, #16]\n\tldp\tx23, x24, [x0, #32]\n\tldp\tx25, x26, [x0, #48]\n\tldp\tx27, x28, [x0, #64]\n\tldp\tx29, x30, [x0, #80]\n\tmov\tx0, x1\n\tmov\tsp, x9\n\tret\n.globl _hc_throw\n_hc_throw:\n\tstp\tx29, x30, [sp, #-16]!\n\tmov\tx29, sp\n\tmov\tx1, sp\n\tbl\t_hc_throw_core\n\tbrk\t#1\n.globl _hc_caller\n_hc_caller:\n\tstp\tx29, x30, [sp, #-16]!\n\tmov\tx29, sp\n\tldr\tx1, [sp]\n\tcbnz\tx0, 10f\n8:\tldr\tx0, [sp, #8]\n\tldp\tx29, x30, [sp], #16\n\tret\n10:\tsubs\tx0, x0, #1\n\tb.ne\t20f\n\tcbz\tx1, 30f\n\tldr\tx0, [x1, #8]\n\tldp\tx29, x30, [sp], #16\n\tret\n20:\tldr\tx2, [x1]\n\tcbz\tx2, 30f\n\tcmp\tx2, x1\n\tb.hs\t30f\n\tmov\tx1, x2\n\tsubs\tx0, x0, #1\n\tb.ne\t20b\n\tldr\tx0, [x1, #8]\n\tldp\tx29, x30, [sp], #16\n\tret\n30:\tmov\tx0, #0\n\tldp\tx29, x30, [sp], #16\n\tret"
}

#[cfg(all(target_arch = "aarch64", not(target_vendor = "apple")))]
core::arch::global_asm! {
".globl hc_ctx_capture\n.type hc_ctx_capture, @function\nhc_ctx_capture:\n\tstp\tx19, x20, [x0, #0]\n\tstp\tx21, x22, [x0, #16]\n\tstp\tx23, x24, [x0, #32]\n\tstp\tx25, x26, [x0, #48]\n\tstp\tx27, x28, [x0, #64]\n\tstp\tx29, x30, [x0, #80]\n\tmov\tx9, sp\n\tstr\tx9, [x0, #96]\n\tstp\td8, d9, [x0, #104]\n\tstp\td10, d11, [x0, #120]\n\tstp\td12, d13, [x0, #136]\n\tstp\td14, d15, [x0, #152]\n\tmov\tw0, #0\n\tret\n.size hc_ctx_capture, .-hc_ctx_capture\n.globl hc_try_begin\n.type hc_try_begin, @function\nhc_try_begin:\n\tmov\tx9, sp\n\tsub\tsp, sp, #176\n\tstp\tx19, x20, [sp, #0]\n\tstp\tx21, x22, [sp, #16]\n\tstp\tx23, x24, [sp, #32]\n\tstp\tx25, x26, [sp, #48]\n\tstp\tx27, x28, [sp, #64]\n\tstp\tx29, x30, [sp, #80]\n\tstr\tx9, [sp, #96]\n\tstp\td8, d9, [sp, #104]\n\tstp\td10, d11, [sp, #120]\n\tstp\td12, d13, [sp, #136]\n\tstp\td14, d15, [sp, #152]\n\tmov\tx0, sp\n\tbl\thc_install_core\n\tldr\tx30, [sp, #88]\n\tadd\tsp, sp, #176\n\tmov\tw0, #0\n\tret\n.size hc_try_begin, .-hc_try_begin\n.globl hc_ctx_resume\n.type hc_ctx_resume, @function\nhc_ctx_resume:\n\tldr\tx9, [x0, #96]\n\tstp\td8, d9, [x0, #104]\n\tstp\td10, d11, [x0, #120]\n\tstp\td12, d13, [x0, #136]\n\tstp\td14, d15, [x0, #152]\n\tldp\tx19, x20, [x0, #0]\n\tldp\tx21, x22, [x0, #16]\n\tldp\tx23, x24, [x0, #32]\n\tldp\tx25, x26, [x0, #48]\n\tldp\tx27, x28, [x0, #64]\n\tldp\tx29, x30, [x0, #80]\n\tmov\tx0, x1\n\tmov\tsp, x9\n\tret\n.size hc_ctx_resume, .-hc_ctx_resume\n.globl hc_throw\n.type hc_throw, @function\nhc_throw:\n\tstp\tx29, x30, [sp, #-16]!\n\tmov\tx29, sp\n\tmov\tx1, sp\n\tbl\thc_throw_core\n\tbrk\t#1\n.size hc_throw, .-hc_throw\n.globl hc_caller\n.type hc_caller, @function\nhc_caller:\n\tstp\tx29, x30, [sp, #-16]!\n\tmov\tx29, sp\n\tldr\tx1, [sp]\n\tcbnz\tx0, 10f\n8:\tldr\tx0, [sp, #8]\n\tldp\tx29, x30, [sp], #16\n\tret\n10:\tsubs\tx0, x0, #1\n\tb.ne\t20f\n\tcbz\tx1, 30f\n\tldr\tx0, [x1, #8]\n\tldp\tx29, x30, [sp], #16\n\tret\n20:\tldr\tx2, [x1]\n\tcbz\tx2, 30f\n\tcmp\tx2, x1\n\tb.hs\t30f\n\tmov\tx1, x2\n\tsubs\tx0, x0, #1\n\tb.ne\t20b\n\tldr\tx0, [x1, #8]\n\tldp\tx29, x30, [sp], #16\n\tret\n30:\tmov\tx0, #0\n\tldp\tx29, x30, [sp], #16\n\tret\n.size hc_caller, .-hc_caller"
}

#[cfg(all(target_arch = "x86_64", target_vendor = "apple"))]
core::arch::global_asm! {
"\t.intel_syntax noprefix\n.globl _hc_ctx_capture\n_hc_ctx_capture:\n\tmov\t[rdi], rbx\n\tmov\t[rdi+8], rbp\n\tmov\t[rdi+16], r12\n\tmov\t[rdi+24], r13\n\tmov\t[rdi+32], r14\n\tmov\t[rdi+40], r15\n\tlea\trax, [rsp+8]\n\tmov\t[rdi+48], rax\n\tmov\trcx, [rsp]\n\tmov\t[rdi+56], rcx\n\txor\teax, eax\n\tret\n.globl _hc_try_begin\n_hc_try_begin:\n\tsub\trsp, 64\n\tmov\t[rsp], rbx\n\tmov\t[rsp+8], rbp\n\tmov\t[rsp+16], r12\n\tmov\t[rsp+24], r13\n\tmov\t[rsp+32], r14\n\tmov\t[rsp+40], r15\n\tlea\trax, [rsp+72]\n\tmov\t[rsp+48], rax\n\tmov\trax, [rsp+64]\n\tmov\t[rsp+56], rax\n\tmov\trdi, rsp\n\tcall\t_hc_install_core\n\tadd\trsp, 64\n\txor\teax, eax\n\tret\n.globl _hc_ctx_resume\n_hc_ctx_resume:\n\tmov\trcx, [rdi+56]\n\tmov\trbx, [rdi]\n\tmov\trbp, [rdi+8]\n\tmov\tr12, [rdi+16]\n\tmov\tr13, [rdi+24]\n\tmov\tr14, [rdi+32]\n\tmov\tr15, [rdi+40]\n\tmov\trsp, [rdi+48]\n\tmov\trax, rsi\n\tjmp\trcx\n.globl _hc_throw\n_hc_throw:\n\tpush\trbp\n\tmov\trbp, rsp\n\tmov\trsi, rsp\n\tcall\t_hc_throw_core\n\tud2\n.globl _hc_caller\n_hc_caller:\n\tpush\trbp\n\tmov\trbp, rsp\n\tmov\tr11, [rbp]\n\ttest\trdi, rdi\n\tjnz\t10f\n8:\tmov\trax, [rbp+8]\n\tpop\trbp\n\tret\n10:\ttest\tr11, r11\n\tjz\t30f\n\tdec\trdi\n\tjnz\t20f\n\tmov\trax, [r11+8]\n\tpop\trbp\n\tret\n20:\tmov\trcx, [r11]\n\ttest\trcx, rcx\n\tjz\t30f\n\tcmp\tr11, rcx\n\tjae\t30f\n\tmov\tr11, rcx\n\tdec\trdi\n\tjnz\t20b\n\tmov\trax, [r11+8]\n\tpop\trbp\n\tret\n30:\txor\teax, eax\n\tpop\trbp\n\tret"
}

#[cfg(all(target_arch = "x86_64", not(target_vendor = "apple")))]
core::arch::global_asm! {
"\t.intel_syntax noprefix\n.globl hc_ctx_capture\n.type hc_ctx_capture, @function\nhc_ctx_capture:\n\tmov\t[rdi], rbx\n\tmov\t[rdi+8], rbp\n\tmov\t[rdi+16], r12\n\tmov\t[rdi+24], r13\n\tmov\t[rdi+32], r14\n\tmov\t[rdi+40], r15\n\tlea\trax, [rsp+8]\n\tmov\t[rdi+48], rax\n\tmov\trcx, [rsp]\n\tmov\t[rdi+56], rcx\n\txor\teax, eax\n\tret\n.size hc_ctx_capture, .-hc_ctx_capture\n.globl hc_try_begin\n.type hc_try_begin, @function\nhc_try_begin:\n\tsub\trsp, 64\n\tmov\t[rsp], rbx\n\tmov\t[rsp+8], rbp\n\tmov\t[rsp+16], r12\n\tmov\t[rsp+24], r13\n\tmov\t[rsp+32], r14\n\tmov\t[rsp+40], r15\n\tlea\trax, [rsp+72]\n\tmov\t[rsp+48], rax\n\tmov\trax, [rsp+64]\n\tmov\t[rsp+56], rax\n\tmov\trdi, rsp\n\tcall\thc_install_core\n\tadd\trsp, 64\n\txor\teax, eax\n\tret\n.size hc_try_begin, .-hc_try_begin\n.globl hc_ctx_resume\n.type hc_ctx_resume, @function\nhc_ctx_resume:\n\tmov\trcx, [rdi+56]\n\tmov\trbx, [rdi]\n\tmov\trbp, [rdi+8]\n\tmov\tr12, [rdi+16]\n\tmov\tr13, [rdi+24]\n\tmov\tr14, [rdi+32]\n\tmov\tr15, [rdi+40]\n\tmov\trsp, [rdi+48]\n\tmov\trax, rsi\n\tjmp\trcx\n.size hc_ctx_resume, .-hc_ctx_resume\n.globl hc_throw\n.type hc_throw, @function\nhc_throw:\n\tpush\trbp\n\tmov\trbp, rsp\n\tmov\trsi, rsp\n\tcall\thc_throw_core\n\tud2\n.size hc_throw, .-hc_throw\n.globl hc_caller\n.type hc_caller, @function\nhc_caller:\n\tpush\trbp\n\tmov\trbp, rsp\n\tmov\tr11, [rbp]\n\ttest\trdi, rdi\n\tjnz\t10f\n8:\tmov\trax, [rbp+8]\n\tpop\trbp\n\tret\n10:\ttest\tr11, r11\n\tjz\t30f\n\tdec\trdi\n\tjnz\t20f\n\tmov\trax, [r11+8]\n\tpop\trbp\n\tret\n20:\tmov\trcx, [r11]\n\ttest\trcx, rcx\n\tjz\t30f\n\tcmp\tr11, rcx\n\tjae\t30f\n\tmov\tr11, rcx\n\tdec\trdi\n\tjnz\t20b\n\tmov\trax, [r11+8]\n\tpop\trbp\n\tret\n30:\txor\teax, eax\n\tpop\trbp\n\tret\n.size hc_caller, .-hc_caller"
}

// ---------------------------------------------------------------------------
// Raw symbol declarations (the assembly above defines them).
// ---------------------------------------------------------------------------

unsafe extern "C" {
    fn hc_ctx_capture(ctx: *mut CtxSlot) -> i64;
    fn hc_ctx_resume(ctx: *const CtxSlot, marker: i64) -> !;
    /// The assembly `try` entry: captures the caller's context into
    /// its own stack scratch (frameless at entry — the resume target is
    /// the *caller's* continuation), installs the handler via
    /// `hc_install_core`, and returns 0. The caller needs no storage:
    /// the handler stack owns the captured context.
    fn hc_try_begin() -> i64;
    fn hc_caller(num: i64) -> i64;
    /// The `throw` assembly entry (anchor frame → [`hc_throw_core`]).
    fn hc_throw(ch: i64) -> !;
}

// ---------------------------------------------------------------------------
// Per-host-thread state.
// ---------------------------------------------------------------------------

/// One installed protected region.
#[derive(Clone, Copy)]
struct HandlerSlot {
    /// The captured context of the `try` boundary.
    ctx: CtxSlot,
    /// Live until the region exits (or a throw selects it).
    live: bool,
}

/// The per-thread exception state (the `Fs->`-shaped task fields of
/// the reference, owned by the runtime per `docs/01` §5.4).
pub struct ExceptState {
    handlers: [HandlerSlot; MAX_HANDLERS],
    /// The handler-stack depth; `handlers[len-1]` is innermost.
    len: usize,
    /// The thrown payload (`Fs->except_ch`).
    except_ch: i64,
    /// The captured caller return addresses (`Fs->except_callers`).
    except_callers: [i64; TASK_EXCEPT_CALLERS],
    /// The handler-search stop flag (`Fs->catch_except`): cleared by
    /// every `throw`. The reference's search-stop role is subsumed by
    /// innermost-first selection plus pop-on-resume; the flag remains
    /// the documented state field and reset point.
    catch_except: bool,
    /// The session-root boundary (the host-controlled termination
    /// point).
    root_ctx: CtxSlot,
    root_valid: bool,
}

impl ExceptState {
    /// The zeroed initial state.
    const fn new() -> Self {
        Self {
            handlers: [HandlerSlot {
                ctx: [0; HC_CTX_WORDS],
                live: false,
            }; MAX_HANDLERS],
            len: 0,
            except_ch: 0,
            except_callers: [0; TASK_EXCEPT_CALLERS],
            catch_except: false,
            root_ctx: [0; HC_CTX_WORDS],
            root_valid: false,
        }
    }
}

/// A slot-table entry. `taken` marks the slot claimed; `tid` records
/// the claiming thread identity (a reused identity re-finds its slot,
/// and the driver's session-start reset clears any residue).
struct Slot {
    taken: AtomicBool,
    tid: AtomicUsize,
    state: UnsafeCell<ExceptState>,
}

// SAFETY: every access to `state` happens either under the global slot
// lock (claim/reset paths) or from the owning thread between claim and
// thread exit; a slot never migrates between threads.
unsafe impl Sync for Slot {}

static SLOTS: [Slot; MAX_THREADS] = [const {
    Slot {
        taken: AtomicBool::new(false),
        tid: AtomicUsize::new(0),
        state: UnsafeCell::new(ExceptState::new()),
    }
}; MAX_THREADS];

/// The slot-table lock (held only for bookkeeping and resets — never
/// across a context transfer).
static LOCK: AtomicBool = AtomicBool::new(false);

/// Acquire the slot lock (spin).
fn lock() {
    while LOCK
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
}

/// Release the slot lock.
fn unlock() {
    LOCK.store(false, Ordering::Release);
}

#[cfg(unix)]
unsafe extern "C" {
    /// The host thread identity, declared by hand (the crate keeps zero
    /// dependencies). `pthread_t` is word-sized and returned in the
    /// first argument register on both supported unix ABIs.
    fn pthread_self() -> usize;
    /// Liveness probe (signal 0): `ESRCH` when the thread is gone.
    /// Hand-declared to keep the crate dependency-free.
    fn pthread_kill(thread: usize, sig: i32) -> i32;
}

/// The POSIX `ESRCH` code (no such thread). Stable across the
/// supported platforms (it is an error *number*, not a libc symbol).
#[cfg(unix)]
const ESRCH: i32 = 3;

/// Whether the thread identity `tid` has exited (the slot-recycling
/// probe). Always `false` for the single-threaded fallback (identity
/// 1 is never probed) and off unix.
#[cfg(unix)]
fn thread_exited(tid: usize) -> bool {
    if tid == 0 || tid == thread_id() {
        return false;
    }
    // SAFETY: signal 0 performs no delivery; it only reports whether
    // the identity is valid. `pthread_kill` on a retired identity is
    // the documented liveness probe.
    unsafe { pthread_kill(tid, 0) == ESRCH }
}

/// Whether the thread identity has exited (no probing off unix: the
/// single-slot fallback never recycles).
#[cfg(not(unix))]
const fn thread_exited(_tid: usize) -> bool {
    false
}

/// Reset a recycled slot's state (the lock is held; the owning thread
/// cannot run).
///
/// # Safety
/// The slot lock must be held and the slot's owning thread exited.
unsafe fn reset_slot_state(slot: &Slot) {
    // SAFETY: per the contract (lock held, owner gone, no aliases).
    let st = unsafe { &mut *slot.state.get() };
    st.except_ch = 0;
    st.catch_except = false;
    st.except_callers = [0; TASK_EXCEPT_CALLERS];
    st.root_ctx = [0; HC_CTX_WORDS];
    st.root_valid = false;
    st.len = 0;
    for h in st.handlers.iter_mut() {
        h.live = false;
        h.ctx = [0; HC_CTX_WORDS];
    }
}

/// The current thread's identity (0 off unix — the single-threaded
/// fallback).
fn thread_id() -> usize {
    if cfg!(unix) {
        // SAFETY: `pthread_self` is a pure identity query.
        unsafe { pthread_self() }
    } else {
        1
    }
}

/// The current thread's state slot (claims one on first use).
///
/// # Safety
/// The slot lock must be held. Exhaustion or an unrepresentable
/// identity halts the thread (controlled, documented) rather than
/// sharing state.
unsafe fn current_slot() -> *mut ExceptState {
    let tid = thread_id();
    // A previously claimed slot of this identity (thread-identity
    // reuse after exit).
    for slot in SLOTS.iter() {
        if slot.taken.load(Ordering::Acquire) && slot.tid.load(Ordering::Relaxed) == tid {
            return slot.state.get();
        }
    }
    // Claim an unclaimed slot; a slot whose owning thread has exited
    // is recycled (a long-lived host may retire JIT threads; leaking
    // their slots would exhaust the table).
    for slot in SLOTS.iter() {
        if slot
            .taken
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            slot.tid.store(tid, Ordering::Relaxed);
            return slot.state.get();
        }
        let owner = slot.tid.load(Ordering::Relaxed);
        if owner != 0 && owner != tid && thread_exited(owner) {
            // The owner is gone: reset the slot for reuse. The lock is
            // held, so no concurrent claimer races this reset.
            slot.tid.store(0, Ordering::Relaxed);
            // SAFETY: the lock is held and the owning thread cannot
            // run; the reset publishes through the `taken` store.
            unsafe { reset_slot_state(slot) };
            if slot
                .taken
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                slot.tid.store(tid, Ordering::Relaxed);
                return slot.state.get();
            }
        }
    }
    // Slot exhaustion: fail loudly rather than share state (the halt
    // happens without the lock held — a halting thread must not wedge
    // every other thread's spinlock).
    unlock();
    resource_halt("exception slot table exhausted")
}

/// Controlled halt on a violated host contract (never a Rust panic,
/// never unwinding).
#[cold]
fn resource_halt(_what: &str) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

/// Run `f` with the current thread's exception state (the slot lock is
/// held across `f`; `f` must not transfer context).
///
/// # Safety
/// As `with_state` — public wrappers keep the
/// discipline.
unsafe fn with_state<R>(f: impl FnOnce(&mut ExceptState) -> R) -> R {
    lock();
    // SAFETY: the lock is held; `current_slot` returns this thread's
    // slot, which no other thread touches concurrently.
    let st = unsafe { current_slot() };
    // SAFETY: as above — exclusive access via the lock and thread
    // identity.
    let r = unsafe { f(&mut *st) };
    unlock();
    r
}

// ---------------------------------------------------------------------------
// Public entry points (JIT-visible symbols).
// ---------------------------------------------------------------------------

/// The handler-installation core (reached from the assembly
/// [`hc_try_begin`] entry with the capture slot in the first argument
/// register). Runs on the *first pass only*: a resumed pass never
/// re-enters the assembly entry (the resume lands on the caller's
/// continuation with the marker).
///
/// # Safety
/// `ctx` must point to the assembly entry's capture slot.
#[unsafe(no_mangle)]
unsafe extern "C" fn hc_install_core(ctx: *const CtxSlot) {
    // SAFETY: the slot lock and thread identity discipline is internal
    // to `with_state`.
    unsafe {
        with_state(|st| {
            if st.len == MAX_HANDLERS {
                resource_halt("protected-region depth exceeded");
            }
            st.handlers[st.len].ctx = *ctx;
            st.handlers[st.len].live = true;
            st.len += 1;
        });
    }
}

/// Leave the innermost protected region (normal exit or a static exit
/// edge). Unbalanced calls are no-ops (defensive; the compiler keeps
/// the discipline).
///
/// # Safety
/// Callable from anywhere; the state access is internally synchronized.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_untry() {
    // SAFETY: internal to `with_state`.
    unsafe {
        with_state(|st| {
            if st.len > 0 {
                st.len -= 1;
            }
        });
    }
}

/// The thrown payload of the most recent throw (`Fs->except_ch`'s
/// observable rendering).
///
/// # Safety
/// Callable from anywhere; the state access is internally synchronized.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_except_ch() -> i64 {
    // SAFETY: internal to `with_state`.
    unsafe { with_state(|st| st.except_ch) }
}

/// `Caller(num)` (HC surface): the `num`-th caller return address on
/// the frame-pointer chain, or 0 when out of bounds. The whole-function
/// assembly walks from its own frame, mirroring the reference's walk
/// from the `Caller` frame.
///
/// # Safety
/// Callable from JIT code or natively; the chain walk is validated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hc_caller_surface(num: i64) -> i64 {
    // SAFETY: the chain walk is self-validating.
    unsafe { hc_caller(num) }
}

/// Resume a captured context with a marker (host-side convenience;
/// the runtime's own transfers use the same primitive). Capture has no
/// such wrapper by design: the capture assembly must be called
/// directly from the frame that continues after a resume (see the
/// section header above), so hosts declare the raw symbol.
///
/// # Safety
/// `ctx` must be a valid captured [`CtxSlot`] whose stack region is
/// alive.
pub fn resume_host_ctx(ctx: &CtxSlot, marker: i64) -> ! {
    // SAFETY: per the contract.
    unsafe { hc_ctx_resume(ctx, marker) }
}

/// The `throw` surface (the reference's `throw` observable contract):
/// sets the payload, captures the caller chain, selects the innermost
/// live handler, and resumes it. Never returns.
///
/// # Safety
/// Must run on a thread whose session state is initialized (the driver
/// resets and installs a root per session); misuse halts controlledly
/// rather than transferring to a stale context.
#[inline]
pub fn throw(ch: i64) -> ! {
    // SAFETY: the entry is self-contained; selection and resume are
    // internally validated.
    unsafe { hc_throw(ch) }
}

/// The `throw` core (reached from the assembly anchor entry with
/// `anchor` = the anchor frame's base). Never returns: it resumes a
/// handler or runs the unhandled path.
///
/// # Safety
/// `anchor` must point to the assembly entry's frame (`[anchor]` =
/// previous frame pointer, `[anchor+8]` = return address).
#[unsafe(no_mangle)]
unsafe extern "C" fn hc_throw_core(ch: i64, anchor: *const u8) -> ! {
    // 1. Publish the payload and capture the caller chain; 2. select
    //    the innermost live handler. Frames above the target belong to
    //    dead stacks and are popped; the target itself is popped before
    //    the resume, so no handled frame outlives its selection.
    // SAFETY: internal to `with_state`.
    let plan = unsafe {
        with_state(|st| {
            st.except_ch = ch;
            st.catch_except = false;
            for (i, slot) in st.except_callers.iter_mut().enumerate() {
                *slot = caller_from(anchor as *const usize, i as u64) as i64;
            }
            while st.len > 0 {
                let top = st.len - 1;
                if st.handlers[top].live {
                    let ctx = st.handlers[top].ctx;
                    st.len = top;
                    return Plan::Catch(ctx);
                }
                st.len = top;
            }
            Plan::Unhandled
        })
    };
    match plan {
        Plan::Catch(ctx) => {
            // SAFETY: `ctx` was captured from a live protected frame
            // that the handler stack owned; the resume restores exactly
            // what the capture saved.
            unsafe { hc_ctx_resume(&ctx, 1) }
        }
        Plan::Unhandled => {
            if HOOK.set.load(Ordering::Acquire) {
                let f = HOOK.fn_ptr.load(Ordering::Relaxed);
                // SAFETY: `set_unhandled_hook` is the only writer and
                // stores a properly typed function pointer; `callers`
                // (read back under the lock below) outlives the call.
                let hook: unsafe extern "C" fn(i64, *const i64, usize) = unsafe {
                    core::mem::transmute::<usize, unsafe extern "C" fn(i64, *const i64, usize)>(f)
                };
                // SAFETY: internal to `with_state`.
                let callers = unsafe { with_state(|st| st.except_callers) };
                unsafe { hook(ch, callers.as_ptr(), callers.len()) };
            }
            // The host renders the reference's `Panic("Unhandled
            // Exception")` as a controlled termination: resume the
            // session root, whose capture call returns the marker and
            // the host reports the failure. Without a root the host
            // contract is broken — halt rather than jump anywhere.
            // SAFETY: internal to `with_state`.
            let root = unsafe { with_state(|st| st.root_valid.then_some(st.root_ctx)) };
            match root {
                Some(ctx) => {
                    // SAFETY: the root context was captured around the
                    // live run; its stack region is alive by contract.
                    unsafe { hc_ctx_resume(&ctx, 1) }
                }
                None => resource_halt("unhandled exception without a session root"),
            }
        }
    }
}

/// The handler-selection outcome.
enum Plan {
    /// Resume the selected handler's context.
    Catch(CtxSlot),
    /// No live handler: the unhandled path.
    Unhandled,
}

/// Walk `steps` frame-pointer links from `fp`, validating each link
/// (nonzero, strictly decreasing, bounded), and return the return
/// address of the reached frame — 0 when the walk fails.
///
/// # Safety
/// `fp` must be a readable frame base or any value (guards reject
/// impossible links before dereferencing).
unsafe fn caller_from(fp: *const usize, steps: u64) -> usize {
    let mut fp = fp as usize;
    let _ = MAX_WALK_STEPS; // the asm walk carries the same bound; the
    // capture depth (8) is far below it — the loop bound is the step
    // count itself.
    for _ in 0..steps.min(MAX_WALK_STEPS) {
        // SAFETY: the bounds check below guarantees a mapped, aligned
        // frame slot on both supported targets; the unaligned read
        // avoids asserting alignment the walk cannot prove.
        let prev = if fp == 0 || fp > usize::MAX - 16 {
            return 0;
        } else {
            unsafe { (fp as *const usize).read_unaligned() }
        };
        if prev == 0 || prev >= fp {
            return 0;
        }
        fp = prev;
    }
    if fp == 0 || fp > usize::MAX - 16 {
        return 0;
    }
    // SAFETY: as above — the return-address slot follows the saved fp.
    unsafe { ((fp + 8) as *const usize).read_unaligned() }
}

// ---------------------------------------------------------------------------
// Host-facing lifecycle API.
// ---------------------------------------------------------------------------

/// The unhandled-exception hook storage (host-provided; disabled by
/// default).
static HOOK: HookCell = HookCell::new();

/// The hook cell (a disabled flag plus a word-sized pointer slot).
struct HookCell {
    set: AtomicBool,
    fn_ptr: AtomicUsize,
}

impl HookCell {
    const fn new() -> Self {
        Self {
            set: AtomicBool::new(false),
            fn_ptr: AtomicUsize::new(0),
        }
    }
}

/// Install the unhandled-exception hook (host logging / panic
/// rendering). Passing `None` removes it. The hook must not transfer
/// context or unwind; returning is fine (the runtime continues with the
/// session-root termination).
pub fn set_unhandled_hook(hook: Option<unsafe extern "C" fn(i64, *const i64, usize)>) {
    match hook {
        Some(h) => {
            // SAFETY: on the supported targets a function pointer is
            // word-sized; the call site transmutes back to this exact
            // type.
            HOOK.fn_ptr.store(h as usize, Ordering::Relaxed);
            HOOK.set.store(true, Ordering::Release);
        }
        None => HOOK.set.store(false, Ordering::Release),
    }
}

/// Clear the current thread's exception state (session boundary: no
/// leakage across JIT sessions or thread-identity reuse).
pub fn session_reset() {
    lock();
    // SAFETY: the lock is held; this is the caller's own slot.
    unsafe {
        let st = current_slot();
        *st = ExceptState::new();
    }
    unlock();
}

/// Install the session-root boundary from a context captured around
/// the run (the host's controlled-termination point).
///
/// # Safety
/// `ctx` must be a valid captured [`CtxSlot`] whose stack region stays
/// alive for the session.
pub fn root_install(ctx: &CtxSlot) {
    // SAFETY: internal to `with_state`.
    unsafe {
        with_state(|st| {
            st.root_ctx = *ctx;
            st.root_valid = true;
        });
    }
}

/// Clear the session root (session end).
pub fn root_clear() {
    // SAFETY: internal to `with_state`.
    unsafe { with_state(|st| st.root_valid = false) };
}

/// A snapshot of the observable task state (test/host diagnostics).
pub fn state_snapshot() -> (i64, [i64; TASK_EXCEPT_CALLERS], bool, usize) {
    // SAFETY: internal to `with_state`.
    unsafe { with_state(|st| (st.except_ch, st.except_callers, st.catch_except, st.len)) }
}

/// The raw JIT symbol addresses for the runtime surface (the driver
/// registers these in the session's symbol table).
pub mod symbols {
    use super::{hc_caller, hc_ctx_capture, hc_except_ch, hc_throw, hc_try_begin, hc_untry};

    /// `hc_try_begin` — the `try` boundary call.
    #[must_use]
    pub fn try_begin() -> *const u8 {
        hc_try_begin as *const u8
    }
    /// `hc_untry` — the protected-region exit call.
    #[must_use]
    pub fn untry() -> *const u8 {
        hc_untry as *const u8
    }
    /// `hc_throw` — the throw entry (assembly anchor).
    #[must_use]
    pub fn throw() -> *const u8 {
        hc_throw as *const u8
    }
    /// `hc_caller` — the `Caller(i)` service. The driver registers the
    /// assembly entry directly: a Rust wrapper between the JIT frame
    /// and the walk has no frame-pointer guarantee and would shift the
    /// chain.
    #[must_use]
    pub fn caller() -> *const u8 {
        hc_caller as *const u8
    }
    /// `hc_except_ch` — the payload accessor.
    #[must_use]
    pub fn except_ch() -> *const u8 {
        hc_except_ch as *const u8
    }
    /// `hc_ctx_capture` — the raw context capture (host-side root
    /// boundary).
    #[must_use]
    pub fn ctx_capture() -> *const u8 {
        hc_ctx_capture as *const u8
    }
}
