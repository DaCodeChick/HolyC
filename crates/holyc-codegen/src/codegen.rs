// SPDX-License-Identifier: AGPL-3.0-only
//! MIR → Cranelift lowering (M3).
//!
//! The lowering consumes the typed MIR (the frontend is the sole
//! resolver; the ABI is already materialized in the IR: sret pointers,
//! hidden variadic vectors, truncate-on-store/extend-on-load storage)
//! and emits Cranelift IR through the generic [`cranelift_module::Module`]
//! surface — the same code path serves the JIT session (`cranelift-jit`)
//! and a future AOT pipeline (`cranelift-object`).
//!
//! # Target facts
//!
//! Nothing here branches on `cfg!` target facts (D10). The pointer type
//! and default call convention come from the module's own
//! `TargetFrontendConfig`; the architecture gate reads the capability
//! table. The lowering requires a 64-bit target (the documented M3 value
//! model platform); a narrower target is a controlled error, never a
//! silent assumption.
//!
//! # Value representation (the 64-bit word model)
//!
//! Every integer lives in an `i64` register regardless of its declared
//! storage width; floats live in `f64` registers. Narrow storage is a
//! *memory* fact, not a register fact: loads use the extending
//! `sload8`/`uload8`/… forms and stores the truncating `istore8`/…
//! forms, exactly mirroring the IR's extend-on-load / truncate-on-store
//! rule. Explicit [`ConvOp`] width changes are bit-level word
//! operations (mask / sign-fill), never register retypes.
//!
//! # ABI conventions in the wire (architecture §8.1)
//!
//! - A > 8-byte class return is a hidden **leading** sret pointer with
//!   a void return — an ordinary parameter in the MIR signature; calls
//!   pass the buffer pointer like any argument.
//! - A variadic **extern** call passes only the hidden `(argc, argv)`
//!   pair: the host shim reads every argument from the vector. This is
//!   the uniform shape across call sites of differing arity (recorded
//!   M3 host-ABI convention).
//! - A variadic call to a module function passes the full wire shape
//!   (declared parameters, then `(argc, argv)`) — the definition's MIR
//!   parameters include the pair, so definition and call agree.
//! - `argv` is a caller-frame word array holding all arguments in
//!   order; floats ride it as their bit pattern (the lowering bitcasts
//!   at the store).
//!
//! # Symbol resolution (the backend's identity scheme)
//!
//! The 0.138 backend resolves code references through the module's
//! declared identities: a `User { namespace, index }` relocation names
//! `namespace == 0` → function `FuncId`, `namespace == 1` → data
//! `DataId`. Every local function, extern, global, and `$$` patch cell
//! is therefore **declared on the module up front**; the per-function
//! encoder only mints `FuncRef`s / `GlobalValue`s from those identities
//! (the same construction `cranelift-module` itself uses for
//! `declare_func_in_func` / `declare_data_in_func`). The encoder never
//! needs the module handle — declarations happen before the bodies.
//!
//! # `$$` patch points (HC-EXP-07 / V10)
//!
//! Each `PatchPoint` materializes an 8-byte data cell whose content is
//! a `write_function_addr` relocation to the enclosing function: after
//! the backend's finalize pass the cell *is* the function's final
//! address (the M0-verified mechanism). The granularity is
//! function-level; the use site carries the HC-T001 warning — the
//! constraint is diagnosed, never silent.
//!
//! # Flag builtins
//!
//! `Carry`/`GetRFlags`/`SetRFlags`/`GetRBP` carry no portable semantics
//! (they observe machine condition codes / the frame chain). Their
//! architecture-specific mechanisms (flag-adjacent fusion islands, M7)
//! do not exist yet: every `InstrKind::FlagOp` is a controlled
//! [`CodegenError::FlagBuiltinUnsupported`] — diagnosed, never faked.

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::immediates::Imm64;
use cranelift_codegen::ir::types::{F64, I64};
use cranelift_codegen::ir::{
    AbiParam, BlockArg, ExtFuncData, GlobalValueData, InstBuilder, Signature, StackSlotData,
    StackSlotKind, Type, UserExternalName,
};
use cranelift_codegen::isa::CallConv;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{DataDescription, DataId, FuncId, Linkage, Module, ModuleRelocTarget};
use thiserror::Error;

use holyc_mir::ir::{
    self as mir, CmpKind, CmpOp, ConvOp, FlagOp, FloatBinOp, Instr, InstrKind, IntBinOp, PtrBinOp,
    StorageSlot, Term,
};
use holyc_mir::ty::{MirType, TyId, TypeCtx};

use crate::target::{Arch, TargetInfo};

/// The default memory flags (empty flag set) for plain loads/stores.
fn mflags() -> cranelift_codegen::ir::MemFlagsData {
    cranelift_codegen::ir::MemFlagsData::new()
}

