//! P6: aggregate passing/returning across the platform C ABI
//! (docs/01 §8.1 rules, revised by these findings).
//!
//! Source-level facts established first (cranelift-codegen 0.135.11):
//! - The IR has **no struct types** (`ir::Type` is scalar/vector only,
//!   `src/ir/types.rs`); aggregates are flattened into scalar params.
//! - `ArgumentPurpose::StructArgument(size)` marks a by-value struct param;
//!   on **aarch64 it panics** ("StructArgument parameters are not supported
//!   on arm64", `src/isa/aarch64/abi.rs`:248-252); on **x64 it is passed on
//!   the stack** regardless of SysV register classification
//!   (`src/isa/x64/abi.rs`:156-167).
//! - `ArgumentPurpose::StructReturn` (sret hidden pointer) is supported on
//!   aarch64 (`src/isa/aarch64/abi.rs`:255-268) and x64.
//!
//! Executed here (host aarch64):
//! - two-i64 flat return == C `{long,long}` return in x0/x1;
//! - sret (24 B struct return) via a `StructReturn` param == C caller;
//! - a `StructArgument` import panics at finalize (documented constraint,
//!   asserted so the constraint is pinned by a test).

use cranelift_codegen::ir::{AbiParam, ArgumentPurpose, InstBuilder, MemFlagsData, Type};
use cranelift_module::Linkage;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::Module;
use probe::jit_module;
use std::process::Command;

const C_SRC: &str = r#"
typedef struct { long a, b; } s2;
typedef struct { long a, b, c; } s3;
long callret2(void *fp) { s2 (*g)(void) = (s2 (*)(void)) fp; s2 v = g(); return v.a * 1000 + v.b; }
long callret3(void *fp) { s3 (*g)(void) = (s3 (*)(void)) fp; s3 v = g(); return v.a + v.b + v.c; }
"#;

fn i64t() -> Type {
    Type::int(64).unwrap()
}

struct Shim {
    dir: std::path::PathBuf,
    lib: *mut std::ffi::c_void,
}

impl Shim {
    fn build(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("holyc-m0-shim-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let c = dir.join("shim.c");
        let dylib = dir.join("libshim.dylib");
        std::fs::write(&c, C_SRC).unwrap();
        let status = Command::new("clang")
            .args(["-dynamiclib", "-O0", "-o"])
            .arg(&dylib)
            .arg(&c)
            .status()
            .expect("clang available");
        assert!(status.success(), "clang failed to build shim");
        eprintln!("shim dylib: {}", dylib.display());
        let nm = Command::new("nm").args(["-gU"]).arg(&dylib).output();
        eprintln!("nm: {:?}", nm.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()));
        let lib = unsafe {
            let path = std::ffi::CString::new(dylib.to_str().unwrap()).unwrap();
            let lib = libc::dlopen(path.as_ptr(), libc::RTLD_NOW);
            if lib.is_null() {
                let e = libc::dlerror();
                let msg = if e.is_null() { String::from("(no dlerror)") } else { std::ffi::CStr::from_ptr(e).to_string_lossy().into_owned() };
                panic!("dlopen failed: {msg}");
            }
            let e = libc::dlerror();
            if !e.is_null() {
                eprintln!("dlerror after dlopen: {}", std::ffi::CStr::from_ptr(e).to_string_lossy());
            }
            lib
        };
        Self { dir, lib }
    }
    fn sym(&self, name: &str) -> *const u8 {
        unsafe {
            // Observed on macOS 15 (arm64): dlsym resolves the *unmangled*
            // name for symbols stored mangled (_name) in the dylib.
            let cname = std::ffi::CString::new(name).unwrap();
            let p = libc::dlsym(self.lib, cname.as_ptr());
            if p.is_null() {
                let e = libc::dlerror();
                let msg = if e.is_null() { String::from("(no dlerror)") } else { std::ffi::CStr::from_ptr(e).to_string_lossy().into_owned() };
                panic!("dlsym {name} failed: {msg}");
            }
            p as *const u8
        }
    }
}

