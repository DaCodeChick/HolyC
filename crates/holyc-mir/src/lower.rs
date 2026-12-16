// SPDX-License-Identifier: AGPL-3.0-only
//! AST + semantic-analysis → MIR lowering.
//!
//! # One semantic analyzer
//!
//! The lowering consumes the analysis's resolved tables — expression
//! identities, value categories, conversions, call targets, member
//! identities, deferred obligations — and **never** re-resolves names,
//! re-derives types, or re-walks declarations (architecture §11: the
//! frontend is the sole resolver). Every decision traces to a recorded
//! semantic fact or a documented language rule.
//!
//! # Value model in lowering
//!
//! Evaluation is 64-bit: every expression evaluates to a word (integer,
//! `f64`, or pointer). Narrow storage exists only in storage position:
//! [`InstrKind::Load`] extends per the declared type's signedness and
//! [`InstrKind::Store`] truncates to the declared width — the
//! deterministic truncate-on-store / extend-on-load model
//! (architecture §5.5). Every implicit conversion is an explicit
//! [`InstrKind::Conv`]; nothing converts implicitly downstream.
//!
//! # Evaluation order (HC-EXP-16a)
//!
//! Operands evaluate **left to right, always both**. The language's
//! `&&`, `||`, and `^^` are **non-short-circuit**: both operand
//! evaluations are emitted unconditionally before the combination —
//! there is no branch shortcut anywhere in this file.
//!
//! # ABI materialization (architecture §8.1, M0 decisions)
//!
//! - Class values ≤ 8 bytes pass and return as a scalar word (the
//!   bit-pattern); > 8 bytes return via a hidden leading sret pointer
//!   and pass as a pointer to the caller's copy. The wire shape is
//!   materialized *in the IR*: codegen sees only scalars and pointers
//!   (M0: `ArgumentPurpose::StructArgument` is never used — an
//!   aarch64 finalize panic made that rule load-bearing).
//! - Variadic calls (including the built-in `Print`/`PutChars` host
//!   services) pass a hidden trailing `(argc, argv)` pair; `argv` is a
//!   caller-frame word array holding **all** arguments in order
//!   (recorded M3 convention; the corpus only observes the
//!   zero-named-parameter shape where the conventions coincide).
//! - Default arguments (including non-trailing positions and empty
//!   slots) are materialized **by the caller** from the analysis's
//!   recorded defaults; `lastclass` materializes the previous
//!   argument's class name as a string (HC-TYP-16: "the prev fun arg's
//!   class as a string").
//!
//! # Documented runtime rules (recorded decisions)
//!
//! - Integer power with a run-time exponent lowers to a wrapping
//!   repeated-multiplication loop; a negative exponent yields the empty
//!   product `1` (the analyzer refuses to fold negative exponents —
//!   this is the run-time lane's permissive rule).
//! - Float power lowers to a call to the host's C `pow` (recorded host
//!   service; the driver supplies it to the JIT resolver, AOT links
//!   libm).
//! - String literals are NUL-terminated in the data section (C string
//!   semantics for `%s`-shaped host services).
//!
//! # Deliberate non-support (diagnosed, never faked)
//!
//! `try`/`catch` (M4), `asm` (M7), switch `start:`/`end:` sub-switches
//! and bare `case:` auto-numbering (M4), `lock` (M4), `interrupt`
//! functions, and asm bodies each emit [`DiagId::FeatureNotImplemented`]
//! — the build fails with a recorded identity; no construct is silently
//! dropped or approximated.

use std::collections::HashMap;

use holyc_frontend::diag::{Arg, DiagId, Diagnostic, FileId, Position, Span};
use holyc_frontend::parser::ast::{
    self, AssignOp, BinOp, Block, Expr, ExprLit, Param, PostOp, Stmt, SwitchItem, UnOp,
};
use holyc_frontend::sema::{
    Analysis, BUILTIN_TYPES, CallTarget as SemCallTarget, Const as SemConst, ExprSemId, Intrinsic,
    Linkage, ResolvedIdent, Signedness, SymId, TypeDef, TypeId,
};

use crate::build::{FnBuilder, register_function};
use crate::const_eval::{self, Outcome};
use crate::ir::{
    BlockId, CallTarget, CmpKind, CmpOp, Const, ConvOp, ExternFnDecl, ExternRef, FlagOp,
    FloatBinOp, FuncId, Global, GlobalInit, InstrKind, IntBinOp, Module, Param as MirParam,
    PtrBinOp, StorageSlot, Term, Value,
};
use crate::ty::{MirType, TyId, from_semantic};

/// The documented variadic argument-vector bound (the language's
/// `argv` dimension — `research/holyc/06-functions-scoping-linkage.md`).
pub const VARIADIC_ARGV_DIM: i64 = 127;

/// The synthetic top-level initialization function's name (the driver
/// executes it after successful compilation; HolyC has no `main()`).
pub const INIT_FUNC_NAME: &str = "__holyc_init";

/// The host float-power service name (recorded host service; the
/// driver supplies `pow` to the JIT resolver, AOT links libm).
const HOST_POW: &str = "pow";
/// The runtime's protected-region entry (assembly symbol; the session
/// registers it — M4 exception model).
const HC_TRY_BEGIN: &str = "hc_try_begin";
/// The runtime's protected-region exit (pops the innermost handler).
const HC_UNTRY: &str = "hc_untry";

/// The span of synthetic (non-source) artifacts: a nominal location —
/// synthetic nodes carry no source position, and the span never anchors
/// a user diagnostic.
fn synthetic_span() -> Span {
    Span::point(FileId(0), Position { line: 1, col: 1 })
}

/// The i64 word type identity (interned once per module context).
fn ty_i64(ctx: &mut crate::ty::TypeCtx) -> crate::ty::TyId {
    ctx.intern(MirType::Int {
        bits: 64,
        signed: true,
    })
}

/// Copies of the semantic facts the lowering needs per expression
/// (the analysis is borrowed mutably for queries; the copies keep the
/// borrows simple and the lowering readable).
#[derive(Clone)]
struct Sem {
    ty: TypeId,
    konst: Option<SemConst>,
    call: Option<holyc_frontend::sema::CallSem>,
    member: Option<holyc_frontend::sema::MemberSem>,
    ident: Option<ResolvedIdent>,
}

/// The lowering context: the analysis, the const-eval results, and the
/// module under construction.
pub struct Cx<'a, 'm> {
    analysis: &'m mut Analysis<'a>,
    results: &'m const_eval::Results,
    module: Module,
    sink: &'m mut dyn FnMut(Diagnostic),
    /// Semantic type → MIR type cache.
    mir_tys: HashMap<TypeId, TyId>,
    /// String literal content → global index (dedup).
    strings: HashMap<Vec<u8>, usize>,
    /// Class name → string-literal global index (`lastclass` defaults).
    class_strs: HashMap<Box<str>, usize>,
    /// Global symbol → module global index.
    global_sym: HashMap<SymId, usize>,
    /// Function name → reserved identity (call-target resolution).
    func_ids: HashMap<Box<str>, FuncId>,
    /// Static-local name counter (unique mangled names).
    static_ctr: usize,
    /// Diagnostic-muting depth. Sub-switch porch re-lowerings re-emit
    /// conditions the first walk already diagnosed (the porch statements
    /// are lowered once per entry stub); the counter suppresses the
    /// duplicates without dropping any first-pass diagnostic.
    muted: usize,
}

impl<'a, 'm> Cx<'a, 'm> {
    /// Emits a diagnostic (suppressed while [`Cx::muted`] is nonzero —
    /// sub-switch porch re-lowerings only).
    fn diag(&mut self, id: DiagId, span: Span, args: Vec<Arg>) {
        if self.muted > 0 {
            return;
        }
        (self.sink)(Diagnostic::new(id, Some(span), args));
    }

    /// The semantic store.
    fn store(&self) -> &holyc_frontend::sema::TypeStore {
        self.analysis.type_store()
    }

    /// The semantic resolution of one expression (by the analysis's
    /// identity table — the same address→identity convention the
    /// semantic table itself uses).
    fn sem(&mut self, e: &Expr) -> Option<Sem> {
        let id: ExprSemId = self.analysis.expr_identity(e)?;
        let s = self.analysis.expr_sem(id)?;
        Some(Sem {
            ty: s.ty,
            konst: s.konst,
            call: s.call.clone(),
            member: s.member,
            ident: s.ident,
        })
    }

    /// The MIR type of a semantic type (cached; class-layout
    /// registration happens inside [`from_semantic`]).
    ///
    /// A deferred/erroneous type substitutes the `i64` placeholder so
    /// lowering continues over already-diagnosed input; the placeholder
    /// never reaches a *successful* build (the diagnostic failed it).
    fn mir_ty(&mut self, ty: TypeId) -> TyId {
        if let Some(&m) = self.mir_tys.get(&ty) {
            return m;
        }
        // Field-level borrows: the store comes from the analysis
        // field; the mutation targets the module field.
        let store = self.analysis.type_store();
        let r = from_semantic(&mut self.module.types, store, ty);
        let m = match r {
            Ok(m) => m,
            Err(_) => self.module.types.intern(MirType::Int {
                bits: 64,
                signed: true,
            }),
        };
        self.mir_tys.insert(ty, m);
        m
    }

    /// The MIR type of a semantic type, diagnosing a deferred/erroneous
    /// type at `span` once per semantic type.
    fn mir_ty_or_diag(&mut self, ty: TypeId, span: Span) -> TyId {
        let store = self.analysis.type_store();
        if from_semantic(&mut self.module.types, store, ty).is_err()
            && !self.mir_tys.contains_key(&ty)
        {
            self.diag(
                DiagId::UnresolvedConstant,
                span,
                vec![Arg::Text(format!("layout of {}", store.render(ty)))],
            );
        }
        self.mir_ty(ty)
    }

    /// The pointer MIR type of a semantic pointee type.
    fn mir_ptr(&mut self, pointee: TyId) -> TyId {
        self.module.types.intern(MirType::Ptr(pointee))
    }

    /// The pointer MIR type of a MIR pointee type (storage addresses).
    fn mir_ptr_mir(&mut self, pointee: crate::ty::TyId) -> crate::ty::TyId {
        self.module.types.intern(MirType::Ptr(pointee))
    }

    /// The semantic element size (pointer-arithmetic scaling; unknown
    /// shapes scale as one byte — the byte-pointer convention).
    fn elem_size_semantic(&self, ty: TypeId) -> i64 {
        self.store().size_of(ty).unwrap_or(1)
    }

    /// The semantic size of a type (published fact or `None`).
    fn sem_size(&self, ty: TypeId) -> Option<i64> {
        self.store().size_of(ty)
    }

    /// Whether a semantic type is a class/union above the scalar
    /// threshold (hidden-pointer / sret wire shape).
    fn is_big_class(&self, ty: TypeId) -> bool {
        matches!(self.store().get(ty), TypeDef::Class(_))
            && self.sem_size(ty).is_some_and(|s| s > 8)
    }

    /// Whether a semantic type is an array.
    fn is_array(&self, ty: TypeId) -> bool {
        matches!(self.store().get(ty), TypeDef::Array { .. })
    }

    /// Whether a semantic type is float.
    fn is_float(&self, ty: TypeId) -> bool {
        matches!(self.store().get(ty), TypeDef::Builtin(i)
            if holyc_frontend::sema::BUILTIN_TYPES[*i as usize].signedness
                == holyc_frontend::sema::Signedness::Float)
    }

    /// The pointee type of a pointer/funptr type (or the type itself
    /// for non-pointers).
    fn pointee(&self, ty: TypeId) -> TypeId {
        match self.store().get(ty) {
            TypeDef::Ptr(p) => *p,
            _ => ty,
        }
    }

    /// The signedness of a semantic type for evaluation (pointers and
    /// unknowns follow the documented `RT_PTR == RT_I64` rule: signed).
    fn is_signed(&self, ty: TypeId) -> bool {
        match self.store().get(ty) {
            TypeDef::Builtin(i) => {
                holyc_frontend::sema::BUILTIN_TYPES[*i as usize].signedness
                    == holyc_frontend::sema::Signedness::Signed
            }
            TypeDef::Ptr(_) | TypeDef::FunPtr { .. } => true,
            _ => true,
        }
    }

    /// The 64-bit word MIR type carrying a semantic type's values:
    /// `f64` for floats, the pointer's own MIR type for pointers (the
    /// one consistent pointer representation — pointer registers stay
    /// in the pointer domain), and the signedness-driven 64-bit integer
    /// word otherwise.
    fn word_ty(&mut self, ty: TypeId) -> TyId {
        if self.is_float(ty) {
            self.module.types.intern(MirType::F64)
        } else if let TypeDef::Ptr(p) = *self.store().get(ty) {
            let pointee = self.mir_ty(p);
            self.mir_ptr_mir(pointee)
        } else {
            let signed = self.is_signed(ty);
            self.module.types.intern(MirType::Int { bits: 64, signed })
        }
    }

    /// The wire MIR type of a parameter/argument position: arrays
    /// decay to element pointers; big classes pass as a pointer to the
    /// caller's copy (architecture §8.1 rule 4 — true value semantics:
    /// the caller materializes the copy and the callee works through
    /// the pointer); everything else maps directly.
    fn wire_ty(&mut self, ty: TypeId, span: Span) -> TyId {
        if self.is_array(ty) {
            let elem = match self.store().get(ty) {
                TypeDef::Array { elem, .. } => *elem,
                _ => ty,
            };
            let e = self.mir_ty_or_diag(elem, span);
            return self.mir_ptr(e);
        }
        if self.is_big_class(ty) {
            let m = self.mir_ty(ty);
            return self.mir_ptr(m);
        }
        self.mir_ty_or_diag(ty, span)
    }

    /// Interns a string literal's bytes as a data global (deduplicated;
    /// NUL-terminated for C string semantics — recorded convention).
    fn intern_string(&mut self, bytes: &[u8]) -> usize {
        if let Some(&i) = self.strings.get(bytes) {
            return i;
        }
        let mut buf = bytes.to_vec();
        buf.push(0); // C string termination (recorded convention).
        let name = format!(".Lstr{}", self.strings.len());
        let u8t = self.module.types.intern(MirType::Int {
            bits: 8,
            signed: false,
        });
        let ty = self.mir_ptr(u8t);
        let idx = self.module.globals.len();
        self.module.globals.push(Global {
            name: name.into(),
            ty,
            init: GlobalInit::Bytes(buf),
            export: false,
            span: synthetic_span(),
        });
        self.strings.insert(bytes.to_vec(), idx);
        idx
    }

    /// The class-name string global for `lastclass` defaults (HC-TYP-16).
    fn class_name_string(&mut self, name: &str) -> usize {
        if let Some(&i) = self.class_strs.get(name) {
            return i;
        }
        let idx = self.intern_string(name.as_bytes());
        self.class_strs.insert(name.into(), idx);
        idx
    }

    /// Evaluates one expression to a compile-time constant, consulting
    /// the obligation results first and the engine second.
    fn const_of(&mut self, e: &Expr) -> Option<Const> {
        if let Some(o) = self.results.expr(e) {
            return o.value();
        }
        match const_eval::eval(self.analysis, e) {
            Outcome::Evaluated(c) => Some(c),
            _ => None,
        }
    }

    /// Reports an unresolvable constant position (the three-way
    /// distinction: an unresolved or erroneous constant is diagnosed,
    /// never fabricated as zero).
    fn unresolved_constant(&mut self, span: Span) {
        self.diag(
            DiagId::UnresolvedConstant,
            span,
            vec![Arg::Text("constant expression".to_string())],
        );
    }

    /// Reports a lowering-internal resolution miss (a missing semantic
    /// resolution or a broken internal invariant): a controlled failure
    /// in every build profile — the build fails on this diagnostic and
    /// the placeholder value never reaches a successful build.
    fn unresolved_operand(&mut self, span: Span) {
        self.diag(DiagId::LoweringUnresolved, span, Vec::new());
    }
}

/// Lowers one analysis into a MIR module.
///
/// Diagnostics for lowering-rejected constructs are pushed through
/// `sink` (the driver forwards them into the lexer's collector, keeping
/// one emission-ordered diagnostic stream). The module is always
/// returned; a failing build is decided by diagnostics, not by this
/// function's return shape.
pub fn lower(
    analysis: &mut Analysis<'_>,
    results: &const_eval::Results,
    sink: &mut dyn FnMut(Diagnostic),
) -> Module {
    let mut cx = Cx {
        analysis,
        results,
        module: Module::new(),
        sink,
        mir_tys: HashMap::new(),
        strings: HashMap::new(),
        class_strs: HashMap::new(),
        global_sym: HashMap::new(),
        func_ids: HashMap::new(),
        static_ctr: 0,
        muted: 0,
    };
    lower_module(&mut cx);
    cx.module
}