/// A controlled lowering failure (never a panic; the driver renders the
/// identity and fails the build with exit status 1).
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum CodegenError {
    /// The target's pointer width is not 64 (the documented M3 value
    /// model platform).
    #[error("target pointer width {0} is not 64; M3 requires a 64-bit target")]
    NonSixtyFourBitTarget(u16),
    /// The architecture is outside the M3-verified set (the capability
    /// table is the authority).
    #[error("unsupported architecture for M3 codegen: {0}")]
    UnsupportedArch(String),
    /// A flag-dependent builtin (`Carry`/`GetRFlags`/`SetRFlags`/
    /// `GetRBP`) was reached: its architecture-specific mechanism
    /// (fusion islands) lands with M7.
    #[error("flag-dependent builtin {0} is not supported on this target yet (M7)")]
    FlagBuiltinUnsupported(&'static str),
    /// Two call sites of one non-variadic extern disagree on the
    /// signature (the declaration materializes from the first call
    /// site; a second, different shape cannot be served).
    #[error("extern '{name}' is called with conflicting signatures")]
    ExternSignatureMismatch {
        /// The extern symbol name.
        name: String,
    },
    /// A MIR shape the M3 lowering does not carry (each variant names
    /// the construct; all are diagnosed, none silently dropped).
    #[error("unsupported MIR construct: {0}")]
    Unsupported(&'static str),
    /// A Cranelift module operation failed.
    #[error("cranelift module error: {0}")]
    Module(String),
}

impl From<cranelift_module::ModuleError> for CodegenError {
    fn from(e: cranelift_module::ModuleError) -> Self {
        // Flatten the error chain: the outer text is generic ("Verifier
        // errors"); the detail lives in the sources.
        use std::error::Error as _;
        let mut msg = e.to_string();
        let mut src = e.source();
        while let Some(s) = src {
            msg.push_str(": ");
            msg.push_str(&s.to_string());
            src = s.source();
        }
        Self::Module(msg)
    }
}

/// A `$$` patch-point cell: an 8-byte data cell whose content resolves
/// to the enclosing function's final address at finalize time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatchPoint {
    /// The cell's data declaration.
    pub cell: DataId,
}

/// What [`lower_module`] produces: the declaration identities the
/// driver needs after compilation.
#[derive(Debug, Default)]
pub struct Lowered {
    /// Per MIR function identity, its declaration (index-aligned with
    /// `holyc_mir::ir::Module::functions`).
    pub functions: Vec<FuncId>,
    /// The `$$` patch-point cells (inspection and diagnostics).
    pub patch_points: Vec<PatchPoint>,
    /// Per MIR global, its data declaration (index-aligned with
    /// `holyc_mir::ir::Module::globals`).
    pub globals: Vec<DataId>,
    /// The extern symbols the emitted code actually references (a
    /// call or an address materialization), in first-use order with
    /// the first use's span — the driver resolves these BEFORE the
    /// JIT enters its panic-on-unresolved relocation path (an unused
    /// declaration is not required and stays legal).
    pub required_externs: Vec<RequiredExtern>,
}

/// One extern symbol the emitted code references: its name and the
/// span of its first use (for diagnostics).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequiredExtern {
    /// The symbol name.
    pub name: Box<str>,
    /// The first use's source span, when the MIR carried one.
    pub span: Option<holyc_mir::Span>,
}

/// One declared extern: its name, module identity, and the single
/// signature every call site must agree on.
struct ExternDecl {
    name: Box<str>,
    id: FuncId,
    sig: Signature,
}

/// Lowers one MIR module into a Cranelift module.
///
/// Function declarations, extern declarations, data definitions, and
/// the `$$` patch cells are all produced here; the caller's remaining
/// job is the backend lifecycle (finalize) and the symbol resolver.
///
/// # Errors
///
/// [`CodegenError`] for a target outside the verified set, an extern
/// called with conflicting shapes, an unsupported MIR construct, or an
/// underlying module failure. MIR reaching this point has already
/// passed the verifier, so structural failures are not expected.
pub fn lower_module(
    module: &mir::Module,
    cl: &mut impl Module,
    target: &TargetInfo,
) -> Result<Lowered, CodegenError> {
    // Target gate: the value model platform (no host assumptions —
    // the triple's own facts decide).
    let pointer_width = target.pointer_width();
    if pointer_width != 64 {
        return Err(CodegenError::NonSixtyFourBitTarget(pointer_width));
    }
    if !matches!(*target.arch(), Arch::X86_64 | Arch::AArch64) {
        // The verified backend supports exactly these two ISAs at M3
        // (the capability whitelist is the authority).
        return Err(CodegenError::UnsupportedArch(format!(
            "{:?}",
            target.arch()
        )));
    }

    let config = cl.target_config();
    let ptr_ty = config.pointer_type();
    let call_conv = config.default_call_conv;
    let types = &module.types;
    let mut out = Lowered::default();

    // ---- 1. Function declarations --------------------------------------
    for f in &module.functions {
        let sig = function_signature(f, types, ptr_ty, call_conv);
        let linkage = if f.export {
            Linkage::Export
        } else {
            Linkage::Local
        };
        let id = cl.declare_function(&f.name, linkage, &sig)?;
        out.functions.push(id);
    }

    // ---- 2. Data section -------------------------------------------------
    for g in &module.globals {
        let linkage = if g.export {
            Linkage::Export
        } else {
            Linkage::Local
        };
        let id = cl.declare_data(&g.name, linkage, true, false)?;
        let mut data = DataDescription::new();
        fill_data(&mut data, g, types);
        cl.define_data(id, &data)?;
        out.globals.push(id);
    }

    // ---- 3. Extern declarations ------------------------------------------
    // 3a. The module's bodyless function declarations: every symbol is
    //     declared once from its MIR wire signature — call sites and
    //     function addresses share the identity (the JIT symbol table
    //     resolves the name; a variadic declaration carries the
    //     documented host `(argc, argv)` shape).
    let mut externs: Vec<ExternDecl> = Vec::new();
    for ef in &module.extern_fns {
        let mut sig = Signature::new(call_conv);
        for p in &ef.params {
            sig.params.push(AbiParam::new(cl_type(*p, types, ptr_ty)));
        }
        if !matches!(types.get(ef.ret), MirType::Void) {
            sig.returns
                .push(AbiParam::new(cl_type(ef.ret, types, ptr_ty)));
        }
        let id = cl.declare_function(&ef.name, Linkage::Import, &sig)?;
        externs.push(ExternDecl {
            name: ef.name.clone(),
            id,
            sig,
        });
    }
    // 3b. Call-site-derived externs (fallback for any name missing from
    //     the declaration table; the signature must agree).
    for f in &module.functions {
        for b in &f.blocks {
            for i in &b.instrs {
                let InstrKind::Call {
                    target, args, sret, ..
                } = &i.kind
                else {
                    continue;
                };
                let mir::CallTarget::Extern(name, variadic) = target else {
                    continue;
                };
                let sig =
                    extern_signature(i, args, sret.as_ref(), *variadic, types, ptr_ty, call_conv)?;
                match externs.iter().position(|e| *e.name == **name) {
                    Some(pos) => {
                        if externs[pos].sig != sig {
                            return Err(CodegenError::ExternSignatureMismatch {
                                name: name.to_string(),
                            });
                        }
                    }
                    None => {
                        let id = cl.declare_function(name, Linkage::Import, &sig)?;
                        externs.push(ExternDecl {
                            name: name.clone(),
                            id,
                            sig,
                        });
                    }
                }
            }
        }
    }

    // ---- 4. `$$` patch cells (one per occurrence, deterministic order:
    //         functions, then blocks, then instructions — the encoder
    //         consumes the same order) --------------------------------------
    let mut cell_queue: Vec<DataId> = Vec::new();
    let mut cell_ranges: Vec<Vec<DataId>> = Vec::new();
    for (fi, f) in module.functions.iter().enumerate() {
        let cell_start = cell_queue.len();
        let count = f
            .blocks
            .iter()
            .flat_map(|b| b.instrs.iter())
            .filter(|i| matches!(i.kind, InstrKind::PatchPoint))
            .count();
        for _ in 0..count {
            let name = format!(".patch${}", out.patch_points.len());
            let cell = cl.declare_data(&name, Linkage::Local, true, false)?;
            let mut data = DataDescription::new();
            data.define(vec![0u8; 8].into_boxed_slice());
            // The relocation target: the enclosing function's final
            // address (the M0-verified `write_function_addr` mechanism,
            // V10; the backend resolves it at finalize).
            let fref =
                data.import_function(ModuleRelocTarget::FunctionOffset(out.functions[fi], 0));
            data.write_function_addr(0, fref);
            cl.define_data(cell, &data)?;
            out.patch_points.push(PatchPoint { cell });
            cell_queue.push(cell);
        }
        cell_ranges.push(cell_queue[cell_start..].to_vec());
        let _ = fi;
    }

    // ---- 5. Function bodies ------------------------------------------------
    // The referenced-extern record (filled by the encoders below; the
    // driver pre-resolves these before the JIT's relocation path).
    let mut required_externs: Vec<RequiredExtern> = Vec::new();
    for (fi, f) in module.functions.iter().enumerate() {
        let mut ctx = cl.make_context();
        // The function's own wire signature (the declaration's shape).
        ctx.func.signature = function_signature(f, types, ptr_ty, call_conv);
        let cg = FnCoder {
            module,
            config,
            values: vec![None; f.vregs.len()],
            slots: Vec::new(),
            blocks: vec![None; f.blocks.len()],
            externs: &externs,
            globals: &out.globals,
            declared: &out.functions,
            param_count: f.params.len(),
            cells: cell_ranges[fi].clone().into_iter().peekable(),
            required: &mut required_externs,
        };
        {
            let mut fb_ctx = FunctionBuilderContext::new();
            let fb = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
            cg.encode(fb, f)?;
        }
        // Per-function verification: a breach names the function (the
        // module-level error text does not) — a lowering bug must be
        // diagnosable, never anonymous.
        if let Err(e) = ctx.verify(cl.isa()) {
            return Err(CodegenError::Module(format!("function '{}': {e}", f.name)));
        }
        cl.define_function(out.functions[fi], &mut ctx)?;
    }
    out.required_externs = required_externs;

    Ok(out)
}

