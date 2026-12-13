//! P9/P10: AOT object generation, relocations, linking — and cross-target
//! execution where the host permits (Rosetta 2 runs x86-64 userland on
//! Apple Silicon, giving a genuine x86-64 execute check on this machine).
//!
//! Covers V2 (object formats), the AOT half of fallback trigger 1, and the
//! `popcnt` instruction-vs-fallback question (V3) via disassembly.

use cranelift_codegen::ir::{AbiParam, InstBuilder, Type};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_codegen::settings::Configurable as _;
use cranelift_module::{DataDescription, Linkage, Module};
use std::path::PathBuf;
use std::process::Command;

fn i64t() -> Type {
    Type::int(64).unwrap()
}

fn make_isa(triple: &str) -> cranelift_codegen::isa::OwnedTargetIsa {
    let mut builder = cranelift_codegen::isa::lookup_by_name(triple)
        .unwrap_or_else(|e| panic!("lookup {triple}: {e}"));
    // popcnt-related CPU features stay at ISA defaults; we observe what the
    // default lowering does (V3).
    //
    // log2_min_function_alignment=4 (16 bytes): with the default (0), emitted
    // object sections carry alignment 1 and the Mach-O linker warns
    // ("alignment of atom ... is too small", "disabling chained fixups").
    // M0 observation pinned here; production will set this deliberately.
    let mut flags = cranelift_codegen::settings::builder();
    flags
        .set("log2_min_function_alignment", "4")
        .expect("log2_min_function_alignment settable");
    // is_pic=true is REQUIRED for linkable Mach-O output when calling
    // imported (non-colocated) symbols: with is_pic=false the aarch64/x64
    // backends materialize the external address through a literal pool with
    // an absolute text relocation, which ld64 rejects ("Illegal text-
    // relocations"). With PIC the call becomes GOT-indirect and links.
    // M0 experiment: default flags fail, is_pic=true links and runs.
    flags.set("is_pic", "true").expect("is_pic settable");
    builder
        .finish(cranelift_codegen::settings::Flags::new(flags))
        .unwrap_or_else(|e| panic!("finish {triple}: {e}"))
}

/// Build an object file exporting:
/// - `hc_add(a,b)` = a+b+helper(a)  (helper is an imported C symbol → reloc)
/// - `hc_popcnt(x)` = popcnt(x)
/// - data `hc_const` = 0xDEADBEEF
fn build_object(triple: &str, out: &PathBuf) -> Vec<u8> {
    let isa = make_isa(triple);
    let builder = cranelift_object::ObjectBuilder::new(
        isa,
        "holyc_probe",
        cranelift_module::default_libcall_names(),
    )
    .unwrap();
    let mut module = cranelift_object::ObjectModule::new(builder);

    // sig: (i64,i64)->i64
    let mut sig = module.make_signature();
    sig.params.push(AbiParam::new(i64t()));
    sig.params.push(AbiParam::new(i64t()));
    sig.returns.push(AbiParam::new(i64t()));
    let add_id = module.declare_function("hc_add", Linkage::Export, &sig).unwrap();

    // imported helper: (i64)->i64
    let mut hsig = module.make_signature();
    hsig.params.push(AbiParam::new(i64t()));
    hsig.returns.push(AbiParam::new(i64t()));
    let helper_id = module.declare_function("m0_helper", Linkage::Import, &hsig).unwrap();

    // sig: (i64)->i64 for popcnt
    let mut psig = module.make_signature();
    psig.params.push(AbiParam::new(i64t()));
    psig.returns.push(AbiParam::new(i64t()));
    let popcnt_id = module.declare_function("hc_popcnt", Linkage::Export, &psig).unwrap();

    // hc_add body
    {
        let mut ctx = module.make_context();
        ctx.func.signature = sig;
        let helper = module.declare_func_in_func(helper_id, &mut ctx.func);
        {
            let mut fctx = FunctionBuilderContext::new();
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
            let block = b.create_block();
            b.append_block_params_for_function_params(block);
            b.switch_to_block(block);
            b.seal_block(block);
            let p0 = b.block_params(block)[0];
            let p1 = b.block_params(block)[1];
            let r = b.ins().call(helper, &[p0]);
            let h = b.inst_results(r)[0];
            let s = b.ins().iadd(p0, p1);
            let t = b.ins().iadd(s, h);
            b.ins().return_(&[t]);
            b.finalize(module.isa().frontend_config());
        }
        module.define_function(add_id, &mut ctx).unwrap();
    }
    // hc_popcnt body
    {
        let mut ctx = module.make_context();
        ctx.func.signature = psig;
        {
            let mut fctx = FunctionBuilderContext::new();
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
            let block = b.create_block();
            b.append_block_params_for_function_params(block);
            b.switch_to_block(block);
            b.seal_block(block);
            let x = b.block_params(block)[0];
            let p = b.ins().popcnt(x);
            b.ins().return_(&[p]);
            b.finalize(module.isa().frontend_config());
        }
        module.define_function(popcnt_id, &mut ctx).unwrap();
    }
    // hc_const data
    {
        let data_id = module
            .declare_data("hc_const", Linkage::Export, false, false)
            .unwrap();
        let mut data = DataDescription::new();
        data.define(0xDEAD_BEEFu64.to_ne_bytes().to_vec().into_boxed_slice());
        module.define_data(data_id, &data).unwrap();
    }

    let product = module.finish();
    let bytes = product.emit().unwrap();
    std::fs::write(out, &bytes).unwrap();
    bytes
}

