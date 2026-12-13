//! P1/P4: Native JIT execution on the host target + host symbol resolution.
//!
//! Verifies:
//! - JIT compilation & execution works on aarch64-apple-darwin (host).
//! - `JITBuilder::symbol` static table + `symbol_lookup_fn` fallback chain.
//! - Executable-memory management: default `SystemMemoryProvider` mmaps
//!   PROT_READ|PROT_EXEC code (observed via successful execution).

use cranelift_codegen::ir::InstBuilder as _;
use probe::{call_i64_i64, jit_module};

#[unsafe(no_mangle)]
pub extern "C" fn host_add(a: i64, b: i64) -> i64 {
    a.wrapping_add(b)
}

#[test]
fn jit_runs_identity() {
    let mut module = jit_module(&[]);
    let (_, addr) = probe::jit_identity(&mut module, "ident");
    unsafe {
        assert_eq!(call_i64_i64(addr, 1234), 1234);
        assert_eq!(call_i64_i64(addr, -7), -7);
    }
}

#[test]
fn host_symbol_static_table_and_lookup_fn() {
    use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
    use cranelift_module::{Linkage, Module};

    let used_lookup = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut builder = probe::jit_builder(&[]);
    // Static table entry.
    builder.symbol("host_add", host_add as *const u8);
    // Fallback lookup fn (called for names not in the static table).
    {
        let seen = std::sync::Arc::clone(&used_lookup);
        builder.symbol_lookup_fn(Box::new(move |name: &str| {
            if name == "host_add2" && !seen.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return Some(host_add as *const u8);
            }
            None
        }));
    }
    let mut module = cranelift_jit::JITModule::new(builder);

    // JIT function: call host_add(x, 40) and host_add2(x, 2).
    let mut sig = module.make_signature();
    sig.params.push(cranelift_codegen::ir::AbiParam::new(
        cranelift_codegen::ir::Type::int(64).unwrap(),
    ));
    sig.returns.push(cranelift_codegen::ir::AbiParam::new(
        cranelift_codegen::ir::Type::int(64).unwrap(),
    ));
    let func_id = module
        .declare_function("probe", Linkage::Export, &sig)
        .unwrap();
    // Host function signatures (C ABI, two i64 params, i64 result).
    let add1 = {
        let mut s = module.make_signature();
        s.params.push(cranelift_codegen::ir::AbiParam::new(
            cranelift_codegen::ir::Type::int(64).unwrap(),
        ));
        s.params.push(cranelift_codegen::ir::AbiParam::new(
            cranelift_codegen::ir::Type::int(64).unwrap(),
        ));
        s.returns.push(cranelift_codegen::ir::AbiParam::new(
            cranelift_codegen::ir::Type::int(64).unwrap(),
        ));
        s
    };
    let host1_id = module.declare_function("host_add", Linkage::Import, &add1).unwrap();
    let host2_id = module.declare_function("host_add2", Linkage::Import, &add1).unwrap();
    let mut ctx = module.make_context();
    ctx.func.signature = sig;
    let f1 = module.declare_func_in_func(host1_id, &mut ctx.func);
    let f2 = module.declare_func_in_func(host2_id, &mut ctx.func);
    {
        let mut fctx = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let block = b.create_block();
        b.append_block_params_for_function_params(block);
        b.switch_to_block(block);
        b.seal_block(block);
        let x = b.block_params(block)[0];
        let c40 = b.ins().iconst(cranelift_codegen::ir::Type::int(64).unwrap(), 40);
        let c2 = b.ins().iconst(cranelift_codegen::ir::Type::int(64).unwrap(), 2);

        let r1call = b.ins().call(f1, &[x, c40]);
        let r1 = b.ins().call(f1, &[x, c40]);
        let v1 = b.inst_results(r1call)[0];
        let r2 = b.ins().call(f2, &[x, c2]);
        let v2 = b.inst_results(r2)[0];
        let sum = b.ins().iadd(v1, v2);
        b.ins().return_(&[sum]);
        b.finalize(module.isa().frontend_config());
    }
    module.define_function(func_id, &mut ctx).unwrap();
    module.finalize_definitions().unwrap();
    let addr = module.get_finalized_function(func_id);
    let out = unsafe { call_i64_i64(addr, 100) };
    assert_eq!(out, 100 + 40 + 100 + 2);
    assert!(used_lookup.load(std::sync::atomic::Ordering::SeqCst), "symbol_lookup_fn was not consulted");
}
