//! P10 (`$$` patch-points, V10): the `$$`-in-expression conformance
//! requirement (HC-EXP-07) needs a finalize-time way to place a *code
//! address* into memory. Cranelift exposes `DataDescription::
//! write_function_addr` (reloc-driven) and writable JIT data; this probe
//! verifies:
//! 1. a JIT data cell initialized with a function address resolves to
//!    `get_finalized_function`'s address after finalize;
//! 2. the cell remains writable afterwards (patch-point semantics).
//!
//! Block-level `$$` (address of a point *inside* a function) additionally
//! needs function+offset arithmetic — recorded as an M3 design note; the
//! `FunctionOffset` reloc target seen in `cranelift-jit/src/backend.rs`
//! (`get_address(ModuleRelocTarget::FunctionOffset(..))`) suggests first-class
//! support.

use cranelift_codegen::ir::{AbiParam, InstBuilder};
use cranelift_module::Linkage;
use cranelift_module::{DataDescription, Module};

#[test]
fn data_cell_holds_code_address_and_is_patchable() {
    let mut module = probe::jit_module(&[]);

    // Target function: identity.
    let sig = probe::sig_i64_i64(&module);
    let func_id = module.declare_function("target_func", Linkage::Export, &sig).unwrap();
    let mut ctx = module.make_context();
    ctx.func.signature = sig;
    {
        let mut fctx = cranelift_frontend::FunctionBuilderContext::new();
        let mut b = cranelift_frontend::FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let block = b.create_block();
        b.append_block_params_for_function_params(block);
        b.switch_to_block(block);
        b.seal_block(block);
        let x = b.block_params(block)[0];
        b.ins().return_(&[x]);
        b.finalize(module.isa().frontend_config());
    }
    module.define_function(func_id, &mut ctx).unwrap();

    // Data cell: 8 bytes, initialized with the function's address.
    let data_id = module
        .declare_data("code_cell", Linkage::Export, true /* writable */, false)
        .unwrap();
    let mut data = DataDescription::new();
    data.define_zeroinit(8);
    let fref = module.declare_func_in_data(func_id, &mut data);
    data.write_function_addr(0, fref);
    module.define_data(data_id, &data).unwrap();

    module.finalize_definitions().unwrap();

    let func_addr = module.get_finalized_function(func_id);
    let (cell, size) = module.get_finalized_data(data_id);
    assert_eq!(size, 8);
    let resolved = unsafe { (cell as *const i64).read_unaligned() };
    assert_eq!(
        resolved as *const u8,
        func_addr,
        "data-cell function-address reloc did not resolve to the JIT entry point"
    );

    // Patch-point semantics: the cell is writable after finalize.
    unsafe {
        (cell as *mut i64).write_unaligned(func_addr as i64); // re-write same value
        assert_eq!((cell as *const i64).read_unaligned(), func_addr as i64);
    }
}