/// The wire signature of one MIR function (the declaration's shape:
/// exactly the MIR parameter list — sret pointers and hidden variadic
/// vectors are already ordinary parameters — plus the word return).
fn function_signature(
    f: &mir::MirFunction,
    types: &TypeCtx,
    ptr_ty: Type,
    cc: CallConv,
) -> Signature {
    let mut sig = Signature::new(cc);
    for p in &f.params {
        sig.params.push(AbiParam::new(cl_type(p.ty, types, ptr_ty)));
    }
    if !matches!(types.get(f.ret), MirType::Void) {
        sig.returns
            .push(AbiParam::new(cl_type(f.ret, types, ptr_ty)));
    }
    sig
}

/// The signature a call site imposes on an extern symbol.
///
/// Variadic externs use the uniform host shape `(i64 argc, ptr argv)`:
/// the vector carries every argument, so all variadic call sites of
/// one symbol agree by construction. A variadic call with an sret
/// result has no host representation at M3 — a controlled error.
fn extern_signature(
    instr: &Instr,
    args: &[(mir::Value, TyId)],
    sret: Option<&mir::Value>,
    variadic: bool,
    types: &TypeCtx,
    ptr_ty: Type,
    cc: CallConv,
) -> Result<Signature, CodegenError> {
    let mut sig = Signature::new(cc);
    if variadic && sret.is_some() {
        return Err(CodegenError::Unsupported(
            "variadic call returning a > 8-byte class (no host representation at M3)",
        ));
    }
    // The wire is uniform: declared positions (including the hidden
    // variadic pair's wire entries, which arrive in `args`), then the
    // sret pointer when present.
    if sret.is_some() {
        sig.params.push(AbiParam::new(ptr_ty));
    }
    for (_, t) in args {
        sig.params.push(AbiParam::new(cl_type(*t, types, ptr_ty)));
    }
    if let Some((_, t)) = instr.results.first()
        && !matches!(types.get(*t), MirType::Void)
    {
        sig.returns.push(AbiParam::new(cl_type(*t, types, ptr_ty)));
    }
    Ok(sig)
}

/// The Cranelift type of a MIR type on the wire.
///
/// Integers are words (`i64`) at every declared width — the documented
/// value model platform; narrowness is a storage (memory) fact handled
/// by the extending/truncating load/store forms. Aggregates are
/// address-only and ride as pointers.
fn cl_type(ty: TyId, types: &TypeCtx, ptr_ty: Type) -> Type {
    match types.get(ty) {
        MirType::Void => I64,
        MirType::Int { .. } => I64,
        MirType::F64 => F64,
        MirType::Ptr(_) | MirType::Array { .. } | MirType::Struct(_) | MirType::FunPtr => ptr_ty,
    }
}

/// The serialization width (1..=8 bytes) of one constant stored at a
/// global's **declared** width: an array's elements serialize at the
/// element's width; a scalar at its own (the truncate-on-store rule —
/// the M3 audit's F-08 wrote every word at the full 8 bytes).
fn init_width(types: &TypeCtx, ty: TyId) -> usize {
    match types.get(ty) {
        // The *leaf* element's width: a nested array serializes one
        // word per innermost element (an array of `U8[2]` stores
        // single bytes, never the row's size).
        MirType::Array { elem, .. } => init_width(types, *elem),
        MirType::Int { bits, .. } => usize::from(*bits / 8).clamp(1, 8),
        MirType::F64 => 8,
        _ => 8,
    }
}

/// The low `width` bytes of a word, little-endian (truncation).
fn trunc_le<const N: usize>(bytes: &[u8; N], width: usize) -> Vec<u8> {
    bytes[..width.min(N)].to_vec()
}

