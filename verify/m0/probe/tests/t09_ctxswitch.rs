//! P8 (V9): the library-level exception model needs a setjmp-style context
//! switch that (a) saves/restores platform callee-saved GP registers, the
//! frame pointer, link register and stack pointer, and (b) coexists with
//! Cranelift-compiled frames (whose prologues/epilogues obey the same ABI).
//!
//! `holyc-runtime` is hand-written `no_std` Rust, so this probe hand-writes
//! the switch with `core::arch::asm!` (aarch64) instead of libc `setjmp`
//! (which the platform libc crate doesn't even expose on Darwin):
//! - saves x19–x28, x29 (FP), x30 (LR), SP and d8–d15 (AAPCS64 callee-saved
//!   FP range) into a caller buffer;
//! - a JIT-compiled function calls "setjmp", then the native side "longjmp"s
//!   back into the JIT frame with a payload, and the JIT function's normal
//!   epilogue must restore the *native caller's* callee-saved registers.
//!
//! This mirrors the documented KExcept observable behavior: resume inside the
//! `try` frame, caller-chain registers intact, payload delivered.

//! The context switch is written as whole-function assembly via
//! `global_asm!` — exactly the form `holyc-runtime` will use (hand-written
//! `no_std`, no Rust frame around the switch). A Rust `asm!` body gets a
//! compiler-created stack frame (observed in this probe: `sub sp, sp, #0x10`
//! around the asm), which corrupts the captured SP on resume.

use std::arch::global_asm;