impl Drop for Shim {
    fn drop(&mut self) {
        if std::env::var("M0_KEEP").is_err() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

#[test]
fn flat_two_word_return_matches_c_struct_return() {
    // JIT: jret2() -> (7, 8) as two i64 returns; C caller reads them as s2.
    let shim = Shim::build(&std::thread::current().name().unwrap_or("t").to_string());
    let mut module = jit_module(&[]);
    let mut sig = module.make_signature();
    sig.returns.push(AbiParam::new(i64t()));
    sig.returns.push(AbiParam::new(i64t()));
    let func_id = module.declare_function("jret2", Linkage::Export, &sig).unwrap();
    let mut ctx = module.make_context();
    ctx.func.signature = sig;
    {
        let mut fctx = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let block = b.create_block();
        b.switch_to_block(block);
        b.seal_block(block);
        let v7 = b.ins().iconst(i64t(), 7);
        let v8 = b.ins().iconst(i64t(), 8);
        b.ins().return_(&[v7, v8]);
        b.finalize(module.isa().frontend_config());
    }
    module.define_function(func_id, &mut ctx).unwrap();
    module.finalize_definitions().unwrap();
    let addr = module.get_finalized_function(func_id);

    type Caller = unsafe extern "C" fn(*const u8) -> i64;
    let callret2 = shim.sym("callret2");
    let out = unsafe {
        let f: Caller = std::mem::transmute(callret2);
        f(addr)
    };
    assert_eq!(out, 7 * 1000 + 8, "two-word flat return != C s2 return");
}

#[test]
fn sret_24byte_return_matches_c_caller() {
    // JIT: jret3(hidden_ptr) writes {1,2,3} and returns the pointer
    // (StructReturn purpose, per aarch64/x64 SysV sret convention).
    let shim = Shim::build(&std::thread::current().name().unwrap_or("t").to_string());
    let mut module = jit_module(&[]);
    let mut sret_param = AbiParam::new(i64t());
    sret_param.purpose = ArgumentPurpose::StructReturn;
    let mut sig = module.make_signature();
    sig.params.push(sret_param);
    // No return values allowed with a StructReturn param (machinst/abi.rs:893-900);
    // the C caller reads the struct from its own buffer.
    let _ = &mut sig.returns;
    let func_id = module.declare_function("jret3", Linkage::Export, &sig).unwrap();
    let mut ctx = module.make_context();
    ctx.func.signature = sig;
    {
        let mut fctx = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let block = b.create_block();
        b.append_block_params_for_function_params(block);
        b.switch_to_block(block);
        b.seal_block(block);
        let p = b.block_params(block)[0];
        for (off, val) in [(0i32, 1i64), (8, 2), (16, 3)] {
            let v = b.ins().iconst(i64t(), val);
            b.ins().store(MemFlagsData::new(), v, p, off);
        }
        b.ins().return_(&[]);
        b.finalize(module.isa().frontend_config());
    }
    module.define_function(func_id, &mut ctx).unwrap();
    module.finalize_definitions().unwrap();
    let addr = module.get_finalized_function(func_id);

    type Caller = unsafe extern "C" fn(*const u8) -> i64;
    let callret3 = shim.sym("callret3");
    let out = unsafe {
        let f: Caller = std::mem::transmute(callret3);
        f(addr)
    };
    assert_eq!(out, 1 + 2 + 3, "sret 24B return != C caller expectation");
}

#[test]
fn struct_argument_by_value_is_unsupported_on_aarch64() {
    // Pins the source-derived constraint: importing a C function with a
    // by-value struct argument fails at finalize on arm64. If Cranelift ever
    // adds support, this test fails and the docs/01 §8.1 rule can be revisited.
    if std::env::var("CARGO_CFG_TARGET_ARCH").ok().as_deref() != Some("aarch64") {
        // x64: StructArgument is *stack-passed* (non-SysV); constraint differs.
        // Documented in research/notes/backend-verification.md; not executed here.
        return;
    }
    let shim = Shim::build(&std::thread::current().name().unwrap_or("t").to_string());
    let mut module = jit_module(&[]);
    let mut sp = AbiParam::new(i64t());
    sp.purpose = ArgumentPurpose::StructArgument(16);
    let mut sig = module.make_signature();
    sig.params.push(sp);
    sig.returns.push(AbiParam::new(i64t()));
    let _imp = module.declare_function("take2", Linkage::Import, &sig).unwrap();
    let mut sig2 = module.make_signature();
    sig2.returns.push(AbiParam::new(i64t()));
    let func_id = module.declare_function("wrapper", Linkage::Export, &sig2).unwrap();
    let mut ctx = module.make_context();
    ctx.func.signature = sig2;
    let take2_ref = module.declare_func_in_func(_imp, &mut ctx.func);
    {
        let mut fctx = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let block = b.create_block();
        b.switch_to_block(block);
        b.seal_block(block);
        // The call itself forces ABI computation for the StructArgument param.
        let zero = b.ins().iconst(i64t(), 0);
        let r = b.ins().call(take2_ref, &[zero]);
        let v = b.inst_results(r)[0];
        b.ins().return_(&[v]);
        b.finalize(module.isa().frontend_config());
    }
    module.define_function(func_id, &mut ctx).unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        module.finalize_definitions().unwrap();
    }));
    let _ = shim;
    assert!(
        result.is_err(),
        "expected StructArgument to be rejected on aarch64, but finalize succeeded"
    );
}