/// Fills a data description from a MIR global's initializer image.
fn fill_data(data: &mut DataDescription, g: &mir::Global, types: &TypeCtx) {
    match &g.init {
        mir::GlobalInit::Bytes(b) => {
            data.define(b.clone().into_boxed_slice());
        }
        mir::GlobalInit::Zero => {
            let size = usize::try_from(types.size_of(g.ty).unwrap_or(0)).unwrap_or(0);
            data.define_zeroinit(size);
        }
        mir::GlobalInit::Int(i) => {
            // The scalar's declared width truncates the word (the
            // truncate-on-store rule holds in storage, too).
            let w = init_width(types, g.ty);
            data.define(trunc_le(&i.to_le_bytes(), w).into_boxed_slice());
        }
        mir::GlobalInit::Float(f) => {
            let w = init_width(types, g.ty);
            data.define(trunc_le(&f.to_le_bytes(), w).into_boxed_slice());
        }
        mir::GlobalInit::Words(w) => {
            // Each element serializes at the element's declared width
            // (an array of `U8`/`I16`/… stores one word per element —
            // never eight bytes per element).
            let ew = init_width(types, g.ty);
            let mut v = Vec::with_capacity(w.len() * ew);
            for c in w {
                match c {
                    mir::Const::Int(i) => v.extend_from_slice(&trunc_le(&i.to_le_bytes(), ew)),
                    mir::Const::Float(f) => {
                        v.extend_from_slice(&trunc_le(&f.to_le_bytes(), ew.max(8)))
                    }
                }
            }
            data.define(v.into_boxed_slice());
        }
    }
}

// ---------------------------------------------------------------------------
// The per-function encoder
// ---------------------------------------------------------------------------

/// One function's lowering state: the value mapping (MIR vreg →
/// Cranelift value), the frame slots, and the block mapping.
struct FnCoder<'a> {
    module: &'a mir::Module,
    config: cranelift_codegen::isa::TargetFrontendConfig,
    /// MIR vreg → Cranelift value (set exactly once — single assignment).
    values: Vec<Option<cranelift_codegen::ir::Value>>,
    /// Frame slots: parameters first (wire order), then locals.
    slots: Vec<cranelift_codegen::ir::StackSlot>,
    /// MIR block → Cranelift block.
    blocks: Vec<Option<cranelift_codegen::ir::Block>>,
    /// The declared externs (name → identity + signature).
    externs: &'a [ExternDecl],
    /// The MIR globals' data declarations (index-aligned).
    globals: &'a [DataId],
    /// The MIR functions' declarations (index-aligned with
    /// `module.functions`).
    declared: &'a [FuncId],
    /// The parameter count of the function being encoded (the slot
    /// layout is parameters first, then locals).
    param_count: usize,
    /// The pre-created `$$` cells, consumed in emission order.
    cells: std::iter::Peekable<std::vec::IntoIter<DataId>>,
    /// The module's referenced-extern record (shared across functions;
    /// first use wins).
    required: &'a mut Vec<RequiredExtern>,
}

impl RequiredExtern {
    /// Records `name`'s first use at `span` (idempotent per name).
    fn record(required: &mut Vec<RequiredExtern>, name: &str, span: holyc_mir::Span) {
        if !required.iter().any(|r| *r.name == *name) {
            required.push(RequiredExtern {
                name: name.into(),
                span: Some(span),
            });
        }
    }
}

impl<'a> FnCoder<'a> {
    /// Encodes the whole MIR function into the builder (taking it by
    /// value: `finalize` consumes the builder).
    fn encode(mut self, fb: FunctionBuilder<'_>, f: &mir::MirFunction) -> Result<(), CodegenError> {
        // Owned binding: `finalize` consumes the builder at the end.
        let mut fb = fb;
        // One Cranelift block per MIR block, in MIR order.
        let mut blks = Vec::with_capacity(f.blocks.len());
        for _ in f.blocks.iter() {
            blks.push(Some(fb.create_block()));
        }
        self.blocks = blks;
        // Frame slots: one per parameter and one per local (the
        // deterministic storage model: declared storage, address-taken
        // lvalues; aggregates get their published size).
        let types = &self.module.types;
        let slot_size =
            |ty: TyId| -> u32 { u32::try_from(types.size_of(ty).unwrap_or(8).max(8)).unwrap_or(8) };
        for p in &f.params {
            let slot = fb.create_sized_stack_slot(StackSlotData::new(
                StackSlotKind::ExplicitSlot,
                slot_size(p.ty),
                0,
            ));
            self.slots.push(slot);
        }
        for l in &f.locals {
            let slot = fb.create_sized_stack_slot(StackSlotData::new(
                StackSlotKind::ExplicitSlot,
                slot_size(l.ty),
                0,
            ));
            self.slots.push(slot);
        }

        // Entry: bind the wire parameters (vregs 0..params.len() are
        // the parameters, in wire order) and seed their storage.
        let entry = self.block(f.entry.index() as usize);
        fb.switch_to_block(entry);
        fb.append_block_params_for_function_params(entry);
        let params = fb.block_params(entry).to_vec();
        for (i, p) in params.iter().enumerate() {
            self.values[i] = Some(*p);
        }
        for (i, p) in params.iter().enumerate() {
            let addr = fb
                .ins()
                .stack_addr(self.config.pointer_type(), self.slots[i], 0i32);
            fb.ins().store(mflags(), *p, addr, 0i32);
        }

        // Body. The entry block is already current (the prologue
        // emitted into it without a terminator) — re-switching into an
        // unfilled block is a builder violation, so it is skipped.
        let entry_idx = f.entry.index() as usize;
        for (bi, block) in f.blocks.iter().enumerate() {
            if bi != entry_idx {
                let blk = self.block(bi);
                fb.switch_to_block(blk);
            }
            for instr in &block.instrs {
                self.encode_instr(&mut fb, instr)?;
            }
            self.encode_term(&mut fb, &block.term)?;
        }
        // Seal and finalize.
        fb.seal_all_blocks();
        fb.finalize(self.config);
        Ok(())
    }

    /// The Cranelift block of a MIR block index.
    fn block(&self, bi: usize) -> cranelift_codegen::ir::Block {
        self.blocks[bi].expect("block created before use")
    }