/// The module-level pass: function identities, globals, externs,
/// bodies, and the synthetic init function.
fn lower_module(cx: &mut Cx<'_, '_>) {
    // 1. Reserve function identities for every body (calls reference
    //    identities assigned before any body lowers).
    for f in cx.analysis.functions() {
        if f.has_body {
            let id = FuncId(cx.module.functions.len() as u32);
            cx.func_ids.insert(f.name.clone(), id);
            cx.module.functions.push(MirFunction {
                name: f.name.clone(),
                span: f.span,
                export: false,
                params: Vec::new(),
                ret: crate::ty::TyId(u32::MAX),
                locals: Vec::new(),
                vregs: Vec::new(),
                blocks: Vec::new(),
                entry: BlockId(0),
            });
        }
    }

    // 2. Global data section.
    lower_globals(cx);

    // 3. Extern table (the JIT resolver / AOT relocation input).
    for e in cx.analysis.externs() {
        cx.module.externs.push(ExternRef {
            name: e.name.clone(),
            written: e.name.clone(),
            span: e.span,
        });
    }

    // 3b. Bodyless function declarations: one wire signature per
    //     symbol, shared by call sites and function addresses (a
    //     function's address resolves through the declared identity —
    //     never a fabricated null). The facts are copied up front:
    //     the analysis borrow and the module mutation never overlap.
    let extfns: Vec<ExternFnFacts> = cx
        .analysis
        .functions()
        .iter()
        .filter(|f| !f.has_body)
        .map(|f| {
            let params: Vec<TypeId> = f.params.iter().map(|p| p.ty).collect();
            (f.name.clone(), f.span, f.ret, f.variadic, params)
        })
        .collect();
    for (name, span, ret_sem, variadic, param_tys) in extfns {
        if cx.module.extern_fns.iter().any(|e| *e.name == *name) {
            continue; // a repeated declaration: the first declares the symbol
        }
        let mut params: Vec<TyId> = Vec::with_capacity(param_tys.len() + 2);
        let ret_big = cx.is_big_class(ret_sem);
        if ret_big {
            // Hidden leading sret pointer (>8-byte class return).
            let pointee = cx.mir_ty(ret_sem);
            params.push(cx.mir_ptr(pointee));
        }
        for pt in param_tys {
            let t = cx.wire_ty(pt, span);
            params.push(t);
        }
        if variadic {
            // The uniform variadic wire: the declared parameters ride
            // in their positions, then the hidden (argc, argv) pair
            // (the vector carries every argument, named positions
            // included).
            let i64t = ty_i64(&mut cx.module.types);
            let i64ptr = cx.mir_ptr(i64t);
            params.push(i64t);
            params.push(i64ptr);
        }
        let ret = if !ret_big {
            cx.mir_ty(ret_sem)
        } else {
            cx.module.types.intern(MirType::Void)
        };
        cx.module.extern_fns.push(ExternFnDecl {
            name,
            params,
            ret,
            variadic,
            span,
        });
    }

    // 4. Function bodies (identities collected before any body lowers —
    //    call targets resolve against reserved identities).
    let bodies: Vec<(usize, FuncId)> = cx
        .analysis
        .functions()
        .iter()
        .enumerate()
        .filter(|(_, f)| f.has_body)
        .map(|(i, f)| (i, cx.func_ids[&*f.name]))
        .collect();
    for (i, id) in bodies {
        let func = lower_function(cx, i, id);
        cx.module.functions[id.index() as usize] = func;
    }

    // 5. The synthetic top-level init function (F19).
    if !cx.analysis.init().stmts.is_empty() {
        let func = lower_init(cx);
        let id = register_function(
            &mut cx.module.functions,
            &mut cx.module.functions_by_name,
            func,
        );
        cx.module.init = Some(id);
    }

    // Name tables (rebuilt after every insertion).
    for (i, f) in cx.module.functions.iter().enumerate() {
        cx.module
            .functions_by_name
            .insert(f.name.clone(), FuncId(i as u32));
    }
    for (i, g) in cx.module.globals.iter().enumerate() {
        cx.module.globals_by_name.insert(g.name.clone(), i);
    }
}

use crate::ir::MirFunction;

/// A global declaration's facts, copied ahead of the module mutation
/// (the analysis borrow and the module construction never overlap).
struct GlobalFacts<'a> {
    /// Declared type.
    ty: TypeId,
    /// Binding form.
    linkage: Linkage,
    /// Declared symbol identity.
    sym: SymId,
    /// Name.
    name: Box<str>,
    /// Initializer expression (if any).
    init: Option<&'a ast::Expr>,
    /// Analysis-folded initializer constant (if any).
    init_const: Option<SemConst>,
    /// Declaration span.
    span: Span,
}

/// The globals pass: one data object per global declaration.
fn lower_globals(cx: &mut Cx<'_, '_>) {
    // Facts copied per declaration up front: the module mutation and
    // the analysis borrow never overlap.
    let gfacts: Vec<GlobalFacts<'_>> = cx
        .analysis
        .globals()
        .iter()
        .map(|g| GlobalFacts {
            ty: g.ty,
            linkage: g.linkage,
            sym: g.sym,
            name: g.name.clone(),
            init: g.init,
            init_const: g.init_const,
            span: g.span,
        })
        .collect();
    for (gi, gf) in gfacts.into_iter().enumerate() {
        let GlobalFacts {
            ty: gt,
            linkage: glk,
            sym: gsym,
            name: gname,
            init: ginit,
            init_const: gconst,
            span: gspan,
        } = gf;
        let ty = cx.mir_ty_or_diag(gt, gspan);
        let export = !matches!(glk, Linkage::Static);
        // Unique name: redefinitions (diagnosed upstream) must not
        // collide in the data section; source names never start with
        // '.' (the string-literal namespace).
        let mut name = gname.to_string();
        if cx.module.globals_by_name.contains_key(&*name) {
            name = format!("{name}$g{gi}");
        }
        let init = global_init(cx, gt, ginit, gconst, gspan);
        cx.module.globals.push(Global {
            name: name.into(),
            ty,
            init,
            export,
            span: gspan,
        });
        let idx = cx.module.globals.len() - 1;
        cx.global_sym.insert(gsym, idx);
    }
}

/// One global's (or static local's) initializer image.
///
/// Brace-list initializers take the static-storage lane: the item list
/// is flattened (nested lists in declaration order), the leaf count
/// must match the declared aggregate's element count exactly (the
/// reference consumes precisely the declared count — a mismatch is
/// [`DiagId::InitializerCountMismatch`], never a silent truncation or a
/// zero-filled tail), and every leaf is normalized to the declared
/// element class (an integer constant into a float element becomes the
/// converted float word; a float constant into an integer element
/// truncates toward zero — the constant word always carries the
/// element's own representation).
fn global_init(
    cx: &mut Cx<'_, '_>,
    ty_sem: TypeId,
    init: Option<&Expr>,
    init_const: Option<SemConst>,
    span: Span,
) -> GlobalInit {
    // Folded at analysis time.
    if let Some(c) = init_const {
        return match c {
            SemConst::Int(i) => GlobalInit::Int(i),
            SemConst::Float(f) => GlobalInit::Float(f),
        };
    }
    let Some(init) = init else {
        return GlobalInit::Zero;
    };
    // String literal initializer.
    if let Expr::Lit(ExprLit::Str(s)) = init {
        return GlobalInit::Bytes(s.as_bytes().to_vec());
    }
    // Brace-list initializer on an array: the static-storage constant
    // lane (count-checked, flattened, element-class-normalized).
    if let Expr::InitList { items, .. } = init
        && matches!(cx.store().get(ty_sem), TypeDef::Array { .. })
    {
        return array_init(cx, ty_sem, items, span);
    }
    // The const-eval engine's obligation result (or a fresh
    // evaluation).
    match cx.const_of(init) {
        Some(Const::Int(i)) => GlobalInit::Int(i),
        Some(Const::Float(f)) => GlobalInit::Float(f),
        None => {
            // Non-constant global initializer: controlled diagnostic +
            // zero initialization (recorded limitation — the reference
            // runs initializers in its own execution lane; the constant
            // was never fabricated as a value).
            cx.unresolved_constant(span);
            GlobalInit::Zero
        }
    }
}

/// The declared element count of an array type chain (the product of
/// its dimensions), or `None` when any dimension is unresolved.
fn array_capacity(store: &holyc_frontend::sema::TypeStore, ty: TypeId) -> Option<i64> {
    let mut n = 1i64;
    let mut cur = ty;
    while let TypeDef::Array { elem, dim, .. } = store.get(cur) {
        n = n.checked_mul(dim.as_ref().copied()?)?;
        cur = *elem;
    }
    Some(n)
}

/// The leaf element type of an array type chain.
fn array_elem(store: &holyc_frontend::sema::TypeStore, ty: TypeId) -> TypeId {
    let mut cur = ty;
    while let TypeDef::Array { elem, .. } = store.get(cur) {
        cur = *elem;
    }
    cur
}

/// Whether a semantic type is a floating-point built-in.
fn is_float_semantic(store: &holyc_frontend::sema::TypeStore, ty: TypeId) -> bool {
    matches!(store.get(ty), TypeDef::Builtin(i)
        if BUILTIN_TYPES[*i as usize].signedness == Signedness::Float)
}

/// The brace-list initializer of an array: flatten, count-check, and
/// normalize to the declared element class (see [`global_init`]).
fn array_init(cx: &mut Cx<'_, '_>, ty_sem: TypeId, items: &'_ [Expr], span: Span) -> GlobalInit {
    let store = cx.store();
    let capacity = array_capacity(store, ty_sem);
    let leaf = array_elem(store, ty_sem);
    let elem_float = is_float_semantic(store, leaf);
    // Record-typed elements are outside the recorded scalar static lane
    // (the word-level flattening below counts leaf constants, not
    // record aggregates): a controlled failure rather than silent
    // under-initialization (M4 backlog — record-aggregate initializers).
    if matches!(store.get(leaf), TypeDef::Class(_) | TypeDef::Array { .. }) {
        cx.unresolved_constant(span);
        return GlobalInit::Zero;
    }
    // Flatten the (possibly nested) item list in declaration order; a
    // non-constant leaf is the recorded non-constant-initializer
    // limitation (diagnosed, zero-initialized — never fabricated).
    let mut words: Vec<Const> = Vec::new();
    fn flatten(cx: &mut Cx<'_, '_>, items: &'_ [Expr], words: &mut Vec<Const>) -> bool {
        for item in items {
            match item {
                Expr::InitList { items, .. } => {
                    if !flatten(cx, items, words) {
                        return false;
                    }
                }
                other => match cx.const_of(other) {
                    Some(c @ (Const::Int(_) | Const::Float(_))) => words.push(c),
                    _ => return false,
                },
            }
        }
        true
    }
    if !flatten(cx, items, &mut words) {
        cx.unresolved_constant(span);
        return GlobalInit::Zero;
    }
    // The reference consumes exactly the declared element count; a
    // mismatch (too many or too few items) is an error.
    match capacity {
        Some(n) if n as usize == words.len() => {}
        _ => {
            cx.diag(
                DiagId::InitializerCountMismatch,
                span,
                vec![
                    Arg::Int(words.len() as i64),
                    Arg::Int(capacity.unwrap_or(0)),
                ],
            );
            return GlobalInit::Zero;
        }
    }
    // Normalize every word to the element class.
    for w in &mut words {
        *w = if elem_float {
            Const::Float(match *w {
                Const::Int(i) => i as f64,
                Const::Float(f) => f,
            })
        } else {
            Const::Int(match *w {
                Const::Int(i) => i,
                Const::Float(f) => f as i64,
            })
        };
    }
    GlobalInit::Words(words)
}

/// The wire parameter form of a semantic type's *value* domain:
/// pointers for array/big-class shapes, the mapped type otherwise.
fn param_value_shape(cx: &Cx<'_, '_>, ty: TypeId) -> bool {
    cx.is_array(ty) || cx.is_big_class(ty)
}

/// The copied-up-front facts of one bodyless declaration (name, span,
/// semantic return, variadic marker, declared parameter types) — the
/// extern-declaration input tuple.
type ExternFnFacts = (Box<str>, Span, TypeId, bool, Vec<TypeId>);

/// Per-function lowering state.
struct FL<'m> {
    /// The builder.
    b: FnBuilder,
    /// Parameter symbol → (wire parameter index, value shape is
    /// pointer?).
    param_slots: HashMap<SymId, (u32, bool)>,
    /// Local symbol → local slot index.
    local_slots: HashMap<SymId, u32>,
    /// Static-local symbol → module global index.
    static_globals: HashMap<SymId, usize>,
    /// Break targets (loops and switches), each paired with the
    /// protected-region depth at which the enclosing loop/switch was
    /// opened (the break's exit-edge untry count).
    breaks: Vec<(BlockId, u32)>,
    /// Protected-region nesting depth currently being lowered: every
    /// exit edge out of a protected region (fall-through, `return`,
    /// `break`, `goto`) untries that many innermost handlers before
    /// leaving, so no installed handler outlives its region.
    protects: u32,
    /// Protected-region depth at which each label name is defined
    /// (goto exit-edge analysis; forward `goto`s resolve against this).
    label_depths: HashMap<Box<str>, u32>,
    /// Resolved labels → reserved blocks.
    labels: HashMap<Box<str>, BlockId>,
    /// True while re-lowering a sub-switch porch into an entry stub: a
    /// `label:` statement inside the porch must target its already-lowered
    /// block without re-activating it (the block's code exists from the
    /// first walk).
    rewalk: bool,
    /// Label blocks activated by their `label:` statement.
    label_active: Vec<BlockId>,
    /// Hidden variadic argv buffer local index (created on first use).
    argv_local: Option<u32>,
    /// The sret pointer parameter index (functions returning a > 8-byte
    /// class).
    sret_param: Option<u32>,
    /// Declaration-statement alignment queue: the non-parameter local
    /// symbols in declaration order. Each named `VarDecl` statement in
    /// the body pops the next symbol (the analysis's local-declaration
    /// table and the statement walk visit declarations in the same
    /// order; unnamed declarations produce no symbol on either side).
    decl_fifo: std::collections::VecDeque<SymId>,
    _marker: std::marker::PhantomData<&'m ()>,
}

/// Lowers one function body into its MIR function.
fn lower_function(cx: &mut Cx<'_, '_>, fun: usize, id: FuncId) -> MirFunction {
    let (name, span, ret_sem, variadic, linkage, body, flags) = {
        let f = &cx.analysis.functions()[fun];
        (
            f.name.clone(),
            f.span,
            f.ret,
            f.variadic,
            f.linkage,
            f.body,
            f.flags,
        )
    };
    let body = body.expect("has_body implies a body");

    // Unsupported function forms: diagnosed, never faked.
    if flags.interrupt {
        cx.diag(
            DiagId::FeatureNotImplemented,
            span,
            vec![Arg::Text("interrupt functions".to_string())],
        );
    }
    if flags.asm {
        cx.diag(
            DiagId::FeatureNotImplemented,
            span,
            vec![Arg::Text("asm function bodies".to_string())],
        );
    }

    // Wire parameters: hidden sret (leading), declared parameters,
    // hidden variadic vector (trailing).
    let ret_big = cx.is_big_class(ret_sem);
    let mut params: Vec<MirParam> = Vec::new();
    let mut sret_param = None;
    if ret_big {
        let pointee = cx.mir_ty_or_diag(ret_sem, span);
        let ptr = cx.mir_ptr(pointee);
        sret_param = Some(params.len() as u32);
        params.push(MirParam {
            name: "$sret".into(),
            ty: ptr,
        });
    }
    let fparams = cx.analysis.functions()[fun].params.clone();
    for p in fparams.iter() {
        let ty = cx.wire_ty(p.ty, synthetic_span());
        params.push(MirParam {
            name: p.name.clone().unwrap_or_default(),
            ty,
        });
    }
    // The hidden variadic pair's wire positions: captured *before* the
    // push (the pair lands exactly after the declared parameters — the
    // M3 audit's underflow source was deriving them after the fact).
    let variadic_positions = if variadic {
        let i64t = ty_i64(&mut cx.module.types);
        let i64ptr = cx.mir_ptr(i64t);
        let (argc_pos, argv_pos) = (params.len() as u32, params.len() as u32 + 1);
        params.push(MirParam {
            name: "argc".into(),
            ty: i64t,
        });
        params.push(MirParam {
            name: "argv".into(),
            ty: i64ptr,
        });
        Some((argc_pos, argv_pos))
    } else {
        None
    };

    let export = !matches!(linkage, Linkage::Static);
    let decl_fifo: std::collections::VecDeque<SymId> = cx
        .analysis
        .local_decls(fun)
        .filter(|d| !d.is_param)
        .map(|d| d.sym)
        .collect();
    let mut fl = FL {
        b: FnBuilder::new(name.clone(), span, export, params),
        param_slots: HashMap::new(),
        local_slots: HashMap::new(),
        static_globals: HashMap::new(),
        breaks: Vec::new(),
        protects: 0,
        label_depths: HashMap::new(),
        labels: HashMap::new(),
        rewalk: false,
        label_active: Vec::new(),
        argv_local: None,
        sret_param,
        decl_fifo,
        _marker: std::marker::PhantomData,
    };
    // Return type: void for sret functions (the buffer is the result).
    let ret_mir = if ret_big {
        cx.module.types.intern(MirType::Void)
    } else {
        cx.mir_ty_or_diag(ret_sem, span)
    };
    fl.b.set_ret(ret_mir);

    // Parameter symbols → wire positions. Named parameters occupy
    // their declared positions in order (empty default slots carry no
    // symbol and are unreachable from source); the surplus symbols are
    // the synthesized variadic pair (`argc`, `argv`).
    // Parameter symbols in declaration order (copied eagerly: the
    // mutable lowering below never overlaps this analysis borrow).
    let di: Vec<SymId> = cx
        .analysis
        .local_decls(fun)
        .filter(|d| d.is_param)
        .map(|d| d.sym)
        .collect();
    let mut di_cur = 0usize;
    let mut wire_pos = if ret_big { 1 } else { 0 };
    for p in fparams.iter() {
        // Empty default slots have no symbol (unreachable from source).
        if p.name.is_none() {
            continue;
        }
        let Some(&sym) = di.get(di_cur) else { break };
        di_cur += 1;
        let shape = param_value_shape(cx, p.ty);
        fl.param_slots.insert(sym, (wire_pos as u32, shape));
        wire_pos += 1;
    }
    if let Some((argc_pos, argv_pos)) = variadic_positions {
        // The synthesized pair's symbols follow the named parameters
        // in the declaration record (a body may reference neither).
        let mut k = di_cur;
        if let Some(&sym) = di.get(k) {
            fl.param_slots.insert(sym, (argc_pos, false));
            k += 1;
        }
        if let Some(&sym) = di.get(k) {
            fl.param_slots.insert(sym, (argv_pos, true));
        }
    }

    // Non-parameter locals → local storage slots. Static locals get
    // data-section globals (created at their declaration statement —
    // the initializer lives in the AST there, not in the analysis's
    // local-declaration table).
    // Non-parameter locals → local storage slots (facts copied up
    // front: the mutable lowering never overlaps the analysis borrow).
    // Static locals get data-section globals (created at their
    // declaration statement — the initializer lives in the AST there,
    // not in the analysis's local-declaration table).
    let lfacts: Vec<(SymId, Box<str>, TypeId, Span)> = cx
        .analysis
        .local_decls(fun)
        .filter(|d| !d.is_param)
        .filter_map(|d| match cx.analysis.symbol(d.sym) {
            Some(holyc_frontend::sema::Symbol::Var(v)) if !v.static_ => {
                Some((d.sym, d.name.clone(), v.ty, v.span))
            }
            _ => None,
        })
        .collect();
    for (sym, lname, ty_sem, decl_span) in lfacts {
        let ty = cx.mir_ty_or_diag(ty_sem, decl_span);
        let idx = fl.b.func().locals.len() as u32;
        fl.b.add_local(lname, ty, decl_span);
        fl.local_slots.insert(sym, idx);
    }

    // Label blocks (pre-created so `goto` can target any label; an
    // unactivated label block gets a deterministic epilogue).
    fl.label_depths = collect_label_depths(body);
    for lname in collect_labels(body) {
        let bid = fl.b.reserve_block();
        fl.labels.insert(lname, bid);
    }

    // Body.
    fl.lower_block(cx, body);

    // Fall-off-the-end (HC-FUN-21: no diagnostic — the value of a
    // value-returning function that falls off is undefined; the zero
    // word is the deterministic stand-in, and the codegen contract
    // requires a signature-matching return).
    let is_void = matches!(cx.module.types.get(fl.b.func().ret), MirType::Void);
    let zero_ret = || {
        if is_void {
            Term::Return { val: None }
        } else {
            Term::Return {
                val: Some(Value::Const(Const::Int(0))),
            }
        }
    };
    if !fl.b.is_sealed(fl.b.cur_block()) {
        fl.b.terminate(zero_ret());
    }
    // Unactivated label blocks: deterministic epilogue return.
    let reserved: Vec<BlockId> = fl.labels.values().copied().collect();
    for bid in reserved {
        if !fl.label_active.contains(&bid) {
            fl.b.activate(bid);
            fl.b.terminate(zero_ret());
        }
    }

    let mut func = fl.b.finish();
    func.name = name;
    let _ = id;
    func
}