global_asm!(r#"
.text
.globl _m0_ctx_setjmp
_m0_ctx_setjmp:
    // x0 = buf. No frame: SP captured here is the caller's SP.
    stp x19, x20, [x0]
    stp x21, x22, [x0, #16]
    stp x23, x24, [x0, #32]
    stp x25, x26, [x0, #48]
    stp x27, x28, [x0, #64]
    stp x29, x30, [x0, #80]
    mov x9, sp
    str x9, [x0, #96]
    stp d8, d9, [x0, #104]
    stp d10, d11, [x0, #120]
    stp d12, d13, [x0, #136]
    stp d14, d15, [x0, #152]
    mov w0, #0
    ret

.globl _m0_ctx_longjmp
_m0_ctx_longjmp:
    // x0 = buf, x1 = payload.
    ldr x9, [x0, #96]
    ldp x29, x30, [x0, #80]
    ldp d8, d9, [x0, #104]
    ldp d10, d11, [x0, #120]
    ldp d12, d13, [x0, #136]
    ldp d14, d15, [x0, #152]
    ldp x19, x20, [x0]
    ldp x21, x22, [x0, #16]
    ldp x23, x24, [x0, #32]
    ldp x25, x26, [x0, #48]
    ldp x27, x28, [x0, #64]
    mov x0, x1
    mov sp, x9
    ret
"#);

unsafe extern "C" {
    pub fn m0_ctx_setjmp(buf: *mut u64) -> i64;
    pub fn m0_ctx_longjmp(buf: *mut u64, val: i64) -> !;
}

/// Native wrapper, fully in asm (so it can use callee-saved registers as
/// ABI-observable sentinels):
/// 1. save its own x19/x21/x30; set x19 = 0x1234 (sentinel);
/// 2. call the JIT function `jitfn(buf)` — first pass returns 0;
/// 3. `m0_ctx_longjmp(buf, 7)` — resumes inside the JIT frame;
/// 4. the JIT function returns 7 through its normal epilogue;
/// 5. check x19 == 0x1234 (sentinel survived the whole cycle) and x0 == 7.
#[cfg(target_arch = "aarch64")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn m0_wrapper(jitfn: u64, buf: *mut u64) -> i64 {
    let ok: i64;
    unsafe { core::arch::asm!(
        "stp x19, x21, [sp, #-32]!",
        "str x30, [sp, #16]",
        // Consume inputs BEFORE clobbering anything: the compiler may place
        // them in any allocatable register, including ones we overwrite.
        "str {buf}, [sp, #24]",    // buf survives across the JIT call in our frame
        "mov x21, {jit}",          // jitfn
        "movz x19, #0x1234",       // sentinel in a callee-saved register
        "ldr x0, [sp, #24]",       // first arg: buffer pointer (reloaded from frame)
        "blr x21",                 // first pass: setjmp -> 0
        "cmp x0, #0",
        "b.ne 4f",                 // resumed with payload: skip the jump
        "ldr x0, [sp, #24]",
        "mov x1, #7",
        "bl {lj}",                 // longjmp: does not return here
        // resumed here (or in the callee) after the payload was delivered:
        "4:",
        "movz x10, #0x1234",
        "cmp x19, x10",
        "b.ne 2f",
        "cmp x0, #7",
        "b.ne 2f",
        "mov {ok}, #1",
        "b 3f",
        "2:",
        "mov {ok}, #0",
        "3:",
        "ldr x30, [sp, #16]",
        "ldp x19, x21, [sp], #32",
        ok = out(reg) ok,
        jit = in(reg) jitfn,
        buf = in(reg) buf,
        lj = sym m0_ctx_longjmp,
        out("x0") _,
        out("x1") _,
        out("x10") _,
        options(preserves_flags),
    ) };
    ok
}

#[test]
#[cfg(target_arch = "aarch64")]
fn context_switch_resumes_inside_jit_frame() {
    use cranelift_codegen::ir::{AbiParam, InstBuilder};
    use cranelift_module::Linkage;
    use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
    use cranelift_module::Module;

    let mut buf = [0u64; 32];

    // JIT function: f(x) = m0_ctx_setjmp(&x-as-buf?) — no: signature I64->I64,
    // body: call m0_ctx_setjmp(x) and return the result. On resume it returns
    // the longjmp payload (7).
    let mut builder = probe::jit_builder(&[]);
    builder.symbol("m0_ctx_setjmp", m0_ctx_setjmp as *const u8);
    let mut module = cranelift_jit::JITModule::new(builder);
    let mut ssig = module.make_signature();
    ssig.params.push(AbiParam::new(cranelift_codegen::ir::Type::int(64).unwrap()));
    ssig.returns.push(AbiParam::new(cranelift_codegen::ir::Type::int(64).unwrap()));
    let sj_id = module.declare_function("m0_ctx_setjmp", Linkage::Import, &ssig).unwrap();

    let sig = probe::sig_i64_i64(&module);
    let func_id = module.declare_function("jit_probe", Linkage::Export, &sig).unwrap();
    let mut ctx = module.make_context();
    ctx.func.signature = sig;
    let sjref = module.declare_func_in_func(sj_id, &mut ctx.func);
    {
        let mut fctx = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let block = b.create_block();
        b.append_block_params_for_function_params(block);
        b.switch_to_block(block);
        b.seal_block(block);
        let x = b.block_params(block)[0];
        let r = b.ins().call(sjref, &[x]);
        let v = b.inst_results(r)[0];
        b.ins().return_(&[v]);
        b.finalize(module.isa().frontend_config());
    }
    module.define_function(func_id, &mut ctx).unwrap();
    module.finalize_definitions().unwrap();
    let jit_addr = module.get_finalized_function(func_id);

    let wrapper: unsafe extern "C" fn(u64, *mut u64) -> i64 =
        unsafe { std::mem::transmute(m0_wrapper as *const u8) };
    let ok = unsafe { wrapper(jit_addr as u64, buf.as_mut_ptr()) };
    assert_eq!(
        ok, 1,
        "context-switch cycle failed (sentinel or payload lost)"
    );
    // Also confirms the buffer was actually written (setjmp ran inside JIT code).
    assert!(buf.iter().any(|&w| w != 0));
}
/// Bisect helper: same cycle with a *native* probe function instead of JIT.
#[cfg(target_arch = "aarch64")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn m0_native_probe(buf: *mut u64) -> i64 {
    unsafe { m0_ctx_setjmp(buf) }
}

#[test]
#[cfg(target_arch = "aarch64")]
fn context_switch_native_only() {
    let mut buf = [0u64; 32];
    let wrapper: unsafe extern "C" fn(u64, *mut u64) -> i64 =
        unsafe { std::mem::transmute(m0_wrapper as *const u8) };
    let ok = unsafe { wrapper(m0_native_probe as u64, buf.as_mut_ptr()) };
    assert_eq!(ok, 1, "native-only context-switch cycle failed");
}

/// Minimal bisect: setjmp/longjmp with no wrapper and no JIT.
#[test]
#[cfg(target_arch = "aarch64")]
fn setjmp_longjmp_minimal() {
    let mut buf = [0u64; 32];
    let r = unsafe { m0_ctx_setjmp(buf.as_mut_ptr()) };
    if r == 0 {
        assert!(buf.iter().any(|&w| w != 0), "buffer not written");
        // Resume inside this frame with payload 7: control re-enters right
        // after the setjmp call with r == 7 (classic setjmp semantics).
        unsafe { m0_ctx_longjmp(buf.as_mut_ptr(), 7) };
    }
    assert_eq!(r, 7, "longjmp payload not delivered");
}