    /// A `Value`: constants materialize in the current block.
    fn value(
        &mut self,
        fb: &mut FunctionBuilder<'_>,
        v: mir::Value,
    ) -> Result<cranelift_codegen::ir::Value, CodegenError> {
        match v {
            mir::Value::Const(mir::Const::Int(i)) => Ok(fb.ins().iconst(I64, i)),
            mir::Value::Const(mir::Const::Float(x)) => Ok(fb.ins().f64const(x)),
            mir::Value::Reg(r) => self.values.get(r.index() as usize).and_then(|p| *p).ok_or(
                CodegenError::Unsupported("use of an undefined register (verifier breach)"),
            ),
        }
    }

    /// Records an instruction's result value against its register.
    fn define(&mut self, instr: &Instr, v: cranelift_codegen::ir::Value) {
        if let Some((reg, _)) = instr.results.first() {
            self.values[reg.index() as usize] = Some(v);
        }
    }

    /// Reinterprets a value's bits as another same-or-different-width
    /// type (the memory-semantics bitcast; used only for pointer ↔
    /// integer crossings — pointer arithmetic never stays in the
    /// pointer domain for subtraction, keeping the lowering
    /// backend-portable by construction).
    fn bitcast(
        &mut self,
        fb: &mut FunctionBuilder<'_>,
        to: Type,
        v: cranelift_codegen::ir::Value,
    ) -> cranelift_codegen::ir::Value {
        fb.ins().bitcast(to, mflags(), v)
    }

    /// A load in the declared storage type: integers extend per
    /// signedness (the extend-on-load rule), floats and pointers move
    /// the word, small classes (≤ 8 bytes, published layout) move the
    /// word bits.
    fn load(
        &mut self,
        fb: &mut FunctionBuilder<'_>,
        p: cranelift_codegen::ir::Value,
        ty: TyId,
    ) -> cranelift_codegen::ir::Value {
        match self.module.types.get(ty) {
            MirType::Int { bits, signed } => match *bits {
                8 if *signed => fb.ins().sload8(I64, mflags(), p, 0i32),
                8 => fb.ins().uload8(I64, mflags(), p, 0i32),
                16 if *signed => fb.ins().sload16(I64, mflags(), p, 0i32),
                16 => fb.ins().uload16(I64, mflags(), p, 0i32),
                32 if *signed => fb.ins().sload32(mflags(), p, 0i32),
                32 => fb.ins().uload32(mflags(), p, 0i32),
                _ => fb.ins().load(I64, mflags(), p, 0i32),
            },
            MirType::F64 => fb.ins().load(F64, mflags(), p, 0i32),
            // Pointers, function pointers, and small-class words.
            _ => fb.ins().load(self.config.pointer_type(), mflags(), p, 0i32),
        }
    }

    /// A store in the declared storage type: integers truncate to the
    /// declared width (the truncate-on-store rule), floats and small
    /// classes move the word.
    fn store(
        &mut self,
        fb: &mut FunctionBuilder<'_>,
        v: cranelift_codegen::ir::Value,
        p: cranelift_codegen::ir::Value,
        ty: TyId,
    ) {
        match self.module.types.get(ty) {
            MirType::Int { bits, .. } => match *bits {
                8 => {
                    fb.ins().istore8(mflags(), v, p, 0i32);
                }
                16 => {
                    fb.ins().istore16(mflags(), v, p, 0i32);
                }
                32 => {
                    fb.ins().istore32(mflags(), v, p, 0i32);
                }
                _ => {
                    fb.ins().store(mflags(), v, p, 0i32);
                }
            },
            MirType::F64 => {
                fb.ins().store(mflags(), v, p, 0i32);
            }
            _ => {
                fb.ins().store(mflags(), v, p, 0i32);
            }
        }
    }

