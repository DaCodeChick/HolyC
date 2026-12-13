//! Shared helpers for the M0 backend-feasibility probes.
//!
//! This crate is a throwaway verification harness, not production code.
//! Recorded results: `research/notes/backend-verification.md`.

use cranelift_codegen::ir::{AbiParam, InstBuilder, Signature, Type};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{Linkage, Module};

/// Default JIT builder for the host target, with optional machine-scope flags
/// (e.g. `preserve_frame_pointers`).
pub fn jit_builder(flags: &[(&str, &str)]) -> JITBuilder {
    JITBuilder::with_flags(flags, cranelift_module::default_libcall_names())
        .expect("host target supported by Cranelift")
}

/// A fresh JIT module for the host target.
pub fn jit_module(flags: &[(&str, &str)]) -> JITModule {
    JITModule::new(jit_builder(flags))
}

/// `I64 -> I64` signature using the target's default (C) calling convention.
pub fn sig_i64_i64(module: &JITModule) -> Signature {
    let mut sig = module.make_signature();
    sig.params.push(AbiParam::new(Type::int(64).unwrap()));
    sig.returns.push(AbiParam::new(Type::int(64).unwrap()));
    sig
}

/// Build an identity function `f(x) = x` with the given name; returns
/// `(module, FuncId, entry_address)`. The module stays alive so the caller
/// can invoke `addr`.
pub fn jit_identity(
    module: &mut JITModule,
    name: &str,
) -> (cranelift_module::FuncId, *const u8) {
    let sig = sig_i64_i64(module);
    let func_id = module.declare_function(name, Linkage::Export, &sig).unwrap();
    let mut ctx = module.make_context();
    ctx.func.signature = sig;
    {
        let mut fctx = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let block = b.create_block();
        b.append_block_params_for_function_params(block);
        b.switch_to_block(block);
        b.seal_block(block);
        let x = b.block_params(block)[0];
        b.ins().return_(&[x]);
        b.finalize(module.isa().frontend_config());
    }
    module.define_function(func_id, &mut ctx).unwrap();
    module.finalize_definitions().unwrap();
    let addr = module.get_finalized_function(func_id);
    (func_id, addr)
}

/// Call a JIT-compiled `I64 -> I64` function.
///
/// # Safety
/// `addr` must be the entry point of a finalized identity-shaped function.
pub unsafe fn call_i64_i64(addr: *const u8, arg: i64) -> i64 {
    let f: unsafe extern "C" fn(i64) -> i64 = unsafe { std::mem::transmute(addr) };
    unsafe { f(arg) }
}
/// Build a JIT function `f(x: I64) -> I64` from a closure body; returns the
/// module (keep alive while calling) and the entry address.
pub fn jitted1(
    flags: &[(&str, &str)],
    name: &str,
    body: impl FnOnce(&mut FunctionBuilder, cranelift_codegen::ir::Value) -> cranelift_codegen::ir::Value,
) -> (JITModule, *const u8) {
    let mut module = jit_module(flags);
    let sig = sig_i64_i64(&module);
    let func_id = module.declare_function(name, Linkage::Export, &sig).unwrap();
    let mut ctx = module.make_context();
    ctx.func.signature = sig;
    {
        let mut fctx = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let block = b.create_block();
        b.append_block_params_for_function_params(block);
        b.switch_to_block(block);
        b.seal_block(block);
        let x = b.block_params(block)[0];
        let r = body(&mut b, x);
        b.ins().return_(&[r]);
        b.finalize(module.isa().frontend_config());
    }
    module.define_function(func_id, &mut ctx).unwrap();
    module.finalize_definitions().unwrap();
    let addr = module.get_finalized_function(func_id);
    (module, addr)
}