/// Protected-region depth at which each label in the body is defined.
/// The `goto` exit-edge analysis: a `goto` from a deeper protected
/// region untries the regions it exits before jumping (and sema
/// rejects `goto`s *into* a deeper region, HC-D073).
fn collect_label_depths(body: &Block) -> HashMap<Box<str>, u32> {
    fn walk_list(stmts: &[Stmt], depth: u32, out: &mut HashMap<Box<str>, u32>) {
        for s in stmts {
            walk(s, depth, out);
        }
    }
    fn walk(s: &Stmt, depth: u32, out: &mut HashMap<Box<str>, u32>) {
        match s {
            Stmt::Label { label, .. } => {
                out.entry(label.name.clone()).or_insert(depth);
            }
            Stmt::Block(b) => walk_list(&b.stmts, depth, out),
            Stmt::If { then, els, .. } => {
                walk(then, depth, out);
                if let Some(e) = els {
                    walk(e, depth, out);
                }
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::Lock { body, .. } => {
                walk(body, depth, out);
            }
            Stmt::For {
                init, body, update, ..
            } => {
                if let Some(i) = init {
                    walk(i, depth, out);
                }
                if let Some(u) = update {
                    walk(u, depth, out);
                }
                walk(body, depth, out);
            }
            Stmt::Switch(sw) => {
                for item in &sw.items {
                    let stmts = match item {
                        SwitchItem::Code { stmts, .. }
                        | SwitchItem::Case { stmts, .. }
                        | SwitchItem::NullCase { stmts, .. }
                        | SwitchItem::Default { stmts, .. }
                        | SwitchItem::Start { stmts, .. } => stmts,
                        SwitchItem::End { .. } => continue,
                    };
                    walk_list(stmts, depth, out);
                }
            }
            // The protected body sits one handler deeper; the catch
            // lane runs under the outer protection.
            Stmt::Try { body, catch, .. } => {
                walk(body, depth + 1, out);
                walk(catch, depth, out);
            }
            Stmt::FunDecl(_) | Stmt::ClassDecl(_) | Stmt::Extern(_) => {}
            _ => {}
        }
    }
    let mut out = HashMap::new();
    walk_list(&body.stmts, 0, &mut out);
    out
}

/// Collects the function body's label names (declaration order,
/// deduplicated; depth is bounded by the parser's structural-depth
/// limit).
fn collect_labels(body: &Block) -> Vec<Box<str>> {
    fn walk_stmt(s: &Stmt, out: &mut Vec<Box<str>>) {
        match s {
            Stmt::Label { label, .. } => {
                if !out.iter().any(|n| n == &label.name) {
                    out.push(label.name.clone());
                }
            }
            Stmt::Block(b) => walk_block(b, out),
            Stmt::If { then, els, .. } => {
                walk_stmt(then, out);
                if let Some(e) = els {
                    walk_stmt(e, out);
                }
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::Lock { body, .. } => {
                walk_stmt(body, out);
            }
            Stmt::For {
                init, body, update, ..
            } => {
                if let Some(i) = init {
                    walk_stmt(i, out);
                }
                if let Some(u) = update {
                    walk_stmt(u, out);
                }
                walk_stmt(body, out);
            }
            Stmt::Try { body, catch, .. } => {
                walk_stmt(body, out);
                walk_stmt(catch, out);
            }
            Stmt::Switch(sw) => {
                for item in &sw.items {
                    let stmts = match item {
                        SwitchItem::Code { stmts, .. }
                        | SwitchItem::Case { stmts, .. }
                        | SwitchItem::NullCase { stmts, .. }
                        | SwitchItem::Default { stmts, .. }
                        | SwitchItem::Start { stmts, .. } => stmts,
                        SwitchItem::End { .. } => continue,
                    };
                    for s in stmts {
                        walk_stmt(s, out);
                    }
                }
            }
            _ => {}
        }
    }
    fn walk_block(b: &Block, out: &mut Vec<Box<str>>) {
        for s in &b.stmts {
            walk_stmt(s, out);
        }
    }
    let mut out = Vec::new();
    walk_block(body, &mut out);
    out
}

/// Lowers the synthetic top-level init function (F19).
fn lower_init(cx: &mut Cx<'_, '_>) -> MirFunction {
    let stmts = cx.analysis.init().stmts.clone();
    let mut b = FnBuilder::new(INIT_FUNC_NAME.into(), synthetic_span(), true, Vec::new());
    b.set_ret(cx.module.types.intern(MirType::Void));
    let mut fl = FL {
        b,
        param_slots: HashMap::new(),
        local_slots: HashMap::new(),
        static_globals: HashMap::new(),
        breaks: Vec::new(),
        protects: 0,
        label_depths: HashMap::new(),
        labels: HashMap::new(),
        rewalk: false,
        label_active: Vec::new(),
        argv_local: None,
        sret_param: None,
        decl_fifo: std::collections::VecDeque::new(),
        _marker: std::marker::PhantomData,
    };
    // Top-level local declarations: the global scope's declarations are
    // globals (already in the data section); declarations inside
    // top-level control-flow statements (a `for`-init declaration, a
    // nested block) are the init function's locals. Facts are copied
    // up front, in analysis order — the same order the statement walk
    // consumes them.
    let lfacts: Vec<(SymId, Box<str>, TypeId, Span)> = cx
        .analysis
        .init_local_decls()
        .filter_map(|d| match cx.analysis.symbol(d.sym) {
            Some(holyc_frontend::sema::Symbol::Var(v)) if !v.static_ => {
                Some((d.sym, d.name.clone(), v.ty, v.span))
            }
            _ => None,
        })
        .collect();
    for (sym, lname, ty_sem, decl_span) in lfacts {
        let ty = cx.mir_ty_or_diag(ty_sem, decl_span);
        let idx = fl.b.func().locals.len() as u32;
        fl.b.add_local(lname, ty, decl_span);
        fl.local_slots.insert(sym, idx);
    }
    let decl_fifo: std::collections::VecDeque<SymId> = cx
        .analysis
        .init_local_decls()
        // Every declaration pops the FIFO (including static locals,
        // which `declare` routes to the data-section lane).
        .map(|d| d.sym)
        .collect();
    fl.decl_fifo = decl_fifo;
    for s in stmts {
        if !fl.b.is_sealed(fl.b.cur_block()) {
            fl.lower_stmt(cx, s);
        }
    }
    if !fl.b.is_sealed(fl.b.cur_block()) {
        fl.b.terminate(Term::Return { val: None });
    }
    fl.b.finish()
}
// ---------------------------------------------------------------------------
// Statement lowering
// ---------------------------------------------------------------------------

impl<'m> FL<'m> {
    /// Closes the current block to `target` if it is still open.
    fn close_to(&mut self, target: BlockId) {
        if !self.b.is_sealed(self.b.cur_block()) {
            self.b.terminate(Term::Jump(target));
        }
    }

    /// Lowers a statement block.
    fn lower_block(&mut self, cx: &mut Cx<'_, '_>, b: &Block) {
        self.lower_stmt_seq(cx, &b.stmts);
    }

    /// Lowers a sequence of statements in the current block. Statements
    /// after an unconditional transfer are dead: declarations still pop
    /// the alignment queue (the storage was pre-allocated in the
    /// prologue) but emit nothing — an initializer store must never
    /// land ahead of the block's terminator (the M3 audit's O-1).
    fn lower_stmt_seq(&mut self, cx: &mut Cx<'_, '_>, stmts: &[Stmt]) {
        for s in stmts {
            if self.b.is_sealed(self.b.cur_block()) {
                match s {
                    Stmt::VarDecl(p) => self.declare(cx, p),
                    // A label is a jump target even where the fall-through
                    // path is dead (`goto L; dead; L:`): activate its
                    // reserved block so the jump lands on the label's
                    // body instead of the epilogue (HC-STM-18).
                    Stmt::Label { label, .. } if !self.rewalk => {
                        if let Some(t) = self.labels.get(&label.name).copied() {
                            self.b.activate(t);
                            if !self.label_active.contains(&t) {
                                self.label_active.push(t);
                            }
                        }
                    }
                    _ => {}
                }
                continue;
            }
            self.lower_stmt(cx, s);
        }
    }

    /// Lowers one statement.
    fn lower_stmt(&mut self, cx: &mut Cx<'_, '_>, s: &Stmt) {
        match s {
            Stmt::Block(b) => self.lower_block(cx, b),
            Stmt::VarDecl(p) => self.declare(cx, p),
            Stmt::Expr { expr, .. } => {
                self.eval(cx, expr);
            }
            Stmt::If {
                cond, then, els, ..
            } => {
                let exit = self.b.new_block();
                let then_b = self.b.new_block();
                let cv = self.eval_truthy(cx, cond);
                match els {
                    Some(els) => {
                        let else_b = self.b.new_block();
                        self.b.terminate(Term::Branch {
                            cond: cv,
                            then: then_b,
                            els: else_b,
                        });
                        self.b.activate(then_b);
                        self.lower_stmt(cx, then);
                        self.close_to(exit);
                        self.b.activate(else_b);
                        self.lower_stmt(cx, els);
                        self.close_to(exit);
                    }
                    None => {
                        self.b.terminate(Term::Branch {
                            cond: cv,
                            then: then_b,
                            els: exit,
                        });
                        self.b.activate(then_b);
                        self.lower_stmt(cx, then);
                        self.close_to(exit);
                    }
                }
                self.b.activate(exit);
            }
            Stmt::While { cond, body, .. } => {
                let header = self.b.new_block();
                let body_b = self.b.new_block();
                let exit = self.b.new_block();
                self.close_to(header);
                self.b.activate(header);
                let cv = self.eval_truthy(cx, cond);
                self.b.terminate(Term::Branch {
                    cond: cv,
                    then: body_b,
                    els: exit,
                });
                self.b.activate(body_b);
                self.breaks.push((exit, self.protects));
                self.lower_stmt(cx, body);
                self.breaks.pop();
                if !self.b.is_sealed(self.b.cur_block()) {
                    self.b.terminate(Term::Jump(header));
                }
                self.b.activate(exit);
            }
            Stmt::DoWhile { body, cond, .. } => {
                let body_b = self.b.new_block();
                let cond_b = self.b.new_block();
                let exit = self.b.new_block();
                self.close_to(body_b);
                self.b.activate(body_b);
                self.breaks.push((exit, self.protects));
                self.lower_stmt(cx, body);
                self.breaks.pop();
                if !self.b.is_sealed(self.b.cur_block()) {
                    self.b.terminate(Term::Jump(cond_b));
                }
                self.b.activate(cond_b);
                let cv = self.eval_truthy(cx, cond);
                self.b.terminate(Term::Branch {
                    cond: cv,
                    then: body_b,
                    els: exit,
                });
                self.b.activate(exit);
            }
            Stmt::For {
                init,
                cond,
                update,
                body,
                ..
            } => {
                if let Some(i) = init {
                    self.lower_stmt(cx, i);
                }
                if self.b.is_sealed(self.b.cur_block()) {
                    return;
                }
                let body_b = self.b.new_block();
                let exit = self.b.new_block();
                match cond {
                    // `for (init; cond; update)`: the header re-tests
                    // the condition after every update.
                    Some(c) => {
                        let header = self.b.new_block();
                        self.close_to(header);
                        self.b.activate(header);
                        let cv = self.eval_truthy(cx, c);
                        self.b.terminate(Term::Branch {
                            cond: cv,
                            then: body_b,
                            els: exit,
                        });
                        self.b.activate(body_b);
                        self.breaks.push((exit, self.protects));
                        self.lower_stmt(cx, body);
                        self.breaks.pop();
                        if !self.b.is_sealed(self.b.cur_block()) {
                            if let Some(u) = update {
                                self.lower_stmt(cx, u);
                            }
                            if !self.b.is_sealed(self.b.cur_block()) {
                                self.b.terminate(Term::Jump(header));
                            }
                        }
                    }
                    // `for (;;)`: unconditional body loop.
                    None => {
                        self.close_to(body_b);
                        self.b.activate(body_b);
                        self.breaks.push((exit, self.protects));
                        self.lower_stmt(cx, body);
                        self.breaks.pop();
                        if !self.b.is_sealed(self.b.cur_block()) {
                            if let Some(u) = update {
                                self.lower_stmt(cx, u);
                            }
                            if !self.b.is_sealed(self.b.cur_block()) {
                                self.b.terminate(Term::Jump(body_b));
                            }
                        }
                    }
                }
                self.b.activate(exit);
            }
            Stmt::Switch(sw) => self.lower_switch(cx, sw),
            Stmt::Break { span, .. } => {
                if let Some((t, d0)) = self.breaks.last().copied() {
                    // Exit-edge soundness: leaving (depth - d0) protected
                    // regions untries that many innermost handlers before
                    // the jump.
                    self.untry_exit(*span, self.protects - d0);
                    self.b.terminate(Term::Jump(t));
                }
                // No target: sema diagnosed `BreakNotAllowed`.
            }
            Stmt::Goto { label, span } => {
                if let Some(t) = self.labels.get(&label.name).copied() {
                    // Exit-edge soundness: a `goto` leaving protected
                    // regions untries the regions it exits (sema rejects
                    // `goto`s *into* a deeper protected region, so the
                    // difference is never negative).
                    let d0 = self.label_depths.get(&*label.name).copied().unwrap_or(0);
                    self.untry_exit(*span, self.protects.saturating_sub(d0));
                    self.b.terminate(Term::Jump(t));
                }
                // No target: sema diagnosed `UndefinedLabel`.
            }
            Stmt::Label { label, .. } => {
                let Some(t) = self.labels.get(&label.name).copied() else {
                    return;
                };
                if self.rewalk {
                    // A porch re-lowering targets the label's existing
                    // block; re-activating it would open an already
                    // sealed block for emission. The stub falls
                    // through with a jump when its block is open.
                    if !self.b.is_sealed(self.b.cur_block()) {
                        self.b.terminate(Term::Jump(t));
                    }
                    return;
                }
                if self.b.is_sealed(self.b.cur_block()) {
                    // Unreachable code before the label (`goto L; dead;
                    // L:`): the label is still reachable through the
                    // earlier jump — open its reserved block as the
                    // emission point so the fall-through path lands on
                    // the label's body (HC-STM-18).
                    self.b.activate(t);
                    if !self.label_active.contains(&t) {
                        self.label_active.push(t);
                    }
                    return;
                }
                // Ordinary flow: the preceding block rejoins the label
                // with a jump; emission continues in the label block.
                self.b.terminate(Term::Jump(t));
                self.b.activate(t);
                if !self.label_active.contains(&t) {
                    self.label_active.push(t);
                }
            }
            Stmt::Return { value, span } => {
                // Exit-edge soundness: a `return` out of protected
                // regions untries every region it exits (the reference's
                // try_cnt rule), so no installed handler points at a
                // frame the return discards.
                self.untry_exit(*span, self.protects);
                let term = match (value, self.sret_param) {
                    (Some(v), Some(_)) => {
                        // sret function: copy into the caller's buffer.
                        self.lower_return_sret(cx, v);
                        Term::Return { val: None }
                    }
                    (Some(v), None) => {
                        let val = self.eval(cx, v);
                        Term::Return { val: Some(val) }
                    }
                    (None, _) => Term::Return { val: None },
                };
                self.b.terminate(term);
            }
            Stmt::Lock { body, span } => {
                // HC-STM-16 / F18: the LOCK-prefix class is
                // capability-gated. This backend has no x86 LOCK
                // prefixes to apply (and never assumes x86), so the
                // block is diagnosed once and compiled with its
                // ordinary semantics — a generic mutex is never
                // substituted for the prefix class.
                cx.diag(DiagId::LockCapabilityGated, *span, Vec::new());
                self.lower_stmt(cx, body);
            }
            Stmt::Try { body, catch, span } => {
                self.lower_try(cx, body, catch, *span);
            }
            Stmt::Asm(a) => {
                // Inline asm lands with M7.
                cx.diag(
                    DiagId::FeatureNotImplemented,
                    a.span,
                    vec![Arg::Text("asm".to_string())],
                );
            }
            Stmt::NoWarn { .. } => {}
            // Unit-level forms never appear in a body.
            Stmt::FunDecl(_) | Stmt::ClassDecl(_) | Stmt::Extern(_) => {}
        }
    }

    /// A `switch`: case intervals (bare `case:` labels auto-number per
    /// HC-STM-06), positional fall-through chaining, `break` targeting
    /// (a `start:` group's `end:` block or the switch exit), and the
    /// documented no-match semantics (resume after the switch when
    /// nothing matches and there is no `default`).
    ///
    /// `start:`/`end:` sub-switch groups (HC-STM-05a) are desugared to
    /// the reference's observable mechanism: a group's front porch
    /// executes exactly once per entry into the group region —
    /// dispatch into a grouped case runs the porches of **all** open
    /// groups outermost-first (the reference emits a `SUB_CALL` to each
    /// open `lb_start` at every case entry), while fall-through into the
    /// group region runs only the porches opened since the previous
    /// item (the reference's `JMP fwd` guards skip the earlier porch
    /// text). A `break` inside a grouped case lands on the group's
    /// `end:` block and falls through the epilogue.
    ///
    /// Each porch is lowered once into a never-chained placeholder
    /// block (keeping the declaration-alignment queue in the analysis's
    /// order) and re-lowered into every entry stub. A re-lowering
    /// re-splices the porch's declaration symbols onto the alignment
    /// queue, so initializers execute once per porch execution — the
    /// reference's call model — without cloning any AST.
    fn lower_switch(&mut self, cx: &mut Cx<'_, '_>, sw: &ast::Switch) {
        let val = self.eval(cx, &sw.value);
        let exit = self.b.new_block();

        // ---- Pass 1: classify items and evaluate labels. ----
        enum Lab {
            /// Unlabeled code (or a degraded label): no match target.
            Code,
            /// A case interval (inclusive).
            Case(i64, i64),
            /// The `default:` target.
            Default,
        }
        let mut labs: Vec<Lab> = Vec::with_capacity(sw.items.len());
        // The previous case's last value: a bare `case:` continues from
        // it (HC-STM-06 — the same rule the semantic pass applies).
        let mut prev_case: Option<i64> = None;
        for item in &sw.items {
            match item {
                ast::SwitchItem::Code { .. }
                | ast::SwitchItem::Start { .. }
                | ast::SwitchItem::End { .. } => labs.push(Lab::Code),
                ast::SwitchItem::Case { lo, hi, span, .. } => {
                    let a = self.case_label(cx, lo, *span);
                    let b = match hi {
                        Some(h) => self.case_label(cx, h, *span),
                        None => a,
                    };
                    match (a, b) {
                        (Some(a), Some(b)) => {
                            // Reversed bounds normalize (HC-STM-07).
                            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                            labs.push(Lab::Case(lo, hi));
                            prev_case = Some(hi);
                        }
                        // An unresolvable label degrades the item to
                        // unlabeled code (diagnosed) — never a
                        // fabricated label. The bare-case counter keeps
                        // its last resolved value.
                        _ => labs.push(Lab::Code),
                    }
                }
                ast::SwitchItem::NullCase { .. } => {
                    // Bare `case:`: 0 for the first, one plus the
                    // previous value thereafter (HC-STM-06).
                    let v = match prev_case {
                        Some(p) => p.checked_add(1),
                        None => Some(0),
                    };
                    match v {
                        Some(v) => {
                            labs.push(Lab::Case(v, v));
                            prev_case = Some(v);
                        }
                        // Unreachable after the semantic pass's range
                        // protocol; degrade rather than fabricate.
                        None => {
                            cx.unresolved_constant(sw.span);
                            labs.push(Lab::Code);
                        }
                    }
                }
                ast::SwitchItem::Default { .. } => labs.push(Lab::Default),
            }
        }

        // ---- Pass 2: group structure (HC-STM-05a). ----
        let n = sw.items.len();
        /// One `start:` group's static facts.
        struct Group<'x> {
            /// The front-porch statements (`start:` up to the next
            /// label keyword).
            porch: &'x [Stmt],
            /// The index of the group's `end:` item.
            end_idx: usize,
            /// The declaration symbols the first porch walk consumed
            /// (re-spliced on every re-lowering).
            porch_decls: Vec<SymId>,
        }
        let mut groups: Vec<Group<'_>> = Vec::new();
        // Per item: the group indices open at its position
        // (outermost first) — the dispatch stub's porch set.
        let mut open_at: Vec<Vec<usize>> = vec![Vec::new(); n];
        // Per item: the porches opened by the run of `start:` items
        // immediately preceding it — the fall-through stub's porch set.
        let mut fall_at: Vec<Vec<usize>> = vec![Vec::new(); n];
        // Per `start:` item index: its group index.
        let mut group_at: Vec<Option<usize>> = vec![None; n];
        // The open-group stack during the structural walk.
        let mut open: Vec<usize> = Vec::new();
        for (i, item) in sw.items.iter().enumerate() {
            match item {
                ast::SwitchItem::Start { stmts, .. } => {
                    groups.push(Group {
                        porch: stmts,
                        end_idx: usize::MAX,
                        porch_decls: Vec::new(),
                    });
                    let g = groups.len() - 1;
                    group_at[i] = Some(g);
                    open.push(g);
                }
                ast::SwitchItem::End { .. } => {
                    // The parser guarantees a matching open group
                    // (`MissingSwitchEnd` otherwise).
                    if let Some(g) = open.pop() {
                        groups[g].end_idx = i;
                    }
                }
                _ => {
                    open_at[i] = open.clone();
                    // The contiguous run of `start:` items immediately
                    // before this item (outermost first).
                    let mut run = Vec::new();
                    let mut j = i;
                    while j > 0 && matches!(sw.items[j - 1], ast::SwitchItem::Start { .. }) {
                        j -= 1;
                        if let Some(g) = group_at[j] {
                            run.push(g);
                        }
                    }
                    fall_at[i] = run;
                }
            }
        }

        // ---- Pass 3: blocks, dispatch targets, entry stubs. ----
        let mut blocks = Vec::with_capacity(n);
        for _ in 0..n {
            blocks.push(self.b.reserve_block());
        }
        let mut cases: Vec<(i64, i64, BlockId)> = Vec::new();
        let mut default = None;
        // Per grouped labeled item: `(dispatch stub, fall-through stub)`;
        // the two are shared when the porch sets coincide.
        let mut stubs: Vec<Option<(BlockId, Option<BlockId>)>> = vec![None; n];
        for (i, lab) in labs.iter().enumerate() {
            let grouped = !open_at[i].is_empty();
            match lab {
                Lab::Case(lo, hi) => {
                    let stub = self.b.reserve_block();
                    let fall = if grouped && !fall_at[i].is_empty() {
                        if fall_at[i] == open_at[i] {
                            None // one stub serves both edges
                        } else {
                            Some(self.b.reserve_block())
                        }
                    } else {
                        None
                    };
                    if grouped {
                        stubs[i] = Some((stub, fall));
                    }
                    let target = if grouped { stub } else { blocks[i] };
                    cases.push((*lo, *hi, target));
                }
                Lab::Default => {
                    let stub = self.b.reserve_block();
                    let fall = if grouped && !fall_at[i].is_empty() {
                        if fall_at[i] == open_at[i] {
                            None
                        } else {
                            Some(self.b.reserve_block())
                        }
                    } else {
                        None
                    };
                    if grouped {
                        stubs[i] = Some((stub, fall));
                    }
                    default = Some(if grouped { stub } else { blocks[i] });
                }
                Lab::Code => {}
            }
        }
        // No match without a default resumes after the switch (the
        // documented no-match semantics — the reference pre-fills its
        // jump table with the resume label).
        self.b.terminate(Term::Switch {
            val,
            cases,
            default,
            next: exit,
        });

        // ---- Pass 4: lower each item's statements by reference. ----
        for (i, item) in sw.items.iter().enumerate() {
            match item {
                ast::SwitchItem::Start { .. } => {
                    // The first porch walk keeps the declaration queue
                    // aligned with the analysis's order; the emitted
                    // block is a never-chained placeholder (the
                    // reference's porch text is jumped over at runtime).
                    let g = group_at[i].expect("start item has a group");
                    let end_blk = blocks[groups[g].end_idx];
                    self.breaks.push((end_blk, self.protects));
                    self.b.activate(blocks[i]);
                    let snap: Vec<SymId> = self.decl_fifo.iter().copied().collect();
                    self.lower_stmt_seq(cx, groups[g].porch);
                    let consumed = snap.len() - self.decl_fifo.len();
                    groups[g].porch_decls = snap[..consumed].to_vec();
                    self.breaks.pop();
                    if !self.b.is_sealed(self.b.cur_block()) {
                        self.b.terminate(Term::Return { val: None });
                    }
                }
                _ => {
                    self.b.activate(blocks[i]);
                    // `break`: the innermost open group's `end:` block
                    // (the group break lands there and falls through the
                    // epilogue), else the switch exit.
                    let brk = match open_at[i].last() {
                        Some(&g) => blocks[groups[g].end_idx],
                        None => exit,
                    };
                    self.breaks.push((brk, self.protects));
                    let stmts: &[Stmt] = match item {
                        ast::SwitchItem::Code { stmts, .. }
                        | ast::SwitchItem::Case { stmts, .. }
                        | ast::SwitchItem::NullCase { stmts, .. }
                        | ast::SwitchItem::Default { stmts, .. }
                        | ast::SwitchItem::Start { stmts, .. } => stmts,
                        ast::SwitchItem::End { .. } => &[],
                    };
                    self.lower_stmt_seq(cx, stmts);
                    self.breaks.pop();
                    if !self.b.is_sealed(self.b.cur_block()) {
                        // Fall through to the next item's region: past
                        // any `start:` items (their text is never
                        // chained) to the first executable target — the
                        // fall-through stub when a group region opens
                        // here, else the next item's block.
                        let mut k = i + 1;
                        let target = loop {
                            if k >= n {
                                break exit;
                            }
                            if !matches!(sw.items[k], ast::SwitchItem::Start { .. }) {
                                let Some((disp, fall)) = stubs[k] else {
                                    break blocks[k];
                                };
                                if let Some(f) = fall {
                                    break f;
                                }
                                if fall_at[k] == open_at[k] && !open_at[k].is_empty() {
                                    break disp;
                                }
                                break blocks[k];
                            }
                            k += 1;
                        };
                        self.b.terminate(Term::Jump(target));
                    }
                }
            }
        }

        // ---- Pass 5: the porch entry stubs. ----
        // Diagnostics for the porch statements were emitted by the first
        // walk; the re-lowerings would duplicate them, so the pass runs
        // muted. Extern-symbol recording stays idempotent.
        cx.muted += 1;
        for (i, entry) in stubs.iter().enumerate() {
            let Some((stub, fall)) = *entry else {
                continue;
            };
            // The dispatch stub runs every open group's porch; the
            // fall-through stub runs only the porches opened since the
            // previous item (shared with the dispatch stub when the two
            // porch sets coincide).
            let mut pairs = vec![(stub, open_at[i].as_slice())];
            if let Some(f) = fall {
                pairs.push((f, fall_at[i].as_slice()));
            }
            for (bid, porch_set) in pairs {
                self.b.activate(bid);
                for &g in porch_set {
                    // Re-splice the porch's declaration symbols: the
                    // initializers execute once per porch execution (the
                    // reference calls the porch as a subroutine).
                    for sym in groups[g].porch_decls.iter().rev() {
                        self.decl_fifo.push_front(*sym);
                    }
                    let end_blk = blocks[groups[g].end_idx];
                    self.breaks.push((end_blk, self.protects));
                    self.rewalk = true;
                    self.lower_stmt_seq(cx, groups[g].porch);
                    self.rewalk = false;
                    self.breaks.pop();
                }
                if !self.b.is_sealed(self.b.cur_block()) {
                    self.b.terminate(Term::Jump(blocks[i]));
                }
            }
        }
        cx.muted -= 1;

        self.b.activate(exit);
    }

    /// One case-label constant (folded / obligation / engine; diagnosed
    /// when unresolvable).
    fn case_label(&mut self, cx: &mut Cx<'_, '_>, e: &Expr, span: Span) -> Option<i64> {
        match cx.const_of(e) {
            Some(Const::Int(i)) => Some(i),
            Some(Const::Float(f)) => Some(f as i64),
            None => {
                cx.unresolved_constant(span);
                None
            }
        }
    }

    /// A variable declaration statement: the storage was pre-allocated
    /// by the function prologue scan (non-static locals); static locals
    /// get their data-section global here (the initializer expression
    /// lives in the declaration AST).
    fn declare(&mut self, cx: &mut Cx<'_, '_>, p: &Param) {
        // Unnamed declarations produce no symbol (the analysis skipped
        // them too); storage, if any, was pre-allocated positionally.
        if p.name.is_none() {
            return;
        }
        let Some(sym) = self.decl_fifo.pop_front() else {
            // Misalignment is an internal invariant violation; sema and
            // the walk visit the same declarations in the same order.
            debug_assert!(false, "declaration/symbol misalignment");
            cx.diag(
                DiagId::LoweringUnresolved,
                p.name
                    .as_ref()
                    .map(|i| i.span)
                    .unwrap_or_else(synthetic_span),
                Vec::new(),
            );
            return;
        };
        // A declaration in a sealed (unreachable) block keeps the
        // alignment queue advancing but emits nothing: its initializer
        // must not execute ahead of the block's terminator.
        if self.b.is_sealed(self.b.cur_block()) {
            return;
        }
        let is_static = matches!(
            cx.analysis.symbol(sym),
            Some(holyc_frontend::sema::Symbol::Var(v)) if v.static_
        );
        if !is_static {
            // Initializer: store into the pre-allocated slot.
            let slot = self.local_slots.get(&sym).copied();
            let (Some(idx), Some(init)) = (slot, &p.init) else {
                return;
            };
            let ty_sem = match cx.analysis.symbol(sym) {
                Some(holyc_frontend::sema::Symbol::Var(v)) => v.ty,
                _ => return,
            };
            if cx.is_big_class(ty_sem) {
                // Big-class local with an initializer: the value form
                // is the source address (a big-class call's value IS
                // its caller-side sret buffer), so the initialization
                // is a byte copy into the pre-allocated slot.
                let addr = self.local_addr(cx, idx);
                let src = self.eval(cx, init);
                let size = cx.sem_size(ty_sem).unwrap_or(0);
                self.b.emit(
                    synthetic_span(),
                    InstrKind::MemCpy {
                        dst: addr,
                        src,
                        size,
                    },
                );
                return;
            }
            let ty = cx.mir_ty(ty_sem);
            let addr = self.local_addr(cx, idx);
            let v = self.eval(cx, init);
            self.b.emit(
                synthetic_span(),
                InstrKind::Store {
                    ptr: addr,
                    val: v,
                    ty,
                },
            );
            return;
        }
        // Static local: create the data-section global (unique name).
        if self.static_globals.contains_key(&sym) {
            return; // re-declaration in a sibling block: same storage
        }
        let (ty_sem, span) = match cx.analysis.symbol(sym) {
            Some(holyc_frontend::sema::Symbol::Var(v)) => (v.ty, v.span),
            _ => return,
        };
        let ty = cx.mir_ty_or_diag(ty_sem, span);
        // The static-storage initializer lane (the same constant lane
        // as globals, including the brace-list form and its count
        // check — the reference's static locals take it too).
        let init = global_init(cx, ty_sem, p.init.as_ref(), None, span);
        let gname = format!(
            "{}$s{}",
            p.name.as_ref().map(|n| &*n.name).unwrap_or(""),
            cx.static_ctr
        );
        cx.static_ctr += 1;
        let idx = cx.module.globals.len();
        cx.module.globals.push(Global {
            name: gname.into(),
            ty,
            init,
            export: false,
            span,
        });
        self.static_globals.insert(sym, idx);
    }

    /// The address value of a local slot (the lvalue foundation for
    /// initialization, assignment, member access, and indexing).
    fn local_addr(&mut self, cx: &mut Cx<'_, '_>, idx: u32) -> Value {
        let ty = self.b.func().locals[idx as usize].ty;
        let ptr = cx.mir_ptr_mir(ty);
        self.b.emit1(
            synthetic_span(),
            ptr,
            InstrKind::StorageAddr {
                slot: StorageSlot::Local(idx),
            },
        )
    }

    /// sret return: copy the value into the caller's buffer (the sret
    /// parameter is wire position 0; its slot holds the pointer).
    fn lower_return_sret(&mut self, cx: &mut Cx<'_, '_>, v: &Expr) {
        // Big-class values evaluate to their address (call result: the
        // sret buffer; member/index/local: the storage address).
        let src = self.eval(cx, v);
        let dst = self.sret_addr();
        let size = self.sret_size(cx);
        self.b
            .emit(synthetic_span(), InstrKind::MemCpy { dst, src, size });
    }

    /// The sret buffer address (parameter 0's pointer *value*: the
    /// wire parameter spills into its storage slot, so the value is
    /// the load from the slot — the slot's own address is not the
    /// buffer).
    fn sret_addr(&mut self) -> Value {
        let pos = self.sret_param.expect("sret function");
        let ty = self.b.func().params[pos as usize].ty;
        let slot = StorageSlot::Param(pos);
        let addr = self
            .b
            .emit1(synthetic_span(), ty, InstrKind::StorageAddr { slot });
        self.b
            .emit1(synthetic_span(), ty, InstrKind::Load { ptr: addr, ty })
    }

    /// The sret copy size (bytes).
    fn sret_size(&mut self, cx: &Cx<'_, '_>) -> i64 {
        // The sret pointee size is the return type's published size.
        // The function's MIR return is void for sret functions; the
        // size is carried by the sret parameter's pointee type.
        let pos = self.sret_param.expect("sret function");
        let ty = self.b.func().params[pos as usize].ty;
        match cx.module.types.get(ty) {
            MirType::Ptr(p) => cx.module.types.size_of(*p).unwrap_or(0),
            _ => 0,
        }
    }

    /// Evaluates a condition to the `0`/`1` truth-value word (HolyC:
    /// zero/0.0 is false).
    fn eval_truthy(&mut self, cx: &mut Cx<'_, '_>, e: &Expr) -> Value {
        let v = self.eval(cx, e);
        let s = cx.sem(e);
        let float = s.as_ref().is_some_and(|s| cx.is_float(s.ty));
        let zero = if float {
            Value::Const(Const::Float(0.0))
        } else {
            Value::Const(Const::Int(0))
        };
        let kind = if float {
            CmpKind::Float
        } else {
            CmpKind::Int { signed: true }
        };
        self.b.emit1(
            synthetic_span(),
            cx.module.types.intern(MirType::Int {
                bits: 64,
                signed: false,
            }),
            InstrKind::Cmp {
                op: CmpOp::Ne,
                kind,
                lhs: v,
                rhs: zero,
            },
        )
    }
}

// ---------------------------------------------------------------------------
// Expression lowering
// ---------------------------------------------------------------------------

/// The source span of an expression, when it carries one (literals do
/// not: the parser records spans on the shaped nodes only).
fn span_of(e: &Expr) -> Option<Span> {
    match e {
        Expr::Lit(_) => None,
        Expr::Ident(i) => Some(i.span),
        Expr::Dollar { span } => Some(*span),
        Expr::Defined { span, .. } => Some(*span),
        Expr::SizeOf { span, .. } => Some(*span),
        Expr::Offset { span, .. } => Some(*span),
        Expr::Unary { span, .. } => Some(*span),
        Expr::Binary { span, .. } => Some(*span),
        Expr::Assign { span, .. } => Some(*span),
        Expr::Call { span, .. } => Some(*span),
        Expr::ImplicitCall { span, .. } => Some(*span),
        Expr::InitList { span, .. } => Some(*span),
        Expr::Index { span, .. } => Some(*span),
        Expr::Member { span, .. } => Some(*span),
        Expr::PostIncDec { span, .. } => Some(*span),
        Expr::Cast { span, .. } => Some(*span),
    }
}

impl<'m> FL<'m> {
    // -- values ------------------------------------------------------------

    /// Evaluates one expression to its word value (integer, `f64`, or
    /// pointer). Big-class values (> 8 bytes) evaluate to the address
    /// of their storage (the documented pointer form); small classes
    /// ride their word bits.
    ///
    /// Evaluation order is left-to-right; **both** operands of every
    /// binary operator (including `&&`/`||`/`^^` — HC-EXP-16a) are
    /// evaluated unconditionally, in source order, before combination.
    fn eval(&mut self, cx: &mut Cx<'_, '_>, e: &Expr) -> Value {
        let Some(s) = cx.sem(e) else {
            // Every parser-produced expression is analyzed; a miss is
            // an internal invariant violation, not a language state —
            // a controlled failure in every profile (never a silent
            // zero in release).
            debug_assert!(false, "expression without semantic resolution");
            cx.unresolved_operand(span_of(e).unwrap_or_else(synthetic_span));
            return Value::Const(Const::Int(0));
        };
        match e {
            Expr::Lit(lit) => match lit {
                ExprLit::Int(n) => Value::Const(Const::Int(*n)),
                ExprLit::Char(n) => Value::Const(Const::Int(*n)),
                ExprLit::Float(f) => Value::Const(Const::Float(*f)),
                ExprLit::Str(b) => {
                    let g = cx.intern_string(b.as_bytes());
                    self.global_addr(cx, g)
                }
            },
            Expr::Ident(id) => match s.ident {
                Some(ResolvedIdent::Var(sym)) => self.eval_var(cx, sym, s.ty),
                Some(ResolvedIdent::FloatConst) => match s.konst {
                    Some(SemConst::Float(f)) => Value::Const(Const::Float(f)),
                    _ => {
                        cx.unresolved_operand(span_of(e).unwrap_or_else(synthetic_span));
                        Value::Const(Const::Int(0))
                    }
                },
                // A function name: the paren-less call when sema
                // resolved a call shape for the statement (F23 —
                // `Dir;` calls `Dir`), otherwise the function's
                // address (the function-pointer wire).
                Some(ResolvedIdent::Fun(fun)) => {
                    let f_name = cx.analysis.functions()[fun].name.clone();
                    if let Some(holyc_frontend::sema::CallSem {
                        target: holyc_frontend::sema::CallTarget::Function(t),
                        defaulted,
                    }) = s.call
                    {
                        return self.eval_named_call(
                            cx,
                            t,
                            &[],
                            defaulted,
                            span_of(e).unwrap_or_else(synthetic_span),
                        );
                    }
                    // sema indexes its own function table (host
                    // services included); the MIR table holds bodies
                    // only, so the identity maps through the name.
                    let id = cx.func_ids.get(&*f_name).copied();
                    let void = cx.module.types.intern(MirType::Void);
                    let ptr = cx.mir_ptr_mir(void);
                    let target = match id {
                        Some(id) => CallTarget::Local(id),
                        // Bodyless target (extern/import): the
                        // declared external symbol — the embedder's
                        // symbol table resolves it. A function
                        // address is never a fabricated null. The
                        // declaration's REAL variadic marker rides
                        // the target (never a hardcoded flag), and a
                        // user-declared variadic extern's address is
                        // rejected with the same ruling as its call
                        // sites (HC-C013, owner decision): otherwise
                        // `fp = printf; fp(...)` would bypass the
                        // restriction and hand the call to the
                        // platform C ABI. The embedder host services
                        // keep the documented convention.
                        None => {
                            let variadic = cx.analysis.functions()[fun].variadic;
                            if variadic
                                && *f_name != *holyc_frontend::sema::IMPLICIT_PRINT
                                && *f_name != *holyc_frontend::sema::IMPLICIT_PUTCHARS
                            {
                                cx.diag(
                                    DiagId::VariadicExternAbi,
                                    span_of(e).unwrap_or_else(synthetic_span),
                                    vec![Arg::Text(f_name.to_string())],
                                );
                            }
                            CallTarget::Extern(f_name, variadic)
                        }
                    };
                    self.b.emit1(
                        span_of(e).unwrap_or_else(synthetic_span),
                        ptr,
                        InstrKind::FuncAddr { target },
                    )
                }
                // A class or intrinsic name in value position: sema
                // types the use `Error` (diagnosed); the placeholder
                // keeps lowering total and the diagnostic fails it.
                _ => {
                    let _ = id;
                    cx.unresolved_operand(span_of(e).unwrap_or_else(synthetic_span));
                    Value::Const(Const::Int(0))
                }
            },
            Expr::Dollar { .. } => {
                // `$$` as a value (HC-EXP-07): the patch point. The
                // capability-constrained granularity is diagnosed at
                // the use site, never silent (M0 §4.7 / V10).
                cx.diag(
                    DiagId::DollarAddressConstrained,
                    span_of(e).unwrap_or_else(synthetic_span),
                    Vec::new(),
                );
                let void = cx.module.types.intern(MirType::Void);
                let ptr = cx.mir_ptr_mir(void);
                self.b.emit1(synthetic_span(), ptr, InstrKind::PatchPoint)
            }
            Expr::Defined { .. } => match s.konst {
                Some(SemConst::Int(n)) => Value::Const(Const::Int(n)),
                _ => {
                    cx.unresolved_operand(span_of(e).unwrap_or_else(synthetic_span));
                    Value::Const(Const::Int(0))
                }
            },
            Expr::SizeOf { .. } | Expr::Offset { .. } => match cx.const_of(e) {
                Some(Const::Int(n)) => Value::Const(Const::Int(n)),
                _ => {
                    if let Some(sp) = span_of(e) {
                        cx.unresolved_constant(sp);
                    }
                    Value::Const(Const::Int(0))
                }
            },
            Expr::Unary { op, expr, .. } => self.eval_unary(cx, *op, expr, &s),
            Expr::Binary { op, lhs, rhs, .. } => self.eval_binary(cx, *op, lhs, rhs),
            Expr::Assign {
                op, target, value, ..
            } => self.eval_assign(cx, *op, target, value),
            Expr::Call {
                span, callee, args, ..
            } => self.eval_call(cx, callee, args, &s, *span),
            Expr::ImplicitCall { fmt, args, .. } => {
                // sema resolved the implicit target (Print or
                // PutChars): the format is the first argument; the call
                // path is identical.
                let mut all: Vec<Option<&Expr>> = vec![Some(fmt)];
                for a in args {
                    all.push(a.expr.as_ref());
                }
                self.eval_call_args(cx, &s, &all, span_of(e).unwrap_or_else(synthetic_span))
            }
            Expr::Index { base, index, .. } => {
                let addr = self.index_addr(cx, base, index, &s);
                if cx.is_array(s.ty) {
                    // A multidimensional row: the array-typed index
                    // result decays to its row address (the pointer
                    // representation rule — an array's value form is
                    // its storage address).
                    return addr;
                }
                let elem = match cx.store().get(s.ty) {
                    TypeDef::Array { elem, .. } => *elem,
                    TypeDef::Ptr(p) => *p,
                    _ => s.ty,
                };
                self.load_at(cx, addr, elem)
            }
            Expr::Member { base, name, .. } => {
                let m = match s.member {
                    Some(m) => m,
                    None => {
                        cx.unresolved_operand(span_of(e).unwrap_or_else(synthetic_span));
                        return Value::Const(Const::Int(0));
                    }
                };
                let addr = self.member_addr(cx, base, m.class, m.member);
                let mem_ty = match self.member_type(cx, m.class, m.member) {
                    Some(t) => t,
                    None => {
                        cx.unresolved_operand(span_of(e).unwrap_or_else(synthetic_span));
                        return Value::Const(Const::Int(0));
                    }
                };
                let _ = name;
                self.load_at(cx, addr, mem_ty)
            }
            Expr::PostIncDec {
                op, expr: target, ..
            } => self.eval_incdec(cx, *op == PostOp::Inc, false, target),
            Expr::Cast { expr: inner, .. } => {
                let v = self.eval(cx, inner);
                let inner_ty = cx.sem(inner).map(|s| s.ty).unwrap_or(s.ty);
                self.apply_cast(cx, v, inner_ty, s.ty)
            }
            Expr::InitList { .. } => {
                // Initializer lists never appear as standalone
                // expressions (declaration position only).
                cx.unresolved_operand(span_of(e).unwrap_or_else(synthetic_span));
                Value::Const(Const::Int(0))
            }
        }
    }

    /// Loads a value from an address with the declared storage type
    /// (extend-on-load; big classes stay addresses).
    fn load_at(&mut self, cx: &mut Cx<'_, '_>, addr: Value, ty_sem: TypeId) -> Value {
        if cx.is_big_class(ty_sem) {
            // The address *is* the value form.
            return addr;
        }
        let ty = cx.mir_ty(ty_sem);
        let word = cx.word_ty(ty_sem);
        self.b
            .emit1(synthetic_span(), word, InstrKind::Load { ptr: addr, ty })
    }

    /// A variable's value: loaded from its storage. Parameters load
    /// their wire slot (pointer-shaped parameters load the pointer);
    /// big-class locals/globals evaluate to their storage address.
    fn eval_var(&mut self, cx: &mut Cx<'_, '_>, sym: SymId, ty_sem: TypeId) -> Value {
        if let Some(g) = self.static_globals.get(&sym).copied() {
            let addr = self.global_addr(cx, g);
            if cx.is_array(ty_sem) {
                return addr; // decay: the global *is* the array storage
            }
            return self.load_at(cx, addr, ty_sem);
        }
        if let Some(g) = cx.global_sym.get(&sym).copied() {
            let addr = self.global_addr(cx, g);
            if cx.is_array(ty_sem) {
                return addr; // decay: the global *is* the array storage
            }
            return self.load_at(cx, addr, ty_sem);
        }
        if let Some((pos, shape)) = self.param_slots.get(&sym).copied() {
            let slot = StorageSlot::Param(pos);
            let obj_ty = self.b.func().params[pos as usize].ty;
            let ptr = cx.mir_ptr_mir(obj_ty);
            let addr = self
                .b
                .emit1(synthetic_span(), ptr, InstrKind::StorageAddr { slot });
            let load_ty = if shape {
                // Array/big-class parameters carry a pointer.
                obj_ty
            } else {
                cx.word_ty(ty_sem)
            };
            return self.b.emit1(
                synthetic_span(),
                load_ty,
                InstrKind::Load {
                    ptr: addr,
                    ty: load_ty,
                },
            );
        }
        if let Some(idx) = self.local_slots.get(&sym).copied() {
            // Array-to-pointer decay: an array variable's value form
            // is its element-0 address (the storage *is* the array);
            // every other shape loads its word.
            if cx.is_array(ty_sem) {
                return self.local_addr(cx, idx);
            }
            let addr = self.local_addr(cx, idx);
            return self.load_at(cx, addr, ty_sem);
        }
        // Unmapped symbol: internal invariant (every referenced local
        // was pre-scanned) — a controlled failure in every profile.
        debug_assert!(false, "unmapped variable symbol");
        cx.unresolved_operand(synthetic_span());
        Value::Const(Const::Int(0))
    }

    /// The address of a global.
    fn global_addr(&mut self, cx: &mut Cx<'_, '_>, g: usize) -> Value {
        let ty = cx.module.globals[g].ty;
        let ptr = cx.mir_ptr_mir(ty);
        self.b
            .emit1(synthetic_span(), ptr, InstrKind::GlobalAddr { index: g })
    }

    // -- addresses ---------------------------------------------------------

    /// Address-of / lvalue-address materialization.
    fn address_of(&mut self, cx: &mut Cx<'_, '_>, e: &Expr) -> Option<Value> {
        let s = cx.sem(e)?;
        match e {
            Expr::Ident(_) => match s.ident? {
                ResolvedIdent::Var(sym) => Some(self.var_addr(cx, sym)),
                // sema diagnosed `AddrOfExternFun`.
                _ => None,
            },
            Expr::Member { base, .. } => {
                let m = s.member?;
                Some(self.member_addr(cx, base, m.class, m.member))
            }
            Expr::Index { base, index, .. } => Some(self.index_addr(cx, base, index, &s)),
            Expr::Unary {
                op: UnOp::Deref,
                expr,
                ..
            } => Some(self.eval(cx, expr)),
            _ => None,
        }
    }

    /// A variable's lvalue address.
    fn var_addr(&mut self, cx: &mut Cx<'_, '_>, sym: SymId) -> Value {
        if let Some(g) = self.static_globals.get(&sym).copied() {
            return self.global_addr(cx, g);
        }
        if let Some(g) = cx.global_sym.get(&sym).copied() {
            return self.global_addr(cx, g);
        }
        if let Some((pos, _)) = self.param_slots.get(&sym).copied() {
            let slot = StorageSlot::Param(pos);
            let obj_ty = self.b.func().params[pos as usize].ty;
            let ptr = cx.mir_ptr_mir(obj_ty);
            return self
                .b
                .emit1(synthetic_span(), ptr, InstrKind::StorageAddr { slot });
        }
        if let Some(idx) = self.local_slots.get(&sym).copied() {
            return self.local_addr(cx, idx);
        }
        debug_assert!(false, "unmapped variable symbol");
        cx.unresolved_operand(synthetic_span());
        Value::Const(Const::Int(0))
    }

    /// The object-address foundation for member/index bases — the one
    /// consistent rule: a base whose storage holds a *pointer* (a
    /// pointer-typed variable, or an array/big-class parameter whose
    /// wire slot carries the element pointer) contributes its pointer
    /// **value**; array and object storages contribute their address
    /// (an array's storage decays to its element-0 address); other
    /// expressions evaluate (a big-class call result is already the
    /// sret pointer).
    fn base_addr(&mut self, cx: &mut Cx<'_, '_>, base: &Expr) -> Value {
        if let Some(s) = cx.sem(base)
            && let Some(ResolvedIdent::Var(sym)) = s.ident
        {
            if self.param_slots.get(&sym).is_some_and(|&(_, shape)| shape) {
                return self.eval(cx, base);
            }
            if matches!(cx.store().get(s.ty), TypeDef::Ptr(_)) {
                // A pointer variable: the member/index goes through
                // the pointer value, never the pointer's own storage.
                return self.eval(cx, base);
            }
            return self.var_addr(cx, sym);
        }
        self.eval(cx, base)
    }

    /// Member address: base object address + published offset.
    fn member_addr(
        &mut self,
        cx: &mut Cx<'_, '_>,
        base: &Expr,
        class_id: holyc_frontend::sema::ClassId,
        member_idx: usize,
    ) -> Value {
        let base_addr = self.base_addr(cx, base);
        // The published offset — gated: a deferred or erroneous layout
        // is diagnosed, never read provisionally.
        let off = cx
            .store()
            .class(class_id)
            .and_then(|ci| ci.member_offset_idx(member_idx));
        let off = match off {
            Some(o) => o,
            None => {
                if let Some(sp) = span_of(base) {
                    cx.unresolved_constant(sp);
                }
                0
            }
        };
        self.ptr_add_const(cx, base_addr, off)
    }

    /// The declared semantic type of a class member (the class record's
    /// member table; `None` when the record or member is absent — an
    /// internal invariant, already diagnosed upstream).
    fn member_type(
        &self,
        cx: &Cx<'_, '_>,
        class_id: holyc_frontend::sema::ClassId,
        member_idx: usize,
    ) -> Option<TypeId> {
        cx.store()
            .class(class_id)
            .and_then(|ci| ci.members.get(member_idx))
            .map(|m| m.ty)
    }

    /// Index address: base pointer + index × element size (the scaling
    /// factor is a semantic fact computed here).
    fn index_addr(&mut self, cx: &mut Cx<'_, '_>, base: &Expr, index: &Expr, s: &Sem) -> Value {
        // The stride is the *base's* element size — for a
        // multidimensional array that is the whole row's size, not the
        // innermost element's (the row is what the index steps over).
        let elem_size = match cx.sem(base).map(|b| cx.store().get(b.ty)) {
            Some(TypeDef::Array { elem, .. }) => cx.elem_size_semantic(*elem),
            Some(TypeDef::Ptr(p)) => cx.elem_size_semantic(*p),
            _ => {
                let elem = match cx.store().get(s.ty) {
                    TypeDef::Array { elem, .. } => *elem,
                    TypeDef::Ptr(p) => *p,
                    _ => s.ty,
                };
                cx.elem_size_semantic(elem)
            }
        };
        let base_ptr = self.base_addr(cx, base);
        let idx = self.eval(cx, index);
        let off = self.scale(cx, idx, elem_size);
        self.ptr_add(cx, base_ptr, off)
    }

    /// Pointer + byte displacement.
    fn ptr_add(&mut self, cx: &mut Cx<'_, '_>, ptr: Value, off: Value) -> Value {
        let ty = self.value_ptr_ty(cx, ptr);
        self.b.emit1(
            synthetic_span(),
            ty,
            InstrKind::PtrBin {
                op: PtrBinOp::Add,
                ptr,
                off,
            },
        )
    }

    /// Pointer + constant displacement.
    fn ptr_add_const(&mut self, cx: &mut Cx<'_, '_>, ptr: Value, off: i64) -> Value {
        let ty = self.value_ptr_ty(cx, ptr);
        self.b.emit1(
            synthetic_span(),
            ty,
            InstrKind::PtrBin {
                op: PtrBinOp::Add,
                ptr,
                off: Value::Const(Const::Int(off)),
            },
        )
    }

    /// The pointer type carried by a pointer value: address values
    /// always come from address instructions whose register type is the
    /// pointer type (a constant pointer never reaches pointer
    /// arithmetic; the void-pointer fallback keeps the type table
    /// valid for that impossible shape).
    fn value_ptr_ty(&mut self, cx: &mut Cx<'_, '_>, v: Value) -> crate::ty::TyId {
        if let Value::Reg(r) = v {
            return self.b.func().vregs[r.index() as usize].1;
        }
        let void = cx.module.types.intern(MirType::Void);
        cx.mir_ptr_mir(void)
    }

    /// Integer × element-size scaling for pointer arithmetic.
    fn scale(&mut self, cx: &mut Cx<'_, '_>, v: Value, elem: i64) -> Value {
        if elem == 1 {
            return v;
        }
        let w = cx.module.types.intern(MirType::Int {
            bits: 64,
            signed: true,
        });
        self.b.emit1(
            synthetic_span(),
            w,
            InstrKind::IntBin {
                op: IntBinOp::Mul,
                signed: true,
                lhs: v,
                rhs: Value::Const(Const::Int(elem)),
            },
        )
    }

    // -- operators ---------------------------------------------------------

    /// Unary operations.
    fn eval_unary(&mut self, cx: &mut Cx<'_, '_>, op: UnOp, e: &Expr, s: &Sem) -> Value {
        match op {
            UnOp::Not => {
                let v = self.eval(cx, e);
                self.zero_cmp(cx, v, cx.is_float(s.ty), cx.is_signed(s.ty), CmpOp::Eq)
            }
            UnOp::Plus => self.eval(cx, e),
            UnOp::Neg => {
                let v = self.eval(cx, e);
                if cx.is_float(s.ty) {
                    let f64t = cx.module.types.intern(MirType::F64);
                    self.b.emit1(
                        synthetic_span(),
                        f64t,
                        InstrKind::FloatBin {
                            op: FloatBinOp::Sub,
                            lhs: Value::Const(Const::Float(0.0)),
                            rhs: v,
                        },
                    )
                } else {
                    let signed = cx.is_signed(s.ty);
                    let w = cx.module.types.intern(MirType::Int { bits: 64, signed });
                    self.b.emit1(
                        synthetic_span(),
                        w,
                        InstrKind::IntBin {
                            op: IntBinOp::Sub,
                            signed,
                            lhs: Value::Const(Const::Int(0)),
                            rhs: v,
                        },
                    )
                }
            }
            UnOp::BCompl => {
                let v = self.eval(cx, e);
                let signed = cx.is_signed(s.ty);
                let w = cx.module.types.intern(MirType::Int { bits: 64, signed });
                self.b.emit1(
                    synthetic_span(),
                    w,
                    InstrKind::IntBin {
                        op: IntBinOp::Xor,
                        signed,
                        lhs: v,
                        rhs: Value::Const(Const::Int(-1)),
                    },
                )
            }
            UnOp::Deref => {
                // `*p`: the pointer value is the address; a funptr
                // dereference yields the function-pointer value itself
                // (the indirect-call callee form).
                let v = self.eval(cx, e);
                if matches!(cx.store().get(s.ty), TypeDef::FunPtr { .. }) {
                    return v;
                }
                let inner = cx.pointee(s.ty);
                self.load_at(cx, v, inner)
            }
            UnOp::Addr => match self.address_of(cx, e) {
                Some(a) => a,
                None => {
                    // sema diagnosed `NotAddressable`/`AddrOfExternFun`.
                    cx.unresolved_operand(span_of(e).unwrap_or_else(synthetic_span));
                    Value::Const(Const::Int(0))
                }
            },
            UnOp::PreInc => self.eval_incdec(cx, true, true, e),
            UnOp::PreDec => self.eval_incdec(cx, false, true, e),
        }
    }

    /// A comparison against zero in an explicit domain (`!`,
    /// conditions, truthiness combination).
    fn zero_cmp(
        &mut self,
        cx: &mut Cx<'_, '_>,
        v: Value,
        float: bool,
        signed: bool,
        op: CmpOp,
    ) -> Value {
        let zero = if float {
            Value::Const(Const::Float(0.0))
        } else {
            Value::Const(Const::Int(0))
        };
        let kind = if float {
            CmpKind::Float
        } else {
            CmpKind::Int { signed }
        };
        let u64t = cx.module.types.intern(MirType::Int {
            bits: 64,
            signed: false,
        });
        self.b.emit1(
            synthetic_span(),
            u64t,
            InstrKind::Cmp {
                op,
                kind,
                lhs: v,
                rhs: zero,
            },
        )
    }

    /// The domain of a binary/comparison operation, from the operand
    /// types: float if either operand is float (the analyzer's result
    /// rule); otherwise the integer domain with the *left* operand's
    /// signedness (the analyzer's result-type rule — `l.ty` drives).
    fn binary_domain(&self, cx: &Cx<'_, '_>, lhs: Option<&Sem>, rhs: Option<&Sem>) -> (bool, bool) {
        let float =
            lhs.is_some_and(|s| cx.is_float(s.ty)) || rhs.is_some_and(|s| cx.is_float(s.ty));
        let signed = lhs.is_none_or(|s| cx.is_signed(s.ty));
        (float, signed)
    }

    /// Binary operations (HC-EXP-16a: both operands always evaluate,
    /// left to right).
    fn eval_binary(&mut self, cx: &mut Cx<'_, '_>, op: BinOp, lhs: &Expr, rhs: &Expr) -> Value {
        // Operand evaluations, strictly left to right, both always.
        let ls = cx.sem(lhs);
        let lv = self.eval(cx, lhs);
        let rs = cx.sem(rhs);
        let rv = self.eval(cx, rhs);

        // Pointer arithmetic and difference. An array-typed operand
        // participates in its decayed form (the element-0 address), so
        // it rides the pointer domain with its element stride (the M3
        // audit's pointer-representation rule: an array's value form is
        // its storage address).
        let ptr_elem = |s: &Sem| -> Option<i64> {
            let ty = cx.store().get(s.ty);
            if matches!(ty, TypeDef::Ptr(_)) {
                Some(cx.elem_size_semantic(cx.pointee(s.ty)))
            } else if let TypeDef::Array { elem, .. } = ty {
                Some(cx.elem_size_semantic(*elem))
            } else {
                None
            }
        };
        let lhs_ptr = ls.as_ref().and_then(ptr_elem);
        let rhs_ptr = rs.as_ref().and_then(ptr_elem);
        // Element-unit conversion rules (the reference's `PrsAddOp`,
        // byte-identical across TempleOS/ZealOS):
        // - Addition scales in both operand directions (a scalar offset
        //   carries element units).
        // - Subtraction converts to element units **only** for
        //   pointer−pointer; a scalar-mixed subtraction is the raw
        //   word path in the reference too (address-embedded result,
        //   no element conversion) — it falls through to integer
        //   arithmetic below (M3 backlog F-A / O-4).
        match (op, lhs_ptr, rhs_ptr) {
            (BinOp::Add, Some(elem), None) => {
                let off = self.scale(cx, rv, elem);
                return self.ptr_bin_op(cx, true, lv, off);
            }
            (BinOp::Add, None, Some(elem)) => {
                let off = self.scale(cx, lv, elem);
                return self.ptr_bin_op(cx, true, rv, off);
            }
            (BinOp::Sub, Some(elem), Some(_)) => {
                let w = cx.module.types.intern(MirType::Int {
                    bits: 64,
                    signed: true,
                });
                return self.b.emit1(
                    synthetic_span(),
                    w,
                    InstrKind::PtrDiff {
                        lhs: lv,
                        rhs: rv,
                        elem_size: elem,
                    },
                );
            }
            _ => {}
        }

        let (float, signed) = self.binary_domain(cx, ls.as_ref(), rs.as_ref());

        // Comparisons.
        let cmp = match op {
            BinOp::EquEqu => Some(CmpOp::Eq),
            BinOp::NotEqu => Some(CmpOp::Ne),
            BinOp::Less => Some(CmpOp::Lt),
            BinOp::Greater => Some(CmpOp::Gt),
            BinOp::LessEqu => Some(CmpOp::Le),
            BinOp::GreaterEqu => Some(CmpOp::Ge),
            _ => None,
        };
        if let Some(cop) = cmp {
            // Mixed integer/float comparison: the integer operand
            // converts to the float domain first (the analyzer's result
            // rule drives the domain).
            let (lv, rv) = if float {
                (
                    self.as_f64(cx, lv, ls.as_ref().map(|s| s.ty)),
                    self.as_f64(cx, rv, rs.as_ref().map(|s| s.ty)),
                )
            } else {
                (lv, rv)
            };
            let kind = if float {
                CmpKind::Float
            } else if lhs_ptr.is_some() || rhs_ptr.is_some() {
                CmpKind::Ptr
            } else {
                CmpKind::Int { signed }
            };
            let u64t = cx.module.types.intern(MirType::Int {
                bits: 64,
                signed: false,
            });
            return self.b.emit1(
                synthetic_span(),
                u64t,
                InstrKind::Cmp {
                    op: cop,
                    kind,
                    lhs: lv,
                    rhs: rv,
                },
            );
        }

        // Logical operators — HC-EXP-16a: **non-short-circuit**. Both
        // operand values are already evaluated (above); the combination
        // observes both unconditionally. No branch shortcut may ever be
        // introduced here.
        match op {
            BinOp::AndAnd | BinOp::OrOr | BinOp::XorXor => {
                // Each operand's truth bit comes from its own domain.
                let lt = self.zero_cmp(
                    cx,
                    lv,
                    ls.as_ref().is_some_and(|s| cx.is_float(s.ty)),
                    ls.as_ref().is_none_or(|s| cx.is_signed(s.ty)),
                    CmpOp::Ne,
                );
                let rt = self.zero_cmp(
                    cx,
                    rv,
                    rs.as_ref().is_some_and(|s| cx.is_float(s.ty)),
                    rs.as_ref().is_none_or(|s| cx.is_signed(s.ty)),
                    CmpOp::Ne,
                );
                // Per-operator combination of the two truth bits:
                // `&&` ANDs, `||` ORs, and `^^` is the logical XOR
                // (the reference runtime lane — `BackB.HC` `ICXorXor`
                // XORs the `!= 0` bits; the earlier XNOR form was the
                // M3 audit's F-01).
                let iop = match op {
                    BinOp::AndAnd => IntBinOp::And,
                    BinOp::OrOr => IntBinOp::Or,
                    _ => IntBinOp::Xor,
                };
                let w = cx.module.types.intern(MirType::Int {
                    bits: 64,
                    signed: false,
                });
                let t = self.b.emit1(
                    synthetic_span(),
                    w,
                    InstrKind::IntBin {
                        op: iop,
                        signed: false,
                        lhs: lt,
                        rhs: rt,
                    },
                );
                return t;
            }
            _ => {}
        }

        // Power.
        if op == BinOp::Pow {
            if float {
                return self.pow_float(cx, lv, rv);
            }
            return self.pow_int(cx, lv, rv, signed);
        }

        // Arithmetic.
        if float {
            let fop = match op {
                BinOp::Add => FloatBinOp::Add,
                BinOp::Sub => FloatBinOp::Sub,
                BinOp::Mul => FloatBinOp::Mul,
                BinOp::Div => FloatBinOp::Div,
                _ => {
                    // The operator does not exist in the float domain
                    // (e.g. `%` on floats): sema typed the expression
                    // but the operation is inapplicable — a controlled
                    // failure, never a silent zero.
                    let sp = span_of(rhs).unwrap_or_else(synthetic_span);
                    cx.unresolved_operand(sp);
                    return Value::Const(Const::Int(0));
                }
            };
            // Mixed integer/float arithmetic: an integer operand
            // converts to the float domain first (the analyzer's
            // result-type rule puts the expression in the float
            // domain; the value model carries 64-bit words).
            let lv = self.as_f64(cx, lv, ls.as_ref().map(|s| s.ty));
            let rv = self.as_f64(cx, rv, rs.as_ref().map(|s| s.ty));
            let f64t = cx.module.types.intern(MirType::F64);
            return self.b.emit1(
                synthetic_span(),
                f64t,
                InstrKind::FloatBin {
                    op: fop,
                    lhs: lv,
                    rhs: rv,
                },
            );
        }
        let iop = match op {
            BinOp::Add => IntBinOp::Add,
            BinOp::Sub => IntBinOp::Sub,
            BinOp::Mul => IntBinOp::Mul,
            BinOp::Div => IntBinOp::Div,
            BinOp::Mod => IntBinOp::Rem,
            BinOp::BitAnd => IntBinOp::And,
            BinOp::Or => IntBinOp::Or,
            BinOp::Xor => IntBinOp::Xor,
            BinOp::Shl => IntBinOp::Shl,
            BinOp::Shr => IntBinOp::Shr,
            _ => return Value::Const(Const::Int(0)),
        };
        let w = cx.module.types.intern(MirType::Int { bits: 64, signed });
        self.b.emit1(
            synthetic_span(),
            w,
            InstrKind::IntBin {
                op: iop,
                signed,
                lhs: lv,
                rhs: rv,
            },
        )
    }

    /// Coerces one operand into the float domain: an integer constant
    /// folds at compile time; an integer register converts with its
    /// **own** declared signedness (not the result domain's); a float
    /// value passes through unchanged.
    fn as_f64(&mut self, cx: &mut Cx<'_, '_>, v: Value, ty: Option<TypeId>) -> Value {
        match v {
            Value::Const(Const::Int(i)) => Value::Const(Const::Float(i as f64)),
            other => {
                let signed = ty.is_none_or(|t| cx.is_signed(t));
                let is_float = ty.is_some_and(|t| cx.is_float(t));
                if is_float {
                    return other;
                }
                let f64t = cx.module.types.intern(MirType::F64);
                self.b.emit1(
                    synthetic_span(),
                    f64t,
                    InstrKind::Conv {
                        op: if signed { ConvOp::STof } else { ConvOp::UTof },
                        val: other,
                    },
                )
            }
        }
    }

    /// Pointer ± displacement.
    fn ptr_bin_op(&mut self, cx: &mut Cx<'_, '_>, add: bool, ptr: Value, off: Value) -> Value {
        let ty = self.value_ptr_ty(cx, ptr);
        self.b.emit1(
            synthetic_span(),
            ty,
            InstrKind::PtrBin {
                op: if add { PtrBinOp::Add } else { PtrBinOp::Sub },
                ptr,
                off,
            },
        )
    }

    /// Emits the exit-edge untry calls: leaving `count` protected
    /// regions pops that many innermost handlers (each `hc_untry` pops
    /// exactly one), so no installed handler outlives its region.
    fn untry_exit(&mut self, span: Span, count: u32) {
        for _ in 0..count {
            self.b.emit(
                span,
                InstrKind::Call {
                    target: CallTarget::Extern(HC_UNTRY.into(), false),
                    args: Vec::new(),
                    sret: None,
                },
            );
        }
    }

    /// Lowers `try body catch` — the reference's protected-region shape
    /// (`PrsTryBlk`), adapted to the marker-return runtime contract
    /// (HC-STM-12…15):
    ///
    /// ```text
    ///        m = hc_try_begin()
    ///        branch m != 0 -> catch, else -> body
    ///  body: <body>; fall-through -> untry
    /// untry: hc_untry(); -> after
    /// catch: <catch>; Return   (a caught exception terminates the
    ///                            enclosing function — the reference's
    ///                            catch ends in RET)
    /// after:
    /// ```
    ///
    /// The body lowers with the protection depth raised (its exit edges
    /// untry); the catch lane lowers under the *outer* protection (this
    /// region's handler was popped at throw-selection time).
    fn lower_try(&mut self, cx: &mut Cx<'_, '_>, body: &Stmt, catch: &Stmt, span: Span) {
        let try_b = self.b.reserve_block();
        let catch_b = self.b.reserve_block();
        let untry_b = self.b.reserve_block();
        let after_b = self.b.reserve_block();

        let i64t = ty_i64(&mut cx.module.types);
        let m = self.b.emit1(
            span,
            i64t,
            InstrKind::Call {
                target: CallTarget::Extern(HC_TRY_BEGIN.into(), false),
                args: Vec::new(),
                sret: None,
            },
        );
        self.b.terminate(Term::Branch {
            cond: m,
            then: catch_b,
            els: try_b,
        });

        // The protected body: one more handler installed on this path.
        self.protects += 1;
        self.b.activate(try_b);
        self.lower_stmt(cx, body);
        if !self.b.is_sealed(self.b.cur_block()) {
            self.b.terminate(Term::Jump(untry_b));
        }
        self.protects -= 1;

        // Normal-exit edge: pop the handler before leaving the region.
        self.b.activate(untry_b);
        self.untry_exit(span, 1);
        self.b.terminate(Term::Jump(after_b));

        // Catch lane (outer protection): the reference's catch ends in
        // RET — a caught exception terminates the enclosing function.
        // A word-returning function returns the zero word (the
        // reference leaves the register undefined; zero is the
        // deterministic stand-in, and the codegen contract requires a
        // signature-matching return).
        self.b.activate(catch_b);
        self.lower_stmt(cx, catch);
        if !self.b.is_sealed(self.b.cur_block()) {
            let ret = self.b.func().ret;
            let val = if matches!(cx.module.types.get(ret), MirType::Void) {
                None
            } else {
                Some(Value::Const(Const::Int(0)))
            };
            self.b.terminate(Term::Return { val });
        }

        self.b.activate(after_b);
    }

    /// Float power: the host's C `pow` (recorded host service).
    fn pow_float(&mut self, cx: &mut Cx<'_, '_>, a: Value, b: Value) -> Value {
        let f64t = cx.module.types.intern(MirType::F64);
        let args = vec![(a, f64t), (b, f64t)];
        let res = cx.module.types.intern(MirType::F64);
        self.b.emit1(
            synthetic_span(),
            res,
            InstrKind::Call {
                target: CallTarget::Extern(HOST_POW.into(), false),
                args,
                sret: None,
            },
        )
    }

    /// Integer power: a wrapping repeated-multiplication loop with
    /// `count = max(exponent, 0)` (recorded permissive rule: the empty
    /// product `1` for negative exponents; the analyzer refuses to fold
    /// them). The loop-carried state lives in hidden frame locals (the
    /// IR has no phi nodes — cross-block mutable state is storage by
    /// design).
    fn pow_int(&mut self, cx: &mut Cx<'_, '_>, a: Value, b: Value, signed: bool) -> Value {
        let w = cx.module.types.intern(MirType::Int { bits: 64, signed });
        // Hidden counter and accumulator locals.
        let cnt_idx = self.b.func().locals.len() as u32;
        self.b.add_local("$powcnt".into(), w, synthetic_span());
        let acc_idx = self.b.func().locals.len() as u32;
        self.b.add_local("$powacc".into(), w, synthetic_span());
        let caddr = self.local_addr(cx, cnt_idx);
        let aaddr = self.local_addr(cx, acc_idx);
        // acc = 1.
        self.b.emit(
            synthetic_span(),
            InstrKind::Store {
                ptr: aaddr,
                val: Value::Const(Const::Int(1)),
                ty: w,
            },
        );
        // counter = max(b, 0).
        let neg = self.b.emit1(
            synthetic_span(),
            cx.module.types.intern(MirType::Int {
                bits: 64,
                signed: false,
            }),
            InstrKind::Cmp {
                op: CmpOp::Lt,
                kind: CmpKind::Int { signed: true },
                lhs: b,
                rhs: Value::Const(Const::Int(0)),
            },
        );
        let nb = self.b.new_block();
        let pb = self.b.new_block();
        let sd = self.b.new_block();
        self.b.terminate(Term::Branch {
            cond: neg,
            then: nb,
            els: pb,
        });
        self.b.activate(nb);
        self.b.emit(
            synthetic_span(),
            InstrKind::Store {
                ptr: caddr,
                val: Value::Const(Const::Int(0)),
                ty: w,
            },
        );
        self.b.terminate(Term::Jump(sd));
        self.b.activate(pb);
        self.b.emit(
            synthetic_span(),
            InstrKind::Store {
                ptr: caddr,
                val: b,
                ty: w,
            },
        );
        self.b.terminate(Term::Jump(sd));
        self.b.activate(sd);
        // Loop: while counter != 0 { acc *= a; counter -= 1; }
        let header = self.b.new_block();
        self.b.terminate(Term::Jump(header));
        self.b.activate(header);
        let cval = self
            .b
            .emit1(synthetic_span(), w, InstrKind::Load { ptr: caddr, ty: w });
        let cond = self.b.emit1(
            synthetic_span(),
            cx.module.types.intern(MirType::Int {
                bits: 64,
                signed: false,
            }),
            InstrKind::Cmp {
                op: CmpOp::Ne,
                kind: CmpKind::Int { signed: true },
                lhs: cval,
                rhs: Value::Const(Const::Int(0)),
            },
        );
        let body = self.b.new_block();
        let done = self.b.new_block();
        self.b.terminate(Term::Branch {
            cond,
            then: body,
            els: done,
        });
        self.b.activate(body);
        let av = self
            .b
            .emit1(synthetic_span(), w, InstrKind::Load { ptr: aaddr, ty: w });
        let nv = self.b.emit1(
            synthetic_span(),
            w,
            InstrKind::IntBin {
                op: IntBinOp::Mul,
                signed,
                lhs: av,
                rhs: a,
            },
        );
        self.b.emit(
            synthetic_span(),
            InstrKind::Store {
                ptr: aaddr,
                val: nv,
                ty: w,
            },
        );
        let cv = self
            .b
            .emit1(synthetic_span(), w, InstrKind::Load { ptr: caddr, ty: w });
        let cv1 = self.b.emit1(
            synthetic_span(),
            w,
            InstrKind::IntBin {
                op: IntBinOp::Sub,
                signed: true,
                lhs: cv,
                rhs: Value::Const(Const::Int(1)),
            },
        );
        self.b.emit(
            synthetic_span(),
            InstrKind::Store {
                ptr: caddr,
                val: cv1,
                ty: w,
            },
        );
        self.b.terminate(Term::Jump(header));
        self.b.activate(done);
        self.b
            .emit1(synthetic_span(), w, InstrKind::Load { ptr: aaddr, ty: w })
    }

    /// Prefix/postfix increment/decrement.
    fn eval_incdec(&mut self, cx: &mut Cx<'_, '_>, inc: bool, prefix: bool, e: &Expr) -> Value {
        let s = match cx.sem(e) {
            Some(s) => s,
            None => return Value::Const(Const::Int(0)),
        };
        let addr = match self.address_of(cx, e) {
            Some(a) => a,
            None => {
                // sema diagnosed `NotAssignable`.
                return self.eval(cx, e);
            }
        };
        let ty_sem = s.ty;
        let store_ty = cx.mir_ty(ty_sem);
        let word = cx.word_ty(ty_sem);
        let cur = self.b.emit1(
            synthetic_span(),
            word,
            InstrKind::Load {
                ptr: addr,
                ty: store_ty,
            },
        );
        let one = if cx.is_float(ty_sem) {
            Value::Const(Const::Float(1.0))
        } else {
            Value::Const(Const::Int(1))
        };
        let new = if cx.is_float(ty_sem) {
            let f64t = cx.module.types.intern(MirType::F64);
            self.b.emit1(
                synthetic_span(),
                f64t,
                InstrKind::FloatBin {
                    op: if inc {
                        FloatBinOp::Add
                    } else {
                        FloatBinOp::Sub
                    },
                    lhs: cur,
                    rhs: one,
                },
            )
        } else {
            let signed = cx.is_signed(ty_sem);
            let w = cx.module.types.intern(MirType::Int { bits: 64, signed });
            self.b.emit1(
                synthetic_span(),
                w,
                InstrKind::IntBin {
                    op: if inc { IntBinOp::Add } else { IntBinOp::Sub },
                    signed,
                    lhs: cur,
                    rhs: one,
                },
            )
        };
        self.b.emit(
            synthetic_span(),
            InstrKind::Store {
                ptr: addr,
                val: new,
                ty: store_ty,
            },
        );
        if prefix { new } else { cur }
    }

    /// The postfix cast (`value (Type)`).
    fn apply_cast(&mut self, cx: &mut Cx<'_, '_>, v: Value, from: TypeId, to: TypeId) -> Value {
        let from_float = cx.is_float(from);
        let to_float = cx.is_float(to);
        let from_class = matches!(cx.store().get(from), TypeDef::Class(_));
        let to_class = matches!(cx.store().get(to), TypeDef::Class(_));
        let (op, res) = if from_float && !to_float {
            (
                ConvOp::FToS,
                cx.module.types.intern(MirType::Int {
                    bits: 64,
                    signed: cx.is_signed(to),
                }),
            )
        } else if !from_float && to_float {
            (
                if cx.is_signed(from) {
                    ConvOp::STof
                } else {
                    ConvOp::UTof
                },
                cx.module.types.intern(MirType::F64),
            )
        } else if from_class != to_class && (from_class || to_class) {
            // Class ↔ integer reinterpretation: the word bits.
            (
                ConvOp::Bitcast,
                cx.word_ty(if from_class { to } else { from }),
            )
        } else {
            // Integer ↔ integer and same-domain casts are the value
            // model's no-ops: widths materialize at stores and loads.
            return v;
        };
        self.b
            .emit1(synthetic_span(), res, InstrKind::Conv { op, val: v })
    }
}

// ---------------------------------------------------------------------------
// Assignment and calls
// ---------------------------------------------------------------------------

impl<'m> FL<'m> {
    /// Assignment (`=` and the compound forms).
    ///
    /// Evaluation order: the target's lvalue address first (a call in
    /// the target runs there), then the value operand, then the
    /// combination — both operands always evaluate (HC-EXP-16a). The
    /// store truncates to the target's declared width.
    fn eval_assign(
        &mut self,
        cx: &mut Cx<'_, '_>,
        op: AssignOp,
        target: &Expr,
        value: &Expr,
    ) -> Value {
        let ts = match cx.sem(target) {
            Some(s) => s,
            None => return Value::Const(Const::Int(0)),
        };
        let addr = match self.address_of(cx, target) {
            Some(a) => a,
            None => {
                // sema diagnosed `NotAssignable`.
                return self.eval(cx, value);
            }
        };
        // Big-class assignment: byte copy between storages; the value
        // form is the source address.
        if cx.is_big_class(ts.ty) {
            let src = self.eval(cx, value);
            let size = cx.sem_size(ts.ty).unwrap_or(0);
            self.b.emit(
                synthetic_span(),
                InstrKind::MemCpy {
                    dst: addr,
                    src,
                    size,
                },
            );
            return src;
        }
        let vs = cx.sem(value);
        let rv = self.eval(cx, value);
        let new = if op == AssignOp::Equ {
            rv
        } else {
            // Compound form: the target's current value participates.
            let store_ty = cx.mir_ty(ts.ty);
            let cur = self.b.emit1(
                synthetic_span(),
                store_ty,
                InstrKind::Load {
                    ptr: addr,
                    ty: store_ty,
                },
            );
            self.compound_binop(cx, op, cur, rv, ts.ty, vs.as_ref().map(|s| s.ty))
        };
        let new = self.apply_cast(cx, new, vs.map_or(ts.ty, |s| s.ty), ts.ty);
        let store_ty = cx.mir_ty(ts.ty);
        self.b.emit(
            synthetic_span(),
            InstrKind::Store {
                ptr: addr,
                val: new,
                ty: store_ty,
            },
        );
        new
    }

    /// The arithmetic/bitwise combination of a compound assignment, in
    /// the target's evaluation domain.
    fn compound_binop(
        &mut self,
        cx: &mut Cx<'_, '_>,
        op: AssignOp,
        cur: Value,
        rhs: Value,
        target_ty: TypeId,
        rhs_ty: Option<TypeId>,
    ) -> Value {
        let float = cx.is_float(target_ty) || rhs_ty.is_some_and(|t| cx.is_float(t));
        if float {
            let fop = match op {
                AssignOp::Add => FloatBinOp::Add,
                AssignOp::Sub => FloatBinOp::Sub,
                AssignOp::Mul => FloatBinOp::Mul,
                AssignOp::Div => FloatBinOp::Div,
                _ => return rhs, // non-numeric compound form: diagnosed upstream
            };
            // Mixed integer/float compound form: each operand enters
            // the float domain through its own signedness.
            let cur = self.as_f64(cx, cur, Some(target_ty));
            let rhs = self.as_f64(cx, rhs, rhs_ty);
            let f64t = cx.module.types.intern(MirType::F64);
            return self.b.emit1(
                synthetic_span(),
                f64t,
                InstrKind::FloatBin {
                    op: fop,
                    lhs: cur,
                    rhs,
                },
            );
        }
        let signed = cx.is_signed(target_ty);
        let iop = match op {
            AssignOp::Add => IntBinOp::Add,
            AssignOp::Sub => IntBinOp::Sub,
            AssignOp::Mul => IntBinOp::Mul,
            AssignOp::Div => IntBinOp::Div,
            AssignOp::Mod => IntBinOp::Rem,
            AssignOp::BitAnd => IntBinOp::And,
            AssignOp::Or => IntBinOp::Or,
            AssignOp::Xor => IntBinOp::Xor,
            AssignOp::Shl => IntBinOp::Shl,
            AssignOp::Shr => IntBinOp::Shr,
            AssignOp::Equ => unreachable!("Equ handled by the caller"),
        };
        let w = cx.module.types.intern(MirType::Int { bits: 64, signed });
        self.b.emit1(
            synthetic_span(),
            w,
            InstrKind::IntBin {
                op: iop,
                signed,
                lhs: cur,
                rhs,
            },
        )
    }

    /// The base type name with pointer stars stripped (the `lastclass`
    /// convention): a class yields its class name, a builtin yields its
    /// builtin name (`I64i`, `U8`, …), and unnamed shapes yield `""`.
    fn base_type_name(&self, cx: &Cx<'_, '_>, ty: TypeId) -> String {
        let mut t = ty;
        let mut seen = 0;
        loop {
            seen += 1;
            if seen > 16 {
                return String::new();
            }
            match cx.store().get(t) {
                TypeDef::Ptr(p) => t = *p,
                TypeDef::Class(cid) => {
                    return cx
                        .store()
                        .class(*cid)
                        .map(|c| c.name.to_string())
                        .unwrap_or_default();
                }
                TypeDef::Builtin(i) => {
                    return holyc_frontend::sema::BUILTIN_TYPES[*i as usize]
                        .name
                        .to_string();
                }
                _ => return String::new(),
            }
        }
    }

    /// A call expression: dispatch on the resolved call target.
    fn eval_call(
        &mut self,
        cx: &mut Cx<'_, '_>,
        callee: &Expr,
        args: &[ast::Arg],
        s: &Sem,
        call_span: Span,
    ) -> Value {
        let cs = match s.call.clone() {
            Some(c) => c,
            None => {
                // sema diagnosed the call shape; keep lowering total.
                for a in args {
                    if let Some(e) = &a.expr {
                        self.eval(cx, e);
                    }
                }
                return Value::Const(Const::Int(0));
            }
        };
        match cs.target {
            SemCallTarget::Intrinsic(i) => self.eval_intrinsic(cx, i, args, s),
            SemCallTarget::Function(fun) => {
                let exprs: Vec<Option<&Expr>> = args.iter().map(|a| a.expr.as_ref()).collect();
                self.eval_named_call(cx, fun, &exprs, cs.defaulted, call_span)
            }
            SemCallTarget::Indirect => self.eval_indirect(cx, callee, args, s),
            SemCallTarget::Cast => {
                // The reinterpret-cast shape: the argument evaluates,
                // no call happens.
                match args.first().and_then(|a| a.expr.as_ref()) {
                    Some(e) => self.eval(cx, e),
                    None => Value::Const(Const::Int(0)),
                }
            }
        }
    }

    /// The implicit-call path (sema resolved the target — `Print` or
    /// `PutChars`): the format is the first argument, and the call
    /// machinery is identical.
    fn eval_call_args(
        &mut self,
        cx: &mut Cx<'_, '_>,
        s: &Sem,
        arg_exprs: &[Option<&Expr>],
        call_span: Span,
    ) -> Value {
        let cs = match s.call.clone() {
            Some(c) => c,
            None => return Value::Const(Const::Int(0)),
        };
        match cs.target {
            SemCallTarget::Function(fun) => {
                self.eval_named_call(cx, fun, arg_exprs, cs.defaulted, call_span)
            }
            _ => Value::Const(Const::Int(0)),
        }
    }

    /// A call to a declared function (or the host-bound built-in).
    fn eval_named_call(
        &mut self,
        cx: &mut Cx<'_, '_>,
        fun: usize,
        arg_exprs: &[Option<&Expr>],
        defaulted: Vec<usize>,
        call_span: Span,
    ) -> Value {
        // Copy the facts needed (the analysis is borrowed immutably for
        // the copy; the body then lowers with owned data only).
        let (f_name, f_ret, f_variadic, f_linkage, f_params) = {
            let f = &cx.analysis.functions()[fun];
            (
                f.name.clone(),
                f.ret,
                f.variadic,
                f.linkage,
                f.params.clone(),
            )
        };
        let ret_big = cx.is_big_class(f_ret);
        let ret_void = matches!(cx.store().get(f_ret), TypeDef::Builtin(i)
            if holyc_frontend::sema::BUILTIN_TYPES[*i as usize].signedness
                == holyc_frontend::sema::Signedness::NoValue);

        // Hidden sret: a caller-frame buffer for a > 8-byte class return.
        let sret = if ret_big {
            let ty = cx.mir_ty(f_ret);
            let idx = self.b.func().locals.len() as u32;
            self.b.add_local("$sret".into(), ty, synthetic_span());
            Some(self.local_addr(cx, idx))
        } else {
            None
        };

        // The wire convention for a user variadic (the reference's
        // observable semantics): the **declared** parameters ride the
        // wire in their declared positions; every supplied argument —
        // named positions and extras alike — rides the hidden argv
        // vector, and `argc` counts all supplied arguments. Extras
        // never ride the wire (the callee's signature has no room for
        // them; the M3 audit's F-02 convention gap).
        let supplied = arg_exprs.len();
        // Evaluate the supplied arguments in source order (HC-EXP-16a:
        // both operands and every argument always evaluate); the values
        // feed the named wire positions and the argv vector alike.
        let mut arg_vals: Vec<Option<Value>> = Vec::with_capacity(supplied);
        let mut arg_tys: Vec<Option<TypeId>> = Vec::with_capacity(supplied);
        for a in arg_exprs {
            match a {
                Some(a) => {
                    let v = self.eval(cx, a);
                    arg_tys.push(cx.sem(a).map(|s| s.ty));
                    arg_vals.push(Some(v));
                }
                None => {
                    arg_tys.push(None);
                    arg_vals.push(None);
                }
            }
        }
        // The previous *call-site* argument's type at parameter `j` —
        // the `lastclass` source (the reference reads the previous
        // argument's class, `PrsExp.HC`: an empty slot does not reset
        // it).
        let prev_ty_at =
            |j: usize| -> Option<TypeId> { if j > 0 { *arg_tys.get(j - 1)? } else { None } };
        // Declared parameters, in order; defaults are materialized by
        // the caller from the analysis's recorded defaults.
        let mut wire: Vec<(Value, TyId)> = Vec::with_capacity(f_params.len() + 2);
        for j in 0..f_params.len() {
            let p = &f_params[j];
            let span =
                span_of_expr(arg_exprs.get(j).copied().flatten()).unwrap_or_else(synthetic_span);
            let wt = cx.wire_ty(p.ty, span);
            match arg_vals.get(j).copied().flatten() {
                Some(v) => {
                    // A > 8-byte class argument passes a pointer to
                    // the **caller's copy** (architecture §8.1 rule 4 —
                    // true value semantics).
                    let v = if cx.is_big_class(p.ty) {
                        self.copy_to_caller_frame(cx, v, p.ty)
                    } else {
                        v
                    };
                    wire.push((v, wt));
                }
                None if defaulted.contains(&j) => {
                    let v = self.materialize_default(cx, &f_params, j, prev_ty_at(j));
                    wire.push((v, wt));
                }
                None => {
                    // An omitted parameter with no recorded default:
                    // sema diagnosed the arity; a deterministic zero
                    // keeps the wire shape stable.
                    wire.push((Value::Const(Const::Int(0)), wt));
                }
            }
        }

        // The hidden variadic pair: the caller materializes an argv word
        // array holding **all** arguments in order (the reference
        // semantics: `argc` counts every supplied argument and
        // `argv[i]` is the i-th one), plus `argc`.
        if f_variadic {
            // The argv vector is a fixed-size frame slot: the supplied
            // count is bounded, never overflowing into adjacent
            // storage (the M3 audit's F-17).
            if supplied > VARIADIC_ARGV_DIM as usize {
                cx.diag(
                    DiagId::VariadicArgOverflow,
                    call_span,
                    vec![Arg::Int(VARIADIC_ARGV_DIM)],
                );
            }
            let i64t = ty_i64(&mut cx.module.types);
            let arr = cx.module.types.intern(MirType::Array {
                elem: i64t,
                count: VARIADIC_ARGV_DIM as u64,
            });
            let argv_idx = self.b.func().locals.len() as u32;
            self.b.add_local("$argv".into(), arr, synthetic_span());
            let argv_addr = self.local_addr(cx, argv_idx);
            self.argv_local = Some(argv_idx);
            for (i, v) in arg_vals.iter().enumerate().take(VARIADIC_ARGV_DIM as usize) {
                // Every supplied argument rides the vector (an omitted
                // slot contributes a zero word); floats and big-class
                // values ride as their word/address forms.
                let v = v.unwrap_or(Value::Const(Const::Int(0)));
                let v1 = self.float_bitcast(cx, v, i64t);
                let slot = self.ptr_add_const(cx, argv_addr, (i as i64) * 8);
                self.b.emit(
                    synthetic_span(),
                    InstrKind::Store {
                        ptr: slot,
                        val: v1,
                        ty: i64t,
                    },
                );
            }
            wire.push((Value::Const(Const::Int(supplied as i64)), i64t));
            let i64ptr = cx.mir_ptr(i64t);
            wire.push((argv_addr, i64ptr));
        }

        // The target: a body-bearing identity is a module function;
        // every other form is an external symbol (the embedder resolves
        // it — the `Print`/`PutChars` host services land here).
        let extern_name = match f_linkage {
            Linkage::Extern
            | Linkage::Import
            | Linkage::UnderscoreExtern
            | Linkage::UnderscoreImport => true,
            _ => !cx.func_ids.contains_key(&*f_name),
        };
        let target = if extern_name {
            // A user-declared variadic extern would have to ride the
            // platform C variadic ABI — not materialized by this
            // compiler (owner ruling: explicitly rejected, never passed
            // the hidden host shape). The embedder host services
            // (`Print`/`PutChars`) keep the documented host convention.
            if f_variadic
                && *f_name != *holyc_frontend::sema::IMPLICIT_PRINT
                && *f_name != *holyc_frontend::sema::IMPLICIT_PUTCHARS
            {
                cx.diag(
                    DiagId::VariadicExternAbi,
                    call_span,
                    vec![Arg::Text(f_name.to_string())],
                );
            }
            // Variadic extern calls pass only the (argc, argv) pair —
            // the host shim reads every argument from the vector.
            CallTarget::Extern(f_name.clone(), f_variadic)
        } else {
            CallTarget::Local(cx.func_ids[&*f_name])
        };

        // Result: the word for a non-void scalar return; the sret buffer
        // *is* the result of a big-class return.
        let res_ty = if ret_big || ret_void {
            None
        } else {
            Some(cx.mir_ty(f_ret))
        };
        let args_final = wire;
        // The call's result register *is* the emit result (no separate
        // allocation: one instruction, one definition).
        let result = if ret_big || ret_void {
            self.b.emit(
                call_span,
                InstrKind::Call {
                    target,
                    args: args_final,
                    sret,
                },
            );
            None
        } else {
            Some(self.b.emit1(
                call_span,
                res_ty.expect("checked"),
                InstrKind::Call {
                    target,
                    args: args_final,
                    sret,
                },
            ))
        };
        if ret_big {
            // The buffer address is the value form.
            sret.unwrap_or(Value::Const(Const::Int(0)))
        } else {
            result.unwrap_or(Value::Const(Const::Int(0)))
        }
    }

    /// A caller-frame default for parameter `j` (HC-TYP-16 `lastclass`
    /// or a constant default expression). `prev_arg_ty` is the previous
    /// *call-site* argument's type when one was supplied.
    fn materialize_default(
        &mut self,
        cx: &mut Cx<'_, '_>,
        params: &[holyc_frontend::sema::FunParam<'_>],
        j: usize,
        prev_arg_ty: Option<TypeId>,
    ) -> Value {
        let p = &params[j];
        if p.default_is_lastclass {
            // The reference reads the previous *argument's* base type
            // name (`PrsExp.HC`: `last_class` of the argument list, stars
            // stripped); the declared previous parameter's type is the
            // fallback when no previous argument was supplied at this
            // call site (the M3 audit's F-18).
            let ty = prev_arg_ty.or_else(|| arg_prev_sem_ty(params, j));
            let name = ty.map(|t| self.base_type_name(cx, t)).unwrap_or_default();
            let g = cx.class_name_string(&name);
            return self.global_addr(cx, g);
        }
        if let Some(d) = p.default_expr {
            if let Some(c) = cx.const_of(d) {
                return Value::Const(c);
            }
            if let Some(sp) = span_of(d) {
                cx.unresolved_constant(sp);
            }
        }
        Value::Const(Const::Int(0))
    }

    /// Materializes a caller-frame copy of a big-class argument and
    /// returns its address: the pointer-to-copy passing convention
    /// (architecture §8.1 rule 4 — the callee mutates the caller's copy,
    /// never the source object; true value semantics).
    fn copy_to_caller_frame(&mut self, cx: &mut Cx<'_, '_>, src: Value, ty: TypeId) -> Value {
        let mty = cx.mir_ty(ty);
        let idx = self.b.func().locals.len() as u32;
        self.b.add_local("$argcopy".into(), mty, synthetic_span());
        let addr = self.local_addr(cx, idx);
        let size = cx.sem_size(ty).unwrap_or(0);
        self.b.emit(
            synthetic_span(),
            InstrKind::MemCpy {
                dst: addr,
                src,
                size,
            },
        );
        addr
    }

    /// An indirect call through a function-pointer value. The wire
    /// conventions match [`Self::eval_named_call`] minus the hidden
    /// variadic pair (the callee's signature is opaque; a variadic
    /// indirect call is a recorded M3 limitation).
    fn eval_indirect(
        &mut self,
        cx: &mut Cx<'_, '_>,
        callee: &Expr,
        args: &[ast::Arg],
        _s: &Sem,
    ) -> Value {
        let fp = self.eval(cx, callee);
        // The ABI derives from the call site's **resolved** function
        // pointer signature (the analysis records the pointee's return,
        // parameters, and variadic marker): a > 8-byte class return is
        // a hidden leading sret, big-class parameters are pointers to
        // the caller's copies, and a variadic callee receives the
        // hidden (argc, argv) pair — the same conventions as a named
        // call. A callee type that is not a plain function pointer has
        // no derivable ABI: a controlled diagnostic, never a guessed
        // wire (the M3 audit's F-03/F-04).
        let fp_sig = self.funptr_sig(cx, callee);
        let (ret_sem, param_tys, variadic) = match &fp_sig {
            Some((r, ps, v)) => (*r, ps.clone(), *v),
            None => (_s.ty, Vec::new(), false),
        };
        // Hidden sret: a caller-frame buffer for a > 8-byte class return.
        let sret = if cx.is_big_class(ret_sem) {
            let ty = cx.mir_ty(ret_sem);
            let idx = self.b.func().locals.len() as u32;
            self.b.add_local("$sret".into(), ty, synthetic_span());
            Some(self.local_addr(cx, idx))
        } else {
            None
        };
        // Evaluate the supplied arguments in source order; the values
        // feed the named wire positions and the argv vector alike (the
        // named variadic convention: declared parameters ride the wire,
        // every supplied argument rides argv).
        let supplied = args.len();
        let mut arg_vals: Vec<Option<Value>> = Vec::with_capacity(supplied);
        for a in args {
            let Some(e) = a.expr.as_ref() else {
                arg_vals.push(None);
                continue;
            };
            let Some(_sem) = cx.sem(e) else {
                // Every parser-produced argument is analyzed; a miss
                // is an internal invariant violation.
                cx.unresolved_operand(span_of(e).unwrap_or_else(synthetic_span));
                arg_vals.push(None);
                continue;
            };
            arg_vals.push(Some(self.eval(cx, e)));
        }
        let mut wire: Vec<(Value, TyId)> = Vec::with_capacity(args.len());
        let named = if fp_sig.is_some() {
            param_tys.len()
        } else {
            supplied
        };
        for j in 0..named {
            let Some(e) = args.get(j).and_then(|a| a.expr.as_ref()) else {
                continue;
            };
            let Some(sem) = cx.sem(e) else { continue };
            let span = span_of(e).unwrap_or_else(synthetic_span);
            let v = arg_vals[j].unwrap_or(Value::Const(Const::Int(0)));
            if fp_sig.is_some() {
                // The declared parameter type drives the wire shape.
                let pt = param_tys[j].ty;
                let wt = cx.wire_ty(pt, span);
                let v = if cx.is_big_class(pt) {
                    self.copy_to_caller_frame(cx, v, pt)
                } else {
                    v
                };
                wire.push((v, wt));
            } else {
                // Opaque ABI (diagnosed): the argument's own shape.
                let wt = cx.wire_ty(sem.ty, span);
                wire.push((v, wt));
            }
        }
        // The hidden variadic pair (bounded, like the named path).
        if variadic {
            if supplied > VARIADIC_ARGV_DIM as usize {
                cx.diag(
                    DiagId::VariadicArgOverflow,
                    span_of(callee).unwrap_or_else(synthetic_span),
                    vec![Arg::Int(VARIADIC_ARGV_DIM)],
                );
            }
            let i64t = ty_i64(&mut cx.module.types);
            let arr = cx.module.types.intern(MirType::Array {
                elem: i64t,
                count: VARIADIC_ARGV_DIM as u64,
            });
            let argv_idx = self.b.func().locals.len() as u32;
            self.b.add_local("$argv".into(), arr, synthetic_span());
            let argv_addr = self.local_addr(cx, argv_idx);
            for (i, v) in arg_vals.iter().enumerate().take(VARIADIC_ARGV_DIM as usize) {
                let v = v.unwrap_or(Value::Const(Const::Int(0)));
                let v1 = self.float_bitcast(cx, v, i64t);
                let slot = self.ptr_add_const(cx, argv_addr, (i as i64) * 8);
                self.b.emit(
                    synthetic_span(),
                    InstrKind::Store {
                        ptr: slot,
                        val: v1,
                        ty: i64t,
                    },
                );
            }
            wire.push((Value::Const(Const::Int(supplied as i64)), i64t));
            let i64ptr = cx.mir_ptr(i64t);
            wire.push((argv_addr, i64ptr));
        }
        // The call's result: the resolved signature's return when
        // known, otherwise the call expression's declared type (the
        // analyzer typed the site even when the ABI stayed opaque).
        let res_ty_sem = if fp_sig.is_some() { ret_sem } else { _s.ty };
        let ret_void = matches!(
            cx.store().get(res_ty_sem),
            TypeDef::Builtin(i) if holyc_frontend::sema::BUILTIN_TYPES[*i as usize].signedness
                == holyc_frontend::sema::Signedness::NoValue
        );
        if ret_void || sret.is_some() {
            // Void, and a big-class return: no result register — the
            // sret buffer *is* the result's value form.
            self.b.emit(
                synthetic_span(),
                InstrKind::IndirectCall {
                    fp,
                    args: wire,
                    sret,
                },
            );
            return sret.unwrap_or(Value::Const(Const::Int(0)));
        }
        let res_ty = cx.mir_ty(_s.ty);
        self.b.emit1(
            synthetic_span(),
            res_ty,
            InstrKind::IndirectCall {
                fp,
                args: wire,
                sret: None,
            },
        )
    }

    /// The resolved function-pointer signature of an indirect-call
    /// callee (return, parameters, variadic marker) when the callee's
    /// type is a plain (single-level) function pointer; `None` — with
    /// the controlled diagnostic — when no ABI is derivable.
    fn funptr_sig(
        &mut self,
        cx: &mut Cx<'_, '_>,
        callee: &Expr,
    ) -> Option<(TypeId, Vec<holyc_frontend::sema::ParamType>, bool)> {
        let s = cx.sem(callee)?;
        if let TypeDef::FunPtr {
            ret,
            stars: 0,
            params,
            variadic,
        } = cx.store().get(s.ty)
        {
            return Some((*ret, params.clone(), *variadic));
        }
        cx.diag(
            DiagId::IndirectCallSignature,
            span_of(callee).unwrap_or_else(synthetic_span),
            Vec::new(),
        );
        None
    }

    /// A constant-arg intrinsic from the `_intern` family. The flag
    /// builtins carry no portable semantics: they lower to
    /// [`crate::ir::FlagOp`] and the architecture-specific layer fuses
    /// or rejects them.
    fn eval_intrinsic(
        &mut self,
        cx: &mut Cx<'_, '_>,
        i: Intrinsic,
        args: &[ast::Arg],
        s: &Sem,
    ) -> Value {
        let res = cx.word_ty(s.ty);
        match i {
            Intrinsic::ToBool => {
                let v = args
                    .first()
                    .and_then(|a| a.expr.as_ref())
                    .map(|e| self.eval(cx, e))
                    .unwrap_or(Value::Const(Const::Int(0)));
                self.zero_cmp(cx, v, false, true, CmpOp::Ne)
            }
            Intrinsic::ToF64 => {
                let (v, from) = args
                    .first()
                    .and_then(|a| a.expr.as_ref())
                    .map(|e| {
                        let from = cx.sem(e).map(|s| s.ty).unwrap_or(s.ty);
                        (self.eval(cx, e), from)
                    })
                    .unwrap_or((Value::Const(Const::Int(0)), s.ty));
                let op = if cx.is_signed(from) {
                    ConvOp::STof
                } else {
                    ConvOp::UTof
                };
                let f64t = cx.module.types.intern(MirType::F64);
                self.b
                    .emit1(synthetic_span(), f64t, InstrKind::Conv { op, val: v })
            }
            Intrinsic::ToI64 => {
                let v = args
                    .first()
                    .and_then(|a| a.expr.as_ref())
                    .map(|e| self.eval(cx, e))
                    .unwrap_or(Value::Const(Const::Int(0)));
                self.b.emit1(
                    synthetic_span(),
                    res,
                    InstrKind::Conv {
                        op: ConvOp::FToS,
                        val: v,
                    },
                )
            }
            Intrinsic::Carry => self.b.emit1(
                synthetic_span(),
                res,
                InstrKind::FlagOp {
                    op: FlagOp::Carry,
                    arg: None,
                },
            ),
            Intrinsic::GetRFlags => self.b.emit1(
                synthetic_span(),
                res,
                InstrKind::FlagOp {
                    op: FlagOp::GetRFlags,
                    arg: None,
                },
            ),
            Intrinsic::SetRFlags => {
                let arg = args
                    .first()
                    .and_then(|a| a.expr.as_ref())
                    .map(|e| self.eval(cx, e));
                self.b.emit(
                    synthetic_span(),
                    InstrKind::FlagOp {
                        op: FlagOp::SetRFlags,
                        arg,
                    },
                );
                Value::Const(Const::Int(0))
            }
            Intrinsic::GetRBP => {
                // `GetRBP() -> U8 *` (the frame-pointer value).
                let i8t = cx.module.types.intern(MirType::Int {
                    bits: 8,
                    signed: false,
                });
                let ptr = cx.mir_ptr(i8t);
                self.b.emit1(
                    synthetic_span(),
                    ptr,
                    InstrKind::FlagOp {
                        op: FlagOp::GetRBP,
                        arg: None,
                    },
                )
            }
        }
    }

    /// The bit-pattern word of a value in the `i64` domain (floats ride
    /// the variadic vector as their bits; everything else rides its own
    /// word).
    fn float_bitcast(&mut self, cx: &mut Cx<'_, '_>, v: Value, target: TyId) -> Value {
        let is_float_reg = match v {
            Value::Reg(r) => {
                let ty = self.b.func().vregs[r.index() as usize].1;
                matches!(cx.module.types.get(ty), MirType::F64)
            }
            Value::Const(Const::Float(_)) => true,
            _ => false,
        };
        if is_float_reg {
            return self.b.emit1(
                synthetic_span(),
                target,
                InstrKind::Conv {
                    op: ConvOp::Bitcast,
                    val: v,
                },
            );
        }
        v
    }
}

/// The previous parameter's declared type — the `lastclass` fallback
/// when no previous *call-site argument* was supplied (the reference
/// reads the argument's own class; the declared type only stands in for
/// an empty slot at position 0 or a fully omitted argument list).
fn arg_prev_sem_ty(params: &[holyc_frontend::sema::FunParam<'_>], j: usize) -> Option<TypeId> {
    j.checked_sub(1).map(|k| params[k].ty)
}

/// The span of an optional expression (when it carries one).
fn span_of_expr(e: Option<&Expr>) -> Option<Span> {
    e.and_then(span_of)
}