    fn encode_instr(
        &mut self,
        fb: &mut FunctionBuilder<'_>,
        instr: &Instr,
    ) -> Result<(), CodegenError> {
        let ptr_ty = self.config.pointer_type();
        match &instr.kind {
            InstrKind::IntBin {
                op,
                signed,
                lhs,
                rhs,
            } => {
                let l = self.value(fb, *lhs)?;
                let r = self.value(fb, *rhs)?;
                let v = match op {
                    IntBinOp::Add => fb.ins().iadd(l, r),
                    IntBinOp::Sub => fb.ins().isub(l, r),
                    IntBinOp::Mul => fb.ins().imul(l, r),
                    // Division by zero traps on both verified ISAs —
                    // the documented runtime-trap semantics.
                    IntBinOp::Div if *signed => fb.ins().sdiv(l, r),
                    IntBinOp::Div => fb.ins().udiv(l, r),
                    IntBinOp::Rem if *signed => fb.ins().srem(l, r),
                    IntBinOp::Rem => fb.ins().urem(l, r),
                    IntBinOp::And => fb.ins().band(l, r),
                    IntBinOp::Or => fb.ins().bor(l, r),
                    IntBinOp::Xor => fb.ins().bxor(l, r),
                    // Shift counts mask mod 64 on both verified ISAs —
                    // the documented machine fact.
                    IntBinOp::Shl => fb.ins().ishl(l, r),
                    IntBinOp::Shr if *signed => fb.ins().sshr(l, r),
                    IntBinOp::Shr => fb.ins().ushr(l, r),
                };
                self.define(instr, v);
            }
            InstrKind::FloatBin { op, lhs, rhs } => {
                let l = self.value(fb, *lhs)?;
                let r = self.value(fb, *rhs)?;
                let v = match op {
                    FloatBinOp::Add => fb.ins().fadd(l, r),
                    FloatBinOp::Sub => fb.ins().fsub(l, r),
                    FloatBinOp::Mul => fb.ins().fmul(l, r),
                    FloatBinOp::Div => fb.ins().fdiv(l, r),
                    // The lowering routes float power through the
                    // `__holyc_pow` host call; a bare node reaching
                    // here would be a lowering breach.
                    FloatBinOp::Pow => {
                        return Err(CodegenError::Unsupported(
                            "FloatBin::Pow (the lowering emits a host pow call)",
                        ));
                    }
                };
                self.define(instr, v);
            }
            InstrKind::PtrBin { op, ptr, off } => {
                let p = self.value(fb, *ptr)?;
                let o = self.value(fb, *off)?;
                // `ptr + n` is native pointer arithmetic; `ptr - n`
                // routes through the integer domain (isub), never
                // pointer-minus-pointer.
                let v = match op {
                    PtrBinOp::Add => fb.ins().iadd(p, o),
                    PtrBinOp::Sub => {
                        let pi = self.bitcast(fb, I64, p);
                        let res = fb.ins().isub(pi, o);
                        self.bitcast(fb, ptr_ty, res)
                    }
                };
                self.define(instr, v);
            }
            InstrKind::PtrDiff {
                lhs,
                rhs,
                elem_size,
            } => {
                let l = self.value(fb, *lhs)?;
                let r = self.value(fb, *rhs)?;
                // Byte displacement in the integer domain, then the
                // element count (a semantic fact computed by the
                // lowering).
                let li = self.bitcast(fb, I64, l);
                let ri = self.bitcast(fb, I64, r);
                let bytes = fb.ins().isub(li, ri);
                let n = if *elem_size > 1 && (*elem_size & (*elem_size - 1)) == 0 {
                    let shift = elem_size.trailing_zeros();
                    let sh = fb.ins().iconst(I64, i64::from(shift));
                    fb.ins().sshr(bytes, sh)
                } else if *elem_size != 0 {
                    let es = fb.ins().iconst(I64, *elem_size);
                    fb.ins().sdiv(bytes, es)
                } else {
                    bytes
                };
                self.define(instr, n);
            }
            InstrKind::Cmp { op, kind, lhs, rhs } => {
                let l = self.value(fb, *lhs)?;
                let r = self.value(fb, *rhs)?;
                let b = match (kind, op) {
                    (CmpKind::Float, CmpOp::Eq) => fb.ins().fcmp(FloatCC::Equal, l, r),
                    (CmpKind::Float, CmpOp::Ne) => fb.ins().fcmp(FloatCC::NotEqual, l, r),
                    (CmpKind::Float, CmpOp::Lt) => fb.ins().fcmp(FloatCC::LessThan, l, r),
                    (CmpKind::Float, CmpOp::Le) => fb.ins().fcmp(FloatCC::LessThanOrEqual, l, r),
                    (CmpKind::Float, CmpOp::Gt) => fb.ins().fcmp(FloatCC::GreaterThan, l, r),
                    (CmpKind::Float, CmpOp::Ge) => fb.ins().fcmp(FloatCC::GreaterThanOrEqual, l, r),
                    (k, o) => {
                        let signed = match k {
                            CmpKind::Int { signed } => *signed,
                            CmpKind::Float => {
                                return Err(CodegenError::Unsupported(
                                    "integer comparison with a float operand domain",
                                ));
                            }
                            CmpKind::Ptr => true,
                        };
                        let cc = match o {
                            CmpOp::Eq => IntCC::Equal,
                            CmpOp::Ne => IntCC::NotEqual,
                            CmpOp::Lt if signed => IntCC::SignedLessThan,
                            CmpOp::Lt => IntCC::UnsignedLessThan,
                            CmpOp::Le if signed => IntCC::SignedLessThanOrEqual,
                            CmpOp::Le => IntCC::UnsignedLessThanOrEqual,
                            CmpOp::Gt if signed => IntCC::SignedGreaterThan,
                            CmpOp::Gt => IntCC::UnsignedGreaterThan,
                            CmpOp::Ge if signed => IntCC::SignedGreaterThanOrEqual,
                            CmpOp::Ge => IntCC::UnsignedGreaterThanOrEqual,
                        };
                        fb.ins().icmp(cc, l, r)
                    }
                };
                // The comparison result word: 1 / 0 (extend the
                // boolean lane into the word domain).
                let v = fb.ins().uextend(I64, b);
                self.define(instr, v);
            }
            InstrKind::Conv { op, val } => {
                let v = self.value(fb, *val)?;
                let out_ty = instr.results.first().map(|(_, t)| *t);
                let cv = self.convert(fb, *op, v, out_ty)?;
                self.define(instr, cv);
            }
            InstrKind::Load { ptr, ty } => {
                let p = self.value(fb, *ptr)?;
                let v = self.load(fb, p, *ty);
                self.define(instr, v);
            }
            InstrKind::Store { ptr, val, ty } => {
                let p = self.value(fb, *ptr)?;
                let v = self.value(fb, *val)?;
                self.store(fb, v, p, *ty);
            }
            InstrKind::MemCpy { dst, src, size } => {
                let d = self.value(fb, *dst)?;
                let s = self.value(fb, *src)?;
                let n = fb.ins().iconst(ptr_ty, *size);
                fb.call_memcpy(self.config, d, s, n);
            }
            InstrKind::StorageAddr { slot } => {
                // Slot layout: parameters first (wire order), then
                // locals.
                let s = match slot {
                    StorageSlot::Param(pos) => *pos as usize,
                    StorageSlot::Local(idx) => self.param_count + *idx as usize,
                };
                let slot = self
                    .slots
                    .get(s)
                    .copied()
                    .ok_or(CodegenError::Unsupported("unknown storage slot"))?;
                let v = fb.ins().stack_addr(ptr_ty, slot, 0i32);
                self.define(instr, v);
            }
            InstrKind::GlobalAddr { index } => {
                let id = *self
                    .globals
                    .get(*index)
                    .ok_or(CodegenError::Unsupported("unknown global index"))?;
                let gv = self.declare_data_identity(fb, id, true);
                let v = fb.ins().symbol_value(ptr_ty, gv);
                self.define(instr, v);
            }
            InstrKind::FuncAddr { target } => {
                // A function address: a module identity resolves
                // through the declared function; an external symbol
                // resolves through its declared identity (the embedder's
                // symbol table resolves the name at link time — a
                // function address is never a fabricated null).
                let (id, sig, colocated) = match target {
                    mir::CallTarget::Local(id) => {
                        let idx = id.index() as usize;
                        let fid = *self
                            .declared
                            .get(idx)
                            .ok_or(CodegenError::Unsupported("unknown function index"))?;
                        let f = &self.module.functions[idx];
                        let sig = function_signature(
                            f,
                            &self.module.types,
                            ptr_ty,
                            self.config.default_call_conv,
                        );
                        (fid, sig, f.export)
                    }
                    mir::CallTarget::Extern(name, _) => {
                        let e = self.externs.iter().find(|e| *e.name == **name).ok_or(
                            CodegenError::Unsupported("function address of an undeclared extern"),
                        )?;
                        RequiredExtern::record(self.required, name, instr.span);
                        (e.id, e.sig.clone(), false)
                    }
                };
                let fref = self.declare_func_identity(fb, id, &sig, colocated);
                let v = fb.ins().func_addr(ptr_ty, fref);
                self.define(instr, v);
            }
            InstrKind::PatchPoint => {
                let cell = self.cells.next().ok_or(CodegenError::Unsupported(
                    "patch cell consumed out of order (count mismatch)",
                ))?;
                let gv = self.declare_data_identity(fb, cell, false);
                let ptr = fb.ins().symbol_value(ptr_ty, gv);
                let v = fb.ins().load(I64, mflags(), ptr, 0i32);
                self.define(instr, v);
            }
            InstrKind::Call { target, args, sret } => {
                self.encode_call(fb, instr, target, args, sret.as_ref())?;
            }
            InstrKind::IndirectCall { fp, args, sret } => {
                self.encode_indirect(fb, instr, *fp, args, sret.as_ref())?;
            }
            InstrKind::FlagOp { op, arg } => {
                // Capability gate (D10): the fusion-island machinery is
                // M7; the builtin is diagnosed, never faked.
                let name = match op {
                    FlagOp::Carry => "Carry",
                    FlagOp::GetRFlags => "GetRFlags",
                    FlagOp::SetRFlags => "SetRFlags",
                    FlagOp::GetRBP => "GetRBP",
                };
                if let Some(a) = arg {
                    let _ = self.value(fb, *a)?;
                }
                return Err(CodegenError::FlagBuiltinUnsupported(name));
            }
        }
        Ok(())
    }