fn run<C: std::borrow::BorrowMut<std::process::Command>>(mut cmd: C) -> String {
    let out = cmd.borrow_mut().output().unwrap();
    String::from_utf8_lossy(&out.stdout).to_string()
        + &String::from_utf8_lossy(&out.stderr)
}

const C_MAIN: &str = r#"
#include <stdio.h>
long hc_add(long, long);
long hc_popcnt(long);
extern const long hc_const;
long m0_helper(long a) { return a * 2; }
int main(void) {
    long ok = 1;
    if (hc_add(20, 22) != 20 + 22 + 40) ok = 0;      /* helper(20)=40 */
    if (hc_popcnt(0xFF) != 8) ok = 0;
    if (hc_const != 0xDEADBEEF) ok = 0;
    printf("%ld\n", ok);
    return ok == 1 ? 0 : 3;
}
"#;

/// Host-target AOT: emit Mach-O, link with clang, execute.
#[test]
fn aot_host_emit_link_run() {
    let dir = std::env::temp_dir().join(format!("holyc-m0-aot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let obj = dir.join("probe.o");
    build_object("aarch64-apple-darwin", &obj);
    let file = run(Command::new("file").arg(&obj));
    assert!(file.contains("Mach-O"), "expected Mach-O, got: {file}");
    let relocs = run(Command::new("otool").args(["-rv", obj.to_str().unwrap()]));
    assert!(
        relocs.contains("m0_helper"),
        "expected a relocation against the imported symbol, got:\n{relocs}"
    );
    let c = dir.join("main.c");
    std::fs::write(&c, C_MAIN).unwrap();
    let exe = dir.join("prog");
    let link = run(Command::new("clang").args(["-O0", "-o"]).arg(&exe).arg(&c).arg(&obj));
    assert!(link.trim().is_empty(), "link failed: {link}");
    let out = run(Command::new(&exe));
    assert_eq!(out.trim(), "1", "AOT program miscomputed: {out}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// x86-64 on Apple Silicon: emit a Mach-O x86-64 object, link with
/// `clang -arch x86_64`, and execute under Rosetta 2 — a real x86-64
/// codegen+link+execute verification on an arm64 host.
#[test]
fn aot_x86_64_macho_emit_link_run_rosetta() {
    // Rosetta availability probe.
    let probe = Command::new("arch")
        .args(["-x86_64", "/usr/bin/true"])
        .status();
    if !matches!(&probe, Ok(s) if s.success()) {
        eprintln!("SKIP: Rosetta 2 not available");
        return;
    }
    let dir = std::env::temp_dir().join(format!("holyc-m0-aot64-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let obj = dir.join("probe64.o");
    build_object("x86_64-apple-darwin", &obj);
    let file = run(Command::new("file").arg(&obj));
    assert!(file.contains("x86_64"), "expected x86_64 Mach-O, got: {file}");
    let c = dir.join("main.c");
    std::fs::write(&c, C_MAIN).unwrap();
    let exe = dir.join("prog64");
    let link = run(
        Command::new("clang")
            .args(["-arch", "x86_64", "-O0", "-o"])
            .arg(&exe)
            .arg(&c)
            .arg(&obj),
    );
    assert!(link.trim().is_empty(), "x86_64 link failed: {link}");
    let out = run(Command::new("arch").args(["-x86_64"]).arg(&exe));
    assert_eq!(out.trim(), "1", "x86_64 AOT program miscomputed: {out}");
    // V3 observation: how did popcnt lower on x86-64 with default features?
    let dis = run(
        Command::new("llvm-objdump")
            .args(["-d", "--no-show-raw-insn", obj.to_str().unwrap()]),
    );
    let popcnt_section = dis
        .split("hc_popcnt")
        .nth(1)
        .map(|s| s.lines().take(20).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default();
    eprintln!("x86_64 hc_popcnt disassembly:\n{popcnt_section}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// x86-64 Linux ELF: emit and inspect (no Linux linker/sysroot on this host;
/// execution deferred — recorded as a limitation).
#[test]
fn aot_x86_64_linux_elf_emit_inspect() {
    let dir = std::env::temp_dir().join(format!("holyc-m0-aotelf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let obj = dir.join("probe.elf.o");
    build_object("x86_64-unknown-linux-gnu", &obj);
    let file = run(Command::new("file").arg(&obj));
    assert!(file.contains("ELF") && file.contains("x86-64"), "got: {file}");
    let relocs = run(
        Command::new("llvm-objdump")
            .args(["-r", obj.to_str().unwrap()]),
    );
    assert!(
        relocs.contains("m0_helper"),
        "expected ELF relocation against m0_helper:\n{relocs}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// s390x (big-endian) ELF: emit and identify — proves the emitter is not
/// hardwired to little-endian (future BE-target headroom, roadmap §2
/// "does not preclude other targets").
#[test]
fn aot_s390x_big_endian_elf_emit() {
    let dir = std::env::temp_dir().join(format!("holyc-m0-aots390-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let obj = dir.join("probe.s390x.o");
    build_object("s390x-unknown-linux-gnu", &obj);
    let file = run(Command::new("file").arg(&obj));
    assert!(file.contains("ELF") && file.contains("s390"), "got: {file}");
    let _ = std::fs::remove_dir_all(&dir);
}
