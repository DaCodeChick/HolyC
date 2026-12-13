//! P7: assembly-island interoperability & executable-memory management.
//!
//! The island design (docs/01 §7.3) requires: allocating writable-then-
//! executable memory, writing hand-assembled bytes, and calling into it from
//! JIT code through the host-symbol mechanism. This probe executes exactly
//! that mechanism on the host ISA (aarch64): a 2-instruction island
//! (`movz w0,#7; ret`) called from JIT-compiled code.
//!
//! (x86-64 island *execution* cannot run on this arm64 host in-process;
//! the x86 encode→link→run path is covered by t06's Rosetta test at the
//! function level. Island byte-generation fidelity for x86-64 is an M7
//! concern with byte goldens.)

use cranelift_codegen::ir::{AbiParam, InstBuilder, Type};
use cranelift_module::Linkage;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::Module;

/// arm64: `movz w0, #7` = E0 00 80 52 ; `ret` = C0 03 5F D6
const ISLAND_BYTES: [u8; 8] = [0xE0, 0x00, 0x80, 0x52, 0xC0, 0x03, 0x5F, 0xD6];

#[test]
fn jit_calls_handwritten_island() {
    // 1. Allocate executable memory.
    unsafe {
        let prot = libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC;
        let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS;
        let mut page = libc::mmap(
            std::ptr::null_mut(),
            4096,
            prot,
            flags,
            -1,
            0,
        );
        let mut used_jit_write_protect = false;
        if page == libc::MAP_FAILED {
            // Hardened-runtime path: MAP_JIT + write-protect toggle.
            const MAP_JIT: libc::c_int = 0x800;
            page = libc::mmap(std::ptr::null_mut(), 4096, prot, flags | MAP_JIT, -1, 0);
            assert_ne!(page, libc::MAP_FAILED, "mmap failed");
            used_jit_write_protect = true;
            unsafe extern "C" {
                fn pthread_jit_write_protect_np(enabled: libc::c_int);
            }
            pthread_jit_write_protect_np(0); // writable
        }
        std::ptr::copy_nonoverlapping(ISLAND_BYTES.as_ptr(), page as *mut u8, 8);
        if used_jit_write_protect {
            unsafe extern "C" {
                fn pthread_jit_write_protect_np(enabled: libc::c_int);
            }
            pthread_jit_write_protect_np(1); // execute-only again
        }
        eprintln!(
            "island page at {:p} (MAP_JIT={used_jit_write_protect})",
            page
        );

        // 2. JIT a function that calls the island through the symbol table.
        let mut builder = probe::jit_builder(&[]);
        builder.symbol("m0_island", page as *const u8);
        let mut module = cranelift_jit::JITModule::new(builder);
        let mut isig = module.make_signature();
        isig.returns.push(AbiParam::new(Type::int(64).unwrap()));
        let island_id = module.declare_function("m0_island", Linkage::Import, &isig).unwrap();
        let mut osig = module.make_signature();
        osig.returns.push(AbiParam::new(Type::int(64).unwrap()));
        let func_id = module.declare_function("call_island", Linkage::Export, &osig).unwrap();
        let mut ctx = module.make_context();
        ctx.func.signature = osig;
        let iref = module.declare_func_in_func(island_id, &mut ctx.func);
        {
            let mut fctx = FunctionBuilderContext::new();
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
            let block = b.create_block();
            b.switch_to_block(block);
            b.seal_block(block);
            let r = b.ins().call(iref, &[]);
            let v = b.inst_results(r)[0];
            b.ins().return_(&[v]);
            b.finalize(module.isa().frontend_config());
        }
        module.define_function(func_id, &mut ctx).unwrap();
        module.finalize_definitions().unwrap();
        let addr = module.get_finalized_function(func_id);
        let f: unsafe extern "C" fn() -> i64 = unsafe { std::mem::transmute(addr) };
        assert_eq!(unsafe { f() }, 7, "island call failed");
        libc::munmap(page, 4096);
    }
}