    /// Mints a `GlobalValue` for a declared data identity (namespace 1,
    /// the module's data namespace — the same construction
    /// `cranelift-module::declare_data_in_func` performs).
    fn declare_data_identity(
        &mut self,
        fb: &mut FunctionBuilder<'_>,
        id: DataId,
        colocated: bool,
    ) -> cranelift_codegen::ir::GlobalValue {
        let uref = fb.func.declare_imported_user_function(UserExternalName {
            namespace: 1,
            index: id.as_u32(),
        });
        fb.func.create_global_value(GlobalValueData::Symbol {
            name: cranelift_codegen::ir::ExternalName::user(uref),
            offset: Imm64::new(0),
            colocated,
            tls: false,
        })
    }

    /// Mints a `FuncRef` for a declared function identity (namespace 0,
    /// the module's function namespace — the same construction
    /// `cranelift-module::declare_func_in_func` performs).
    fn declare_func_identity(
        &mut self,
        fb: &mut FunctionBuilder<'_>,
        id: FuncId,
        sig: &Signature,
        colocated: bool,
    ) -> cranelift_codegen::ir::FuncRef {
        let sig_ref = fb.import_signature(sig.clone());
        let uref = fb.func.declare_imported_user_function(UserExternalName {
            namespace: 0,
            index: id.as_u32(),
        });
        fb.func.import_function(ExtFuncData {
            name: cranelift_codegen::ir::ExternalName::user(uref),
            signature: sig_ref,
            colocated,
            patchable: false,
        })
    }

    fn encode_call(
        &mut self,
        fb: &mut FunctionBuilder<'_>,
        instr: &Instr,
        target: &mir::CallTarget,
        args: &[(mir::Value, TyId)],
        sret: Option<&mir::Value>,
    ) -> Result<(), CodegenError> {
        if let mir::CallTarget::Extern(name, _) = target {
            RequiredExtern::record(self.required, name, instr.span);
        }
        // The wire arguments in call order: the declared positions,
        // then (for a variadic callee) the hidden (argc, argv) pair —
        // one uniform shape for every target, so a symbol's address is
        // callable through a pointer exactly as directly (the M3
        // audit's F-02/F-04 wire convention).
        let mut cv_args: Vec<cranelift_codegen::ir::Value> = Vec::with_capacity(args.len() + 1);
        if let Some(s) = sret {
            cv_args.push(self.value(fb, *s)?);
        }
        for (a, _) in args {
            cv_args.push(self.value(fb, *a)?);
        }

        // The callee identity and its single signature.
        let (fref, ret_word) = match target {
            mir::CallTarget::Local(id) => {
                let idx = id.index() as usize;
                let callee = &self.module.functions[idx];
                let sig = function_signature(
                    callee,
                    &self.module.types,
                    self.config.pointer_type(),
                    self.config.default_call_conv,
                );
                let ret = !matches!(self.module.types.get(callee.ret), MirType::Void);
                (
                    self.declare_func_identity(fb, self.declared[idx], &sig, callee.export),
                    ret,
                )
            }
            mir::CallTarget::Extern(name, _variadic) => {
                let e = self
                    .externs
                    .iter()
                    .find(|e| *e.name == **name)
                    .ok_or(CodegenError::Unsupported("undeclared extern call target"))?;
                let ret = !e.sig.returns.is_empty();
                (self.declare_func_identity(fb, e.id, &e.sig, false), ret)
            }
        };
        let call = fb.ins().call(fref, &cv_args);
        if ret_word {
            let out = fb.func.dfg.inst_results(call)[0];
            self.define(instr, out);
        }
        Ok(())
    }

    fn encode_indirect(
        &mut self,
        fb: &mut FunctionBuilder<'_>,
        instr: &Instr,
        fp: mir::Value,
        args: &[(mir::Value, TyId)],
        sret: Option<&mir::Value>,
    ) -> Result<(), CodegenError> {
        let ptr_ty = self.config.pointer_type();
        let callee = self.value(fb, fp)?;
        // The signature materializes from the call site's recorded wire
        // types (the MIR carries them per argument).
        let mut sig = Signature::new(self.config.default_call_conv);
        if let Some(s) = sret {
            let _ = s;
            sig.params.push(AbiParam::new(ptr_ty));
        }
        for (_, t) in args {
            sig.params
                .push(AbiParam::new(cl_type(*t, &self.module.types, ptr_ty)));
        }
        let res_ty = instr.results.first().map(|(_, t)| *t);
        if let Some(t) = res_ty
            && !matches!(self.module.types.get(t), MirType::Void)
        {
            sig.returns
                .push(AbiParam::new(cl_type(t, &self.module.types, ptr_ty)));
        }
        let sig_ref = fb.import_signature(sig);
        let mut cv_args: Vec<cranelift_codegen::ir::Value> = Vec::with_capacity(args.len() + 1);
        if let Some(s) = sret {
            cv_args.push(self.value(fb, *s)?);
        }
        for (a, _) in args {
            cv_args.push(self.value(fb, *a)?);
        }
        let call = fb.ins().call_indirect(sig_ref, callee, &cv_args);
        if res_ty.is_some_and(|t| !matches!(self.module.types.get(t), MirType::Void)) {
            let out = fb.func.dfg.inst_results(call)[0];
            self.define(instr, out);
        }
        Ok(())
    }

