//! P11: target coverage & data-layout representation (V1/V3/V4 + the
//! "does not preclude future targets" requirement).
//!
//! Enumerates which triples `cranelift_codegen::isa::lookup` accepts on
//! 0.135.11, and records per-target frontend config (pointer width, default
//! calling convention) plus triple-level endianness — the facts the target
//! capability table (docs/01 §6.4) must be driven by, not `cfg` branches.

use cranelift_codegen::settings;

const TRIPLES: &[&str] = &[
    "x86_64-unknown-linux-gnu",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
    "aarch64-unknown-linux-gnu",
    "riscv64gc-unknown-linux-gnu",
    "s390x-unknown-linux-gnu", // big-endian
    "powerpc64-unknown-linux-gnu",
    // Expected-unsupported (32-bit and others) — recorded, not assumed:
    "i686-unknown-linux-gnu",
    "armv7-unknown-linux-gnueabihf",
    "mips-unknown-linux-gnu",
    "wasm32-unknown-unknown",
];

#[test]
fn enumerate_supported_targets() {
    let mut supported = vec![];
    let mut unsupported = vec![];
    for triple in TRIPLES {
        match cranelift_codegen::isa::lookup_by_name(triple) {
            Ok(builder) => {
                let finished = settings::Flags::new(settings::builder());
                match builder.finish(finished) {
                    Ok(isa) => {
                        let fc = isa.frontend_config();
                        let endian = isa.triple().endianness();
                        supported.push(format!(
                            "{triple}: ptr={} bits, call_conv={:?}, endianness={:?}",
                            fc.pointer_bits(),
                            fc.default_call_conv,
                            endian,
                        ));
                    }
                    Err(e) => unsupported.push(format!("{triple}: lookup ok, finish failed: {e}")),
                }
            }
            Err(e) => unsupported.push(format!("{triple}: {e}")),
        }
    }
    for s in &supported {
        println!("SUPPORTED  {s}");
    }
    for u in &unsupported {
        println!("UNSUPPORTED  {u}");
    }
    // Pinned expectations (fail loudly if a future Cranelift changes them):
    assert!(supported.iter().any(|s| s.starts_with("x86_64-unknown-linux-gnu")));
    assert!(supported.iter().any(|s| s.starts_with("aarch64-apple-darwin")));
    assert!(supported.iter().any(|s| s.starts_with("s390x-unknown-linux-gnu")));
    // s390x must report big-endian — the BE headroom claim.
    let s390 = supported.iter().find(|s| s.starts_with("s390x")).unwrap();
    assert!(s390.contains("Ok(Big)"), "s390x endianness: {s390}");
    // 32-bit targets must currently be absent (recorded limitation).
    assert!(
        unsupported.iter().any(|u| u.starts_with("i686")),
        "i686 unexpectedly supported: {supported:?}"
    );
}

/// V3: `popcnt` lowering per target with default CPU features — object-level
/// observation (instruction vs libcall/trap).
#[test]
fn popcnt_lowering_observation() {
    for (triple, expect) in [
        ("aarch64-unknown-linux-gnu", "popcnt instruction (baseline in ARMv8)"),
        ("x86_64-unknown-linux-gnu", "popcnt requires SSE4.2 feature flag; observe default"),
    ] {
        let mut builder = cranelift_codegen::isa::lookup_by_name(triple).unwrap();
        let isa = builder
            .finish(settings::Flags::new(settings::builder()))
            .unwrap();
        let obj = cranelift_object::ObjectBuilder::new(
            isa,
            "popcnt_probe",
            cranelift_module::default_libcall_names(),
        )
        .unwrap();
        let mut module = cranelift_object::ObjectModule::new(obj);
        use cranelift_codegen::ir::{AbiParam, InstBuilder, Type};
        use cranelift_module::{Linkage, Module};
        let mut sig = module.make_signature();
        sig.params.push(AbiParam::new(Type::int(64).unwrap()));
        sig.returns.push(AbiParam::new(Type::int(64).unwrap()));
        let fid = module.declare_function("pc", Linkage::Export, &sig).unwrap();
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
            let r = b.ins().popcnt(x);
            b.ins().return_(&[r]);
            b.finalize(module.isa().frontend_config());
        }
        module.define_function(fid, &mut ctx).unwrap();
        let bytes = module.finish().emit().unwrap();
        let dir = std::env::temp_dir();
        let path = dir.join(format!("holyc-m0-popcnt-{}.o", std::process::id()));
        std::fs::write(&path, &bytes).unwrap();
        let dis = String::from_utf8_lossy(
            &std::process::Command::new("llvm-objdump")
                .args(["-d", "--no-show-raw-insn"])
                .arg(&path)
                .output()
                .unwrap()
                .stdout,
        )
        .to_string();
        let _ = std::fs::remove_file(&path);
        println!("--- {triple} popcnt ({expect}) ---\n{dis}");
    }
}