    /// Conversion between value domains (the closed set of
    /// [`ConvOp`]): width changes are bit-level word operations; the
    /// float crossings are the native conversions.
    ///
    /// `out_ty` is the result register's declared type — it decides
    /// the destination representation of a bit-level reinterpretation
    /// (`Bitcast`): the operand's bits ride into the declared domain.
    fn convert(
        &mut self,
        fb: &mut FunctionBuilder<'_>,
        op: ConvOp,
        v: cranelift_codegen::ir::Value,
        out_ty: Option<TyId>,
    ) -> Result<cranelift_codegen::ir::Value, CodegenError> {
        let cv = match op {
            ConvOp::Trunc { bits } => {
                // Keep the low `bits`, clear the rest (the shift
                // identity; every integer register is a word).
                if bits >= 64 {
                    v
                } else if bits == 0 {
                    fb.ins().iconst(I64, 0)
                } else {
                    let shift = i64::from(64 - bits);
                    let sh = fb.ins().iconst(I64, shift);
                    let s = fb.ins().ishl(v, sh);
                    fb.ins().ushr(s, sh)
                }
            }
            ConvOp::SExt { bits } => {
                // Sign-fill from bit `bits - 1` (the word already holds
                // the source bits).
                if bits == 0 || bits >= 64 {
                    v
                } else {
                    let shift = i64::from(64 - bits);
                    let sh = fb.ins().iconst(I64, shift);
                    let s = fb.ins().ishl(v, sh);
                    fb.ins().sshr(s, sh)
                }
            }
            ConvOp::ZExt { bits } => {
                if bits >= 64 {
                    v
                } else if bits == 0 {
                    fb.ins().iconst(I64, 0)
                } else {
                    let mask = i64::try_from((1u64 << bits) - 1).unwrap_or(i64::MAX);
                    fb.ins().band_imm_u(v, mask)
                }
            }
            ConvOp::Bitcast => {
                // The declared destination domain: f64 ↔ i64 /
                // pointer ↔ integer crossings reinterpret the bits.
                let to = out_ty
                    .map(|t| cl_type(t, &self.module.types, self.config.pointer_type()))
                    .unwrap_or(I64);
                fb.ins().bitcast(to, mflags(), v)
            }
            ConvOp::FToS | ConvOp::FToU => {
                // The x86-compatible trap-free conversion: an
                // out-of-range (or NaN) input yields the **indefinite**
                // value `INT64_MIN` instead of a machine trap — the
                // reference's `cvttsd2si` semantics, reproduced
                // identically on both verified ISAs (the M3 audit's
                // F-20). Unsigned targets share the lane: the word model
                // carries the same 64 bits `cvttsd2si` produces.
                let neg_2p63 = fb.ins().f64const(-9.223372036854776e18);
                let pos_2p63 = fb.ins().f64const(9.223372036854776e18);
                let ge = fb.ins().fcmp(FloatCC::GreaterThanOrEqual, v, neg_2p63);
                let lt = fb.ins().fcmp(FloatCC::LessThan, v, pos_2p63);
                let in_range = fb.ins().band(ge, lt);
                let minval = fb.ins().iconst(I64, i64::MIN);
                let merge = fb.create_block();
                let phi = fb.append_block_param(merge, I64);
                let in_b = fb.create_block();
                let out_b = fb.create_block();
                fb.ins().brif(in_range, in_b, &[], out_b, &[]);
                fb.switch_to_block(in_b);
                let cvt = fb.ins().fcvt_to_sint(I64, v);
                fb.ins().jump(merge, &[BlockArg::from(cvt)]);
                fb.switch_to_block(out_b);
                fb.ins().jump(merge, &[BlockArg::from(minval)]);
                fb.switch_to_block(merge);
                phi
            }
            ConvOp::STof => fb.ins().fcvt_from_sint(F64, v),
            ConvOp::UTof => fb.ins().fcvt_from_uint(F64, v),
        };
        Ok(cv)
    }

    fn encode_term(
        &mut self,
        fb: &mut FunctionBuilder<'_>,
        term: &Term,
    ) -> Result<(), CodegenError> {
        match term {
            Term::Jump(t) => {
                let dest = self.block(t.index() as usize);
                fb.ins().jump(dest, &[]);
            }
            Term::Branch { cond, then, els } => {
                let c = self.value(fb, *cond)?;
                let zero = fb.ins().iconst(I64, 0);
                let ne = fb.ins().icmp(IntCC::NotEqual, c, zero);
                let tb = self.block(then.index() as usize);
                let eb = self.block(els.index() as usize);
                fb.ins().brif(ne, tb, &[], eb, &[]);
            }
            Term::Return { val } => match val {
                Some(v) => {
                    let cv = self.value(fb, *v)?;
                    fb.ins().return_(&[cv]);
                }
                None => {
                    fb.ins().return_(&[]);
                }
            },
            Term::Switch {
                val,
                cases,
                default,
                next,
            } => {
                // The interval if-chain: the first inclusive `(lo, hi)`
                // range containing the value wins; no match takes the
                // default, or — with no default — resumes after the
                // switch (the documented no-match semantics; the
                // reference pre-fills its jump table with the resume
                // label).
                let v = self.value(fb, *val)?;
                for &(lo, hi, block) in cases.iter() {
                    let lo_v = fb.ins().iconst(I64, lo);
                    let hi_v = fb.ins().iconst(I64, hi);
                    let ge = fb.ins().icmp(IntCC::SignedGreaterThanOrEqual, v, lo_v);
                    let le = fb.ins().icmp(IntCC::SignedLessThanOrEqual, v, hi_v);
                    let within = fb.ins().band(ge, le);
                    let target = self.block(block.index() as usize);
                    let cont = fb.create_block();
                    fb.ins().brif(within, target, &[], cont, &[]);
                    fb.switch_to_block(cont);
                }
                let resume = match default {
                    Some(d) => *d,
                    None => *next,
                };
                let rb = self.block(resume.index() as usize);
                fb.ins().jump(rb, &[]);
            }
        }
        Ok(())
    }
}
