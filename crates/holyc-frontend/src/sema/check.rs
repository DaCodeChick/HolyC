// SPDX-License-Identifier: AGPL-3.0-only
//! The M2 semantic-analysis pass.
//!
//! One ordered pass over the parsed unit: classes, functions, and globals
//! become visible at their declaration site (the reference's hash-table
//! population order); function bodies are walked with lexical scopes;
//! expressions are evaluated permissively (an unresolved name yields the
//! `Error` type fallback — HolyC does not type-check); diagnostics are
//! emitted only for catalogued conditions.
//!
//! The pass collects the [`Analysis`] result: resolved signatures with
//! linkage, packed layouts, the unresolved-external table, folded
//! constant initializers, and the synthetic top-level initialization
//! block (F19).
//!
//! # Emitted conditions (M2 sema surface)
//!
//! Declaration/linkage: `Redefinition`, `DefineImportedSymbol`,
//! `ImportNotNeeded`, `ExpectedType`, `InvalidArraySize`,
//! `StaticUnionUnsupported`, `MultipleBaseClasses` (parser), …
//! Expressions: `NotAssignable`, `NotAddressable`, `NotIndexable`,
//! `NotAClass`, `UnknownMember`, `SizeUndefined`, `AddrOfExternFun`,
//! `IllegalForwardRef`, `CallArgumentCount`, `UndefinedIdentifier`.
//! Statements: `UndefinedLabel`, `DuplicateLabel`, `SwitchRangeInvalid`,
//! `DuplicateCase`, `ReturnValueOutsideFun` (parser), …
//! Warnings: `UnusedLocalVariable` (suppressible via `no_warn`),
//! `MissingReturnValue`, `UnnecessaryReturnValue`.
//! Layout limits (implementation limitations): `ClassLayoutOverflow`,
//! `RecursiveClassLayout`.

use std::collections::HashMap;

use crate::diag::{Arg, DiagId, Diagnostic};
use crate::dialect::CompileMode;
use crate::lexer::Lexer;
use crate::parser::ast::{
    self, ArrayDim, Bind, Block, ClassDecl, ClassKind, ClassMember, Expr, ExternDecl, ExternItem,
    FunDecl, FunFlags, FunSig, Ident, Stmt, SwitchItem, Ty, TyBase, Unit,
};
use crate::sema::builtins::{self, IMPLICIT_PRINT, IMPLICIT_PUTCHARS};
use crate::sema::constfold::{self, Const};
use crate::sema::symbols::{ExternRef, Intrinsic, Linkage, Scope, SymId, Symbol, VarSymbol};
use crate::sema::ty::{
    BUILTIN_TYPES, ClassId, ClassInfo, MemberInfo, PTR_SIZE, Signedness, TypeDef, TypeId,
    TypeStore, builtin_type,
};
use crate::sema::{FunInfo, FunParam, GlobalInfo, InitBlock, ParamType};

/// The result of analyzing one unit: the semantic representation M3
/// lowers from.
///
/// Every record borrows what it needs from the parsed unit (bodies,
/// initializer expressions); layouts, signatures, and the external table
/// are owned. Query helpers cover the conformance surface (class sizes,
/// member offsets, multi-level `sizeof`/`offset` resolution).
#[derive(Debug)]
pub struct Analysis<'a> {
    store: TypeStore,
    symbols: Vec<Symbol>,
    functions: Vec<FunInfo<'a>>,
    globals: Vec<GlobalInfo<'a>>,
    externs: Vec<ExternRef>,
    init: InitBlock<'a>,
    /// The scope stack at the end of analysis: the global (root) scope
    /// is the only frame left (function bodies pop their scopes).
    scopes: Vec<Scope>,
}

impl<'a> Analysis<'a> {
    /// The interned type store (types, classes, layouts).
    #[must_use]
    pub const fn type_store(&self) -> &TypeStore {
        &self.store
    }

    /// All analyzed functions in declaration order.
    #[must_use]
    pub fn functions(&self) -> &[FunInfo<'a>] {
        &self.functions
    }

    /// Looks up a function by name in the global scope.
    #[must_use]
    pub fn function(&self, name: &str) -> Option<&FunInfo<'a>> {
        let id = self.scopes[0].lookup(&self.scopes, name)?;
        match &self.symbols[id.0 as usize] {
            Symbol::Fun(idx) => self.functions.get(*idx),
            _ => None,
        }
    }

    /// All global variables in declaration order.
    #[must_use]
    pub fn globals(&self) -> &[GlobalInfo<'a>] {
        &self.globals
    }

    /// The unresolved-external table (JIT resolver / AOT relocation
    /// input for M3+).
    #[must_use]
    pub fn externs(&self) -> &[ExternRef] {
        &self.externs
    }

    /// The synthetic top-level initialization block (F19).
    #[must_use]
    pub const fn init(&self) -> &InitBlock<'a> {
        &self.init
    }

    /// A class by name.
    #[must_use]
    pub fn class(&self, name: &str) -> Option<&ClassInfo> {
        let id = self.store.class_by_name(name)?;
        self.store.class(id)
    }

    /// The packed size of a named class (`None`: unknown name or failed
    /// layout).
    #[must_use]
    pub fn class_size(&self, name: &str) -> Option<i64> {
        let info = self.class(name)?;
        (!info.layout_failed).then_some(info.size)
    }

    /// Resolves a `sizeof`-shaped query: the size in bytes of
    /// `root.member1.member2…` (`stars` adds pointer size at the end).
    /// `None` when any step does not resolve.
    pub fn sizeof_path(&mut self, root: &str, members: &[String], stars: u8) -> Option<i64> {
        let mut cur = self.root_type(root)?;
        for m in members {
            let class = self.deref_class(cur)?;
            cur = self.find_member(class, m)?.ty;
        }
        let size = if stars > 0 {
            PTR_SIZE
        } else {
            self.store.size_of(cur)?
        };
        Some(size)
    }

    /// Resolves an `offset()`-shaped query: the byte offset of
    /// `root.member1.member2…`. `None` when any step does not resolve.
    pub fn offset_path(&mut self, root: &str, members: &[String]) -> Option<i64> {
        let mut total = 0i64;
        let mut cur = self.root_type(root)?;
        for m in members {
            let class = self.deref_class(cur)?;
            let member = self.find_member(class, m)?;
            total = total.checked_add(member.offset)?;
            cur = member.ty;
        }
        Some(total)
    }

    /// Member lookup through the base-class chain (derived member
    /// offsets are absolute: the base size is already folded in).
    fn find_member(&self, class: ClassId, name: &str) -> Option<&MemberInfo> {
        let mut cur = Some(class);
        while let Some(cid) = cur {
            let info = self.store.class(cid)?;
            if let Some(m) = info.member(name) {
                return Some(m);
            }
            cur = info.base;
        }
        None
    }

    /// The type denoted by a global-scope name (class, built-in type
    /// name, or the type of a global variable).
    fn root_type(&mut self, name: &str) -> Option<TypeId> {
        if let Some(cid) = self.store.class_by_name(name) {
            return Some(self.store.intern(TypeDef::Class(cid)));
        }
        if let Some(idx) = BUILTIN_TYPES.iter().position(|t| t.name == name) {
            return Some(self.store.intern(TypeDef::Builtin(idx as u32)));
        }
        let id = self.scopes[0].lookup(&self.scopes, name)?;
        match &self.symbols[id.0 as usize] {
            Symbol::Var(v) => Some(v.ty),
            Symbol::Class(c) => Some(self.store.intern(TypeDef::Class(*c))),
            _ => None,
        }
    }

    /// Strips one pointer level if present, requiring a class beneath.
    fn deref_class(&self, ty: TypeId) -> Option<ClassId> {
        match self.store.get(ty) {
            TypeDef::Class(c) => Some(*c),
            TypeDef::Ptr(p) => match self.store.get(*p) {
                TypeDef::Class(c) => Some(*c),
                _ => None,
            },
            _ => None,
        }
    }

    // `Scope::lookup` walks the analyzer's scope stack; at the end of
    // analysis that stack holds only the root frame, so queries pass
    // `&self.scopes` throughout.

    /// Renders a type name for diagnostics and golden tests.
    #[must_use]
    pub fn render_type(&self, id: TypeId) -> String {
        self.store.render(id)
    }
}

/// A span for compiler-synthesized declarations (no source location).
fn no_span() -> crate::diag::Span {
    use crate::diag::{FileId, Position};
    crate::diag::Span::point(FileId(0), Position { line: 0, col: 0 })
}

// ---------------------------------------------------------------------------
// The analyzer
// ---------------------------------------------------------------------------

/// Per-function analysis context.
#[derive(Debug, Default)]
struct FunCtx {
    /// Whether any `return expr` occurs in the body.
    returns_value: bool,
    /// The return type is the no-value (`U0`-family) kind.
    ret_novalue: bool,
    /// Label names defined in the body (duplicate detection).
    labels: HashMap<Box<str>, ()>,
    /// `goto` targets pending resolution at body end.
    gotos: Vec<(Box<str>, crate::diag::Span)>,
}

/// The semantic analyzer for one unit.
struct Analyzer<'a, 'lx> {
    lx: &'lx mut Lexer,
    store: TypeStore,
    symbols: Vec<Symbol>,
    scopes: Vec<Scope>,
    functions: Vec<FunInfo<'a>>,
    globals: Vec<GlobalInfo<'a>>,
    externs: Vec<ExternRef>,
    init: InitBlock<'a>,
    fctx: Option<FunCtx>,
    /// Cached common type ids.
    ty_error: TypeId,
    ty_i64: TypeId,
    ty_f64: TypeId,
    ty_u0: TypeId,
    ty_u8ptr: TypeId,
}

/// Index of a built-in scalar by name (panics only on a typo in this
/// module's own constants — the names are compile-time invariants).
fn builtin_idx(name: &str) -> u32 {
    BUILTIN_TYPES
        .iter()
        .position(|t| t.name == name)
        .expect("built-in type name must exist in the table") as u32
}

impl Analyzer<'_, '_> {
    /// Creates an analyzer over the lexer's diagnostic collector.
    fn new<'a, 'lx>(lx: &'lx mut Lexer) -> Analyzer<'a, 'lx> {
        let mut store = TypeStore::new();
        let ty_error = store.intern(TypeDef::Error);
        let ty_i64 = store.intern(TypeDef::Builtin(builtin_idx("I64i")));
        let ty_f64 = store.intern(TypeDef::Builtin(builtin_idx("F64i")));
        let ty_u0 = store.intern(TypeDef::Builtin(builtin_idx("U0")));
        let ty_u8 = store.intern(TypeDef::Builtin(builtin_idx("U8")));
        let ty_u8ptr = store.intern(TypeDef::Ptr(ty_u8));
        Analyzer {
            lx,
            store,
            symbols: Vec::new(),
            scopes: vec![Scope::root()],
            functions: Vec::new(),
            globals: Vec::new(),
            externs: Vec::new(),
            init: InitBlock::default(),
            fctx: None,
            ty_error,
            ty_i64,
            ty_f64,
            ty_u0,
            ty_u8ptr,
        }
    }

    // -- diagnostics ---------------------------------------------------------

    /// Emits a diagnostic at `span` (severity comes from the registry).
    fn diag(&mut self, id: DiagId, span: crate::diag::Span, args: Vec<Arg>) {
        self.lx
            .push_diagnostic(Diagnostic::new(id, Some(span), args));
    }

    // -- symbol helpers ------------------------------------------------------

    fn push_symbol(&mut self, sym: Symbol) -> SymId {
        let id = SymId(self.symbols.len() as u32);
        self.symbols.push(sym);
        id
    }

    fn sym(&self, id: SymId) -> &Symbol {
        &self.symbols[id.0 as usize]
    }

    fn sym_mut(&mut self, id: SymId) -> &mut Symbol {
        &mut self.symbols[id.0 as usize]
    }

    /// Current (innermost) scope.
    fn scope(&self) -> &Scope {
        self.scopes.last().expect("scope stack is never empty")
    }

    /// Pushes a child scope; returns its stack index.
    fn push_scope(&mut self) -> usize {
        let parent = self.scopes.len() - 1;
        self.scopes.push(Scope::child(parent));
        self.scopes.len() - 1
    }

    /// Pops the innermost scope, reporting unused locals (function
    /// bodies only: init-block variables live for the program's duration
    /// and are not "locals" in the reference's sense).
    fn pop_scope(&mut self) {
        debug_assert!(self.scopes.len() > 1, "root scope must not pop");
        let scope = &self.scopes[self.scopes.len() - 1];
        let warn = self.fctx.is_some();
        if warn {
            let mut reported: Vec<(Box<str>, crate::diag::Span)> = Vec::new();
            for (name, id) in scope.iter() {
                if let Symbol::Var(v) = self.sym(*id)
                    && !v.is_param
                    && !v.used
                    && !v.no_warn
                {
                    reported.push((name.clone(), v.span));
                }
            }
            for (name, span) in reported {
                self.diag(
                    DiagId::UnusedLocalVariable,
                    span,
                    vec![Arg::Text(name.to_string())],
                );
            }
        }
        self.scopes.pop();
    }

    /// Resolves a name through the scope chain.
    fn lookup(&self, name: &str) -> Option<SymId> {
        self.scope().lookup(&self.scopes, name)
    }

    /// Whether a name is a known type (built-in or declared class).
    fn is_type_name(&self, name: &str) -> bool {
        builtin_type(name).is_some() || self.store.class_by_name(name).is_some()
    }

    /// The no-value (`U0`-family) test: zero-size built-ins and the
    /// permissive error type count as no-value (a `return expr` in an
    /// unresolved-return-type function is not additionally flagged).
    fn is_novalue(&self, ty: TypeId) -> bool {
        match self.store.get(ty) {
            TypeDef::Builtin(i) => BUILTIN_TYPES[*i as usize].size == 0,
            TypeDef::Error => true,
            _ => false,
        }
    }
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

/// Analyzes one parsed unit, emitting diagnostics through the lexer's
/// collector (so sema diagnostics join lexer/parser ones in emission
/// order and drive the same exit-status counts).
///
/// The caller runs sema only on units whose lex/parse phases produced no
/// error-severity diagnostics (the parser latches at its first error and
/// returns a partial unit; analyzing a partial tree would cascade
/// spurious semantic diagnostics — a recorded project decision).
pub fn analyze<'a>(unit: &'a Unit, lx: &mut Lexer) -> Analysis<'a> {
    let mut an = Analyzer::new(lx);
    an.run(unit);
    Analysis {
        store: an.store,
        symbols: an.symbols,
        functions: an.functions,
        globals: an.globals,
        externs: an.externs,
        init: an.init,
        scopes: an.scopes,
    }
}

impl<'a> Analyzer<'a, '_> {
    /// The full analysis pass.
    fn run(&mut self, unit: &'a Unit) {
        self.register_builtins();
        for stmt in &unit.stmts {
            self.top_level(stmt);
        }
    }

    /// Registers the compiler-provided symbols in the root scope: float
    /// constants, the intrinsic family, and the implicit-call targets.
    /// A unit declaration of the same name shadows a built-in without a
    /// redefinition diagnostic (the reference's hash table allows the
    /// overwrite).
    fn register_builtins(&mut self) {
        for c in builtins::BUILTIN_FLOAT_CONSTS {
            let id = self.push_symbol(Symbol::FloatConst { value: c.value });
            self.scopes[0].bind(Box::from(c.name), id);
        }
        for intrinsic in [
            Intrinsic::ToBool,
            Intrinsic::ToF64,
            Intrinsic::ToI64,
            Intrinsic::Carry,
            Intrinsic::GetRBP,
            Intrinsic::GetRFlags,
            Intrinsic::SetRFlags,
        ] {
            let id = self.push_symbol(Symbol::Intrinsic(intrinsic));
            self.scopes[0].bind(Box::from(intrinsic.name()), id);
        }
        // Implicit-call targets: variadic declarations whose resolution
        // is the embedder's (architecture §6.2). Signatures:
        // `U0 Print(U8 *, ...)` and `U0 PutChars(I64, ...)`.
        self.declare_implicit_fun(IMPLICIT_PRINT, self.ty_u8ptr);
        self.declare_implicit_fun(IMPLICIT_PUTCHARS, self.ty_i64);
    }

    /// Declares one implicit-call builtin function (`Print`/`PutChars`)
    /// with a single named parameter and variadic remainder.
    fn declare_implicit_fun(&mut self, name: &str, fmt_ty: TypeId) {
        let idx = self.functions.len();
        self.functions.push(FunInfo {
            name: Box::from(name),
            // Built-in declarations have no source span; the driver's
            // diagnostics never anchor to them.
            span: no_span(),
            ret: self.ty_u0,
            params: vec![FunParam {
                name: Some(Box::from("fmt")),
                ty: fmt_ty,
                ty_name: None,
                has_default: false,
                default_is_lastclass: false,
            }],
            variadic: true,
            flags: FunFlags::default(),
            linkage: Linkage::Extern,
            body: None,
            has_body: false,
            intern_opcode: None,
        });
        let id = self.push_symbol(Symbol::Fun(idx));
        self.scopes[0].bind(Box::from(name), id);
    }

    /// Builds a scalar type from a width/signedness description.
    fn scalar_by(&mut self, size: u32, signedness: Signedness) -> TypeId {
        let name = match (size, signedness) {
            (0, _) => "U0",
            (1, Signedness::Signed) => "Bool",
            (1, Signedness::Unsigned) => "U8i",
            (2, Signedness::Signed) => "I16i",
            (2, Signedness::Unsigned) => "U16i",
            (4, Signedness::Signed) => "I32i",
            (4, Signedness::Unsigned) => "U32i",
            (8, Signedness::Float) => "F64i",
            (8, Signedness::Unsigned) => "U64i",
            _ => "I64i",
        };
        self.store.intern(TypeDef::Builtin(builtin_idx(name)))
    }
}

// ---------------------------------------------------------------------------
// Type resolution
// ---------------------------------------------------------------------------

impl<'a> Analyzer<'a, '_> {
    /// Resolves a declaration's type: base name (built-in or class),
    /// pointer stars, then array dimensions. An unknown base name raises
    /// [`DiagId::ExpectedType`] and yields the `Error` fallback.
    fn resolve_named_ty(&mut self, base: &Ident, stars: u8, span: crate::diag::Span) -> TypeId {
        let mut ty = if let Some(cid) = self.store.class_by_name(&base.name) {
            self.store.intern(TypeDef::Class(cid))
        } else if let Some(idx) = BUILTIN_TYPES.iter().position(|t| t.name == &*base.name) {
            self.store.intern(TypeDef::Builtin(idx as u32))
        } else if let Some(id) = self.lookup(&base.name) {
            match self.sym(id) {
                Symbol::Class(cid) => self.store.intern(TypeDef::Class(*cid)),
                // A non-type symbol in type position is still "no such
                // type": the permissive fallback keeps analysis going.
                _ => {
                    self.diag(
                        DiagId::ExpectedType,
                        base.span,
                        vec![Arg::Text(base.name.to_string())],
                    );
                    self.ty_error
                }
            }
        } else {
            self.diag(
                DiagId::ExpectedType,
                base.span,
                vec![Arg::Text(base.name.to_string())],
            );
            self.ty_error
        };
        for _ in 0..stars {
            ty = self.store.intern(TypeDef::Ptr(ty));
        }
        let _ = span;
        ty
    }

    /// Resolves a full [`Ty`] (used for casts and return types, which
    /// carry no dimensions).
    fn resolve_ty(&mut self, ty: &Ty) -> TypeId {
        match &ty.base {
            TyBase::Named(n) => self.resolve_named_ty(n, ty.stars, ty.span),
            TyBase::FunPtr(sig) => self.resolve_funptr_ty(sig),
        }
    }

    /// Resolves a function-pointer type.
    fn resolve_funptr_ty(&mut self, sig: &FunSig) -> TypeId {
        let ret = self.resolve_ty(&sig.ret);
        let mut params = Vec::with_capacity(sig.params.len());
        for p in &sig.params {
            let (has_default, lastclass) = match &p.init {
                Some(Expr::Ident(i)) if &*i.name == "lastclass" => (true, true),
                Some(_) => (true, false),
                None => (false, false),
            };
            params.push(ParamType {
                ty: self.decl_ty(&p.ty, &p.dims),
                has_default,
                default_is_lastclass: lastclass,
            });
        }
        self.store.intern(TypeDef::FunPtr {
            ret,
            stars: sig.stars,
            params,
            variadic: sig.variadic,
        })
    }

    /// Resolves a declarator type including array dimensions. A
    /// dimension that does not fold to a constant becomes the
    /// unspecified `[]` form (the M2 permissive rule: the reference
    /// compile-time-executes arbitrary dimension expressions; M2 has no
    /// execution engine — the M3 const-eval subsumes this).
    fn decl_ty(&mut self, ty: &Ty, dims: &[ArrayDim]) -> TypeId {
        let mut result = self.resolve_ty(ty);
        for d in dims {
            let dim = d
                .count
                .as_ref()
                .and_then(|e| self.fold(e))
                .map(|c| c.as_int());
            result = self.store.intern(TypeDef::Array { elem: result, dim });
        }
        result
    }
}

// ---------------------------------------------------------------------------
// Top-level dispatch
// ---------------------------------------------------------------------------

impl<'a> Analyzer<'a, '_> {
    /// Dispatches one top-level statement.
    fn top_level(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::ClassDecl(cd) => {
                self.declare_class(cd, Linkage::Defined, None);
                // `class Foo {...} a, b;` — the trailing var list
                // declares globals of the class type (the parser already
                // recorded the class name as their base type).
                for p in &cd.tail_vars {
                    self.declare_global_var(p, Linkage::Defined);
                }
            }
            Stmt::VarDecl(p) => self.declare_global_var(p, Linkage::Defined),
            Stmt::FunDecl(f) => self.declare_fun(f, Linkage::Defined, None),
            Stmt::Extern(e) => self.declare_extern(e),
            // Executable top-level statements form the synthetic init
            // block (F19); declarations above took effect at their
            // declaration site.
            other => {
                self.init.stmts.push(other);
                self.stmt(other, true);
            }
        }
    }

    /// Dispatches one statement inside a function body or an init-block
    /// statement (`top` selects the init-block context, where labels and
    /// `goto` have no function to resolve against).
    fn stmt(&mut self, stmt: &'a Stmt, top: bool) {
        match stmt {
            Stmt::Block(b) => {
                self.push_scope();
                self.block(b);
                self.pop_scope();
            }
            Stmt::Expr { expr, .. } => {
                self.expr(expr);
            }
            Stmt::If {
                cond, then, els, ..
            } => {
                self.expr(cond);
                self.stmt(then, top);
                if let Some(e) = els {
                    self.stmt(e, top);
                }
            }
            Stmt::While { cond, body, .. } | Stmt::DoWhile { cond, body, .. } => {
                self.expr(cond);
                self.stmt(body, top);
            }
            Stmt::For {
                init,
                cond,
                update,
                body,
                ..
            } => {
                self.push_scope();
                if let Some(i) = init {
                    self.stmt(i, top);
                }
                if let Some(c) = cond {
                    self.expr(c);
                }
                if let Some(u) = update {
                    self.stmt(u, top);
                }
                self.stmt(body, top);
                self.pop_scope();
            }
            Stmt::Switch(sw) => self.stmt_switch(sw, top),
            Stmt::Break { .. } => {
                // Loop/switch context is enforced by the parser (M1).
            }
            Stmt::Goto { label, span } => {
                // Labels cannot exist outside a function body (the parser
                // rejects global labels), so every top-level `goto`
                // targets an undefined label.
                if top {
                    self.diag(
                        DiagId::UndefinedLabel,
                        *span,
                        vec![Arg::Text(label.name.to_string())],
                    );
                } else if let Some(ctx) = self.fctx.as_mut() {
                    ctx.gotos.push((label.name.clone(), *span));
                }
            }
            Stmt::Return { value, span } => {
                if let Some(v) = value {
                    self.expr(v);
                    if let Some(ctx) = self.fctx.as_mut() {
                        ctx.returns_value = true;
                        if ctx.ret_novalue {
                            self.diag(DiagId::UnnecessaryReturnValue, *span, Vec::new());
                        }
                    }
                }
            }
            Stmt::Lock { body, .. } => self.stmt(body, top),
            Stmt::Try { body, catch, .. } => {
                self.stmt(body, top);
                self.stmt(catch, top);
            }
            Stmt::Asm(_) => {
                // The asm grammar lands with M7; the token capture is
                // opaque to M2 sema.
            }
            Stmt::NoWarn { names, .. } => {
                for n in names {
                    self.no_warn_name(n);
                }
            }
            Stmt::Label { label, span } => {
                if let Some(ctx) = self.fctx.as_mut()
                    && ctx.labels.insert(label.name.clone(), ()).is_some()
                {
                    self.diag(
                        DiagId::DuplicateLabel,
                        *span,
                        vec![Arg::Text(label.name.to_string())],
                    );
                }
            }
            Stmt::VarDecl(p) => self.declare_local_var(p),
            Stmt::FunDecl(_) | Stmt::ClassDecl(_) | Stmt::Extern(_) => {
                // Global-only declarations inside functions are rejected
                // by the parser (NotAllowedInFun); unreachable here.
            }
        }
    }

    fn block(&mut self, b: &'a Block) {
        for s in &b.stmts {
            self.stmt(s, false);
        }
    }

    /// `no_warn name, …;` — suppresses the unused-local warning for the
    /// listed variables. An unresolvable name raises
    /// [`DiagId::UndefinedIdentifier`].
    fn no_warn_name(&mut self, n: &Ident) {
        match self.lookup(&n.name).map(|id| self.sym_mut(id)) {
            Some(Symbol::Var(v)) => v.no_warn = true,
            Some(_) => {
                self.diag(
                    DiagId::UndefinedIdentifier,
                    n.span,
                    vec![Arg::Text(n.name.to_string())],
                );
            }
            None => {
                self.diag(
                    DiagId::UndefinedIdentifier,
                    n.span,
                    vec![Arg::Text(n.name.to_string())],
                );
            }
        }
    }

    /// The `switch` statement: constant case-label collection, range
    /// validation (clamp + 0xFFFF limit), and duplicate detection.
    /// Non-foldable case values are skipped from the checks (the
    /// reference compile-time-executes them; M2 has no execution engine).
    fn stmt_switch(&mut self, sw: &'a ast::Switch, top: bool) {
        self.expr(&sw.value);
        let mut prev: Option<i64> = None;
        let mut lo = i64::MAX;
        let mut hi = i64::MIN;
        let mut values: Vec<(i64, crate::diag::Span)> = Vec::new();
        let mut saw_case = false;
        self.push_scope();
        for item in &sw.items {
            match item {
                SwitchItem::Code { stmts, .. } | SwitchItem::Start { stmts, .. } => {
                    for s in stmts {
                        self.stmt(s, top);
                    }
                }
                SwitchItem::Case {
                    lo: lo_e,
                    hi: hi_e,
                    stmts,
                    span,
                } => {
                    saw_case = true;
                    let l = self.fold(lo_e);
                    let hi_v = hi_e.as_ref().and_then(|e| self.fold(e));
                    if hi_v.is_some() {
                        if let (Some(Const::Int(a)), Some(Const::Int(b))) = (&l, &hi_v) {
                            let (a, b) = (*a, *b);
                            // A case range contributes its endpoints to
                            // lo/hi and its values to duplicate checking.
                            lo = lo.min(a);
                            hi = hi.max(b);
                            if a <= b && b - a <= 0xFFFF {
                                values.extend((a..=b).map(|v| (v, *span)));
                            } else {
                                values.push((a, *span));
                                values.push((b, *span));
                            }
                            prev = Some(b);
                        } else if let Some(Const::Int(a)) = &l {
                            let a = *a;
                            lo = lo.min(a);
                            hi = hi.max(a);
                            values.push((a, *span));
                            prev = Some(a);
                        }
                    } else if let Some(Const::Int(a)) = &l {
                        let a = *a;
                        lo = lo.min(a);
                        hi = hi.max(a);
                        values.push((a, *span));
                        prev = Some(a);
                    }
                    for s in stmts {
                        self.stmt(s, top);
                    }
                }
                SwitchItem::NullCase { stmts, span, .. } => {
                    // The null case: "next higher int case" — one above
                    // the previous value, or 0 for the first.
                    saw_case = true;
                    let v = prev.map_or(0, |p| p.wrapping_add(1));
                    lo = lo.min(v);
                    hi = hi.max(v);
                    values.push((v, *span));
                    prev = Some(v);
                    for s in stmts {
                        self.stmt(s, top);
                    }
                }
                SwitchItem::Default { stmts, .. } => {
                    for s in stmts {
                        self.stmt(s, top);
                    }
                }
                SwitchItem::End { .. } => {}
            }
        }
        self.pop_scope();
        if !saw_case {
            return;
        }
        // The reference's range protocol: clamp `lo` into 0 when
        // 0 < lo <= 16, then require 0 < hi-lo+1 <= 0xFFFF.
        let lo0 = if (0..=16).contains(&lo) { 0 } else { lo };
        let range_ok = lo0 <= hi && hi.checked_sub(lo0).is_some_and(|span| span < 0xFFFF);
        if !range_ok {
            let span = sw.items.first().map_or(sw.span, |i| match i {
                SwitchItem::Case { span, .. } | SwitchItem::NullCase { span, .. } => *span,
                other => other_span(other),
            });
            self.diag(DiagId::SwitchRangeInvalid, span, Vec::new());
            return;
        }
        // Duplicate case values, in source order; each value carries
        // the span of the case that contributed it.
        let mut seen: HashMap<i64, ()> = HashMap::new();
        for (v, span) in values {
            if seen.insert(v, ()).is_some() {
                self.diag(DiagId::DuplicateCase, span, vec![Arg::Int(v)]);
            }
        }
    }
}

/// Best-effort span for a switch item that carries no case span.
fn other_span(item: &SwitchItem) -> crate::diag::Span {
    match item {
        SwitchItem::Code { span, .. }
        | SwitchItem::Case { span, .. }
        | SwitchItem::NullCase { span, .. }
        | SwitchItem::Default { span, .. }
        | SwitchItem::Start { span, .. }
        | SwitchItem::End { span } => *span,
    }
}

// ---------------------------------------------------------------------------
// Classes and layouts
// ---------------------------------------------------------------------------

impl<'a> Analyzer<'a, '_> {
    /// Registers a class or union declaration (global scope) and lays it
    /// out bottom-up: the base class is always fully laid out first
    /// (declaration-order single pass — a base declared later is not yet
    /// visible and raises [`DiagId::NotAClass`]).
    ///
    /// Layout rules (HC-TYP-02/06/16/17/18):
    /// - Members pack back-to-back at 1-byte alignment; no alignment gaps.
    /// - `$$=expr;` sets the offset of the *next* member; the automatic
    ///   offset resumes from the new position (negative offsets extend
    ///   into the base class region).
    /// - Derived classes inherit the base's layout: member offsets are
    ///   relative to the derived instance base and the base's size is
    ///   folded into the total.
    /// - Union declarations have no layout (HC-TYP-18): members are
    ///   skipped and the total size is zero.
    /// - `extern class Name;` forward declarations record an unknown
    ///   (zero) layout; a later definition fills it in silently.
    fn declare_class(&mut self, cd: &'a ClassDecl, linkage: Linkage, _sys_name: Option<&str>) {
        let _ = linkage; // classes carry no per-binding linkage in M2.
        let name = cd.name.name.clone();
        // Union: unsupported layout (HC-TYP-18); the record exists with
        // zero size and no members.
        let is_union = cd.kind == ClassKind::Union;
        if is_union {
            self.diag(
                DiagId::StaticUnionUnsupported,
                cd.span,
                vec![Arg::Text(name.to_string())],
            );
        }
        // Resolve the base class (a single base is supported; the parser
        // rejects multiple bases).
        let base = cd.base.as_ref().and_then(|b| self.class_id_of(b));
        if let Some(b) = cd.base.as_ref().filter(|_| base.is_none()) {
            self.diag(
                DiagId::NotAClass,
                b.span,
                vec![Arg::Text(b.name.to_string())],
            );
        }
        // Redefinition: an existing extern forward declaration is
        // silently upgraded by its definition; any other existing
        // binding (including a prior definition) is a redefinition.
        let upgrading_extern = self
            .scopes[0]
            .lookup(&self.scopes, &name)
            .is_some_and(|id| matches!(self.sym(id), Symbol::Class(c) if self.store.class(*c).is_some_and(|ci| ci.is_extern) && !cd.members.is_empty() && !is_union));
        if !upgrading_extern && self.store.class_by_name(&name).is_some() {
            self.diag(
                DiagId::Redefinition,
                cd.name.span,
                vec![Arg::Text(name.to_string())],
            );
        }
        // Register (or reuse) the class record, then lay it out.
        let existing = self.store.class_by_name(&name);
        let cid = match existing {
            Some(cid) if upgrading_extern => {
                // Upgrade the extern forward declaration in place.
                if let Some(ci) = self.store.class_mut(cid) {
                    ci.is_extern = false;
                    ci.members.clear();
                    ci.member_index.clear();
                }
                cid
            }
            Some(cid) => {
                // Redefinition of a defined class: the fresh declaration
                // takes effect (the reference's hash table overwrites),
                // under the redefinition diagnostic already emitted.
                cid
            }
            None => {
                let cid = self.store.add_class(ClassInfo {
                    name: name.clone(),
                    kind: cd.kind,
                    base,
                    pre_type_name: cd.pre_type.as_ref().map(Self::ty_plain_name),
                    size: 0,
                    members: Vec::new(),
                    member_index: HashMap::new(),
                    is_extern: linkage == Linkage::Extern,
                    layout_failed: false,
                });
                let id = self.push_symbol(Symbol::Class(cid));
                self.scopes[0].bind(name.clone(), id);
                cid
            }
        };
        if is_union {
            return; // HC-TYP-18: zero size, no members.
        }
        // Derived members start after the base layout (inherited layout).
        let base_size = match base {
            Some(b) => {
                let ty = self.store.intern(TypeDef::Class(b));
                self.store.size_of(ty).unwrap_or(0)
            }
            None => 0,
        };
        self.store.push_layout(cid);
        let (members, failed) = self.class_members(cd, cid, base_size);
        self.store.pop_layout();
        // Total size: the furthest member end (never below zero after
        // the reference's negative-offset adjustment; the base size is
        // already folded into the member offsets).
        let base_size = base_size.min(0);
        let member_end = members
            .iter()
            .map(|m| m.offset.checked_add(m.size).unwrap_or(i64::MAX))
            .max()
            .unwrap_or(0)
            .max(0);
        // Implementation limitation: the reference has no size guard;
        // an overflowing total is rejected rather than wrapped.
        let Some(size) = base_size.checked_add(member_end) else {
            self.diag(
                DiagId::ClassLayoutOverflow,
                cd.name.span,
                vec![Arg::Text(name.to_string())],
            );
            if let Some(ci) = self.store.class_mut(cid) {
                ci.layout_failed = true;
            }
            return;
        };
        if let Some(ci) = self.store.class_mut(cid) {
            ci.size = size;
            ci.members = members;
            ci.member_index = ci
                .members
                .iter()
                .enumerate()
                .map(|(i, m)| (m.name.clone(), i))
                .filter(|(n, _)| !n.is_empty())
                .collect();
            ci.layout_failed = failed;
        }
    }

    /// The plain rendered name of a front type (`I64i union I64` →
    /// `"I64i"`): stars plus the base identifier.
    fn ty_plain_name(t: &ast::Ty) -> Box<str> {
        let base = match &t.base {
            ast::TyBase::Named(n) => n.name.clone(),
            ast::TyBase::FunPtr(_) => return Box::from("(*)"),
        };
        let mut s = String::with_capacity(usize::from(t.stars) + base.len());
        for _ in 0..t.stars {
            s.push('*');
        }
        s.push_str(&base);
        s.into_boxed_str()
    }

    /// Resolves a name to a class id (through the scope chain, or the
    /// store's class index).
    fn class_id_of(&self, name: &Ident) -> Option<ClassId> {
        if let Some(sid) = self.lookup(&name.name)
            && let Symbol::Class(cid) = *self.sym(sid)
        {
            return Some(cid);
        }
        self.store.class_by_name(&name.name)
    }

    /// Resolves and lays out a class's member list. Returns the members
    /// and whether layout failed (an unknown-size member type).
    fn class_members(
        &mut self,
        cd: &'a ClassDecl,
        self_id: ClassId,
        base_size: i64,
    ) -> (Vec<MemberInfo>, bool) {
        let mut members = Vec::new();
        let mut failed = false;
        let mut offset: i64 = base_size;
        let mut explicit_next: Option<i64> = None;
        for m in &cd.members {
            match m {
                ClassMember::Offset(e) => {
                    explicit_next = self.fold(e).map(|c| c.as_int());
                }
                // Nested anonymous unions: layout unsupported (HC-TYP-18,
                // the enclosing declaration was diagnosed); skipped.
                ClassMember::Union(_) => {}
                ClassMember::Var(p) => {
                    let name = p.name.clone().map(|n| n.name).unwrap_or_default();
                    let ty = self.decl_ty(&p.ty, &p.dims);
                    // A direct member of its own (still-laying-out) class
                    // cannot terminate: recursion guard.
                    if let TypeDef::Class(c) = self.store.get(ty)
                        && (*c == self_id || self.store.layout_in_progress(*c))
                    {
                        self.diag(
                            DiagId::RecursiveClassLayout,
                            p.span,
                            vec![Arg::Text(name.to_string())],
                        );
                        failed = true;
                        explicit_next = None;
                        continue;
                    }
                    let off = explicit_next.take().unwrap_or(offset);
                    let size = match self.member_size(ty, p.span, &name) {
                        Some(s) => s,
                        None => {
                            failed = true;
                            explicit_next = None;
                            continue;
                        }
                    };
                    offset = off.saturating_add(size);
                    let (dim, meta) = self.member_shape(ty, p);
                    members.push(MemberInfo {
                        name,
                        ty,
                        offset: off,
                        dim,
                        size,
                        meta,
                    });
                }
            }
        }
        (members, failed)
    }

    /// The layout size of one member: undefined-size members (arrays
    /// without dimensions, unresolved types) raise
    /// [`DiagId::SizeUndefined`].
    fn member_size(&mut self, ty: TypeId, span: crate::diag::Span, name: &str) -> Option<i64> {
        match self.store.size_of(ty) {
            Some(n) => Some(n),
            None => {
                if !matches!(self.store.get(ty), TypeDef::Error) {
                    // An `Error` member type was already diagnosed at
                    // resolution; do not double-report.
                    self.diag(
                        DiagId::SizeUndefined,
                        span,
                        vec![Arg::Text(name.to_string())],
                    );
                }
                None
            }
        }
    }

    /// The array shape and reflective metadata of a member (its
    /// dimension, if any, and its `MemberMeta` clauses).
    fn member_shape(&self, ty: TypeId, p: &ast::Param) -> (Option<i64>, Vec<ast::MemberMeta>) {
        let dim = match self.store.get(ty) {
            TypeDef::Array { dim, .. } => *dim,
            _ => None,
        };
        (dim, p.meta.clone())
    }
}

// ---------------------------------------------------------------------------
// Variables and functions
// ---------------------------------------------------------------------------

impl<'a> Analyzer<'a, '_> {
    /// The linkage of a plain (non-`extern`-family) declaration from its
    /// `static`/`public` flags.
    fn plain_linkage(static_: bool, public: bool) -> Linkage {
        if public {
            Linkage::Public
        } else if static_ {
            Linkage::Static
        } else {
            Linkage::Defined
        }
    }

    /// Declares a top-level variable: binds in the root scope, records
    /// the [`GlobalInfo`], folds a constant initializer when present.
    fn declare_global_var(&mut self, p: &'a ast::Param, linkage: Linkage) {
        let linkage = if linkage == Linkage::Defined {
            Self::plain_linkage(p.static_, false)
        } else {
            linkage
        };
        let name = p.name.clone().map(|n| n.name).unwrap_or_default();
        if name.is_empty() {
            // An unnamed global is meaningless; the permissive rule
            // skips it (no catalogued condition covers it).
            return;
        }
        // Array dimensions: an explicit non-positive dimension is an
        // invalid size (HC-TYP-12); an unspecified dimension is fine.
        let ty = self.decl_ty(&p.ty, &p.dims);
        self.check_decl_dims(&p.dims, p.span);
        // Redefinition: an existing binding in the root scope. Built-in
        // shadowing is allowed silently; `import` names refuse
        // redefinition ([`DiagId::DefineImportedSymbol`]).
        let existing = self.scopes[0].lookup_in_self(&name);
        if let Some(id) = existing {
            match self.sym(id) {
                Symbol::FloatConst { .. } | Symbol::Intrinsic(_) => {
                    // Built-in shadow: allowed.
                }
                Symbol::Var(v) if v.linkage == Linkage::Import => {
                    self.diag(
                        DiagId::DefineImportedSymbol,
                        p.span,
                        vec![Arg::Text(name.to_string())],
                    );
                }
                Symbol::Var(v) if v.linkage == Linkage::Extern => {
                    // `extern`-then-define: the forward reference is
                    // fulfilled (recorded decision).
                }
                Symbol::Class(_) => {
                    // Class names namespace separately (recorded
                    // decision; the reference's hash tables are per-kind).
                }
                _ => {
                    self.diag(
                        DiagId::Redefinition,
                        p.span,
                        vec![Arg::Text(name.to_string())],
                    );
                }
            }
        }
        let init_const = p.init.as_ref().and_then(|e| self.fold(e));
        let id = self.push_symbol(Symbol::Var(VarSymbol {
            ty,
            linkage,
            span: p.span,
            is_param: false,
            static_: p.static_,
            no_warn: false,
            used: init_const.is_some(),
        }));
        self.scopes[0].bind(name.clone(), id);
        self.globals.push(GlobalInfo {
            name,
            ty,
            linkage,
            span: p.span,
            init: p.init.as_ref(),
            init_const,
        });
        // Fold the initializer in expression context too (diagnostics on
        // non-constant global initializers stay silent permissively).
        if let Some(i) = p.init.as_ref() {
            self.expr(i);
        }
    }

    /// Validates declaration array dimensions: an explicit dimension
    /// that folds to zero or below is an invalid size (HC-TYP-12);
    /// non-foldable dimensions stay unspecified (M2 permissive rule).
    fn check_decl_dims(&mut self, dims: &[ArrayDim], _span: crate::diag::Span) {
        for d in dims {
            if let Some(e) = &d.count
                && let Some(Const::Int(n)) = self.fold(e)
                && n <= 0
            {
                self.diag(DiagId::InvalidArraySize, d.span, vec![Arg::Int(n)]);
            }
        }
    }

    /// Declares a local variable: binds in the current scope (shadowing
    /// is allowed), records the parameter-less `VarSymbol`.
    fn declare_local_var(&mut self, p: &'a ast::Param) {
        let name = p.name.clone().map(|n| n.name).unwrap_or_default();
        if name.is_empty() {
            return;
        }
        self.check_decl_dims(&p.dims, p.span);
        let ty = self.decl_ty(&p.ty, &p.dims);
        let id = self.push_symbol(Symbol::Var(VarSymbol {
            ty,
            linkage: Self::plain_linkage(p.static_, false),
            span: p.span,
            is_param: false,
            static_: p.static_,
            no_warn: false,
            used: false,
        }));
        // Local redefinition in the same block: allowed (the reference
        // overwrites); not a catalogued diagnostic for locals.
        let depth = self.scopes.len();
        self.scopes[depth - 1].bind(name, id);
        if let Some(i) = p.init.as_ref() {
            self.expr(i);
        }
    }

    /// Declares a function (definition or prototype) and walks its body
    /// when present. Handles declaration-order forward references and
    /// prototype→definition linkage upgrades.
    fn declare_fun(&mut self, f: &'a FunDecl, linkage: Linkage, _sys_name: Option<&str>) {
        let name = match &f.name {
            Some(n) => n.name.clone(),
            // Function-pointer declarator with a name — the parser
            // records the name; absent only for anonymous forms.
            None => return,
        };
        let linkage = if linkage == Linkage::Defined {
            Self::plain_linkage(f.flags.static_, f.flags.public)
        } else {
            linkage
        };
        // Resolve the return type and parameters.
        let ret = self.resolve_ty(&f.ret);
        let mut params = Vec::with_capacity(f.params.len());
        for p in &f.params {
            let (has_default, lastclass) = match &p.init {
                Some(Expr::Ident(i)) if &*i.name == "lastclass" => (true, true),
                Some(_) => (true, false),
                None => (false, false),
            };
            // A parameter with array dimensions is not representable in
            // the C-family call model; HolyC decays them to pointers —
            // recorded permissively (no catalogued condition).
            let base_ty = if p.dims.is_empty() {
                self.resolve_ty(&p.ty)
            } else {
                let elem = self.resolve_ty(&p.ty);
                self.store.intern(TypeDef::Ptr(elem))
            };
            params.push(FunParam {
                name: p.name.clone().map(|n| n.name),
                ty: base_ty,
                ty_name: Some(Self::ty_plain_name(&p.ty)),
                has_default,
                default_is_lastclass: lastclass,
            });
        }
        let idx = self.functions.len();
        self.functions.push(FunInfo {
            name: name.clone(),
            span: f.span,
            ret,
            params,
            variadic: f.variadic,
            flags: f.flags,
            linkage,
            body: f.body.as_ref(),
            has_body: f.body.is_some(),
            intern_opcode: None,
        });
        // Bind the name (before the body: recursion must resolve).
        let existing = self.lookup(&name);
        let is_new_binding = match existing {
            Some(id) => match self.sym(id) {
                Symbol::Fun(old) => {
                    if self.functions[*old].linkage == Linkage::Import {
                        // Defining an `import`-declared function:
                        // catalogued (HC-ERR).
                        self.diag(
                            DiagId::DefineImportedSymbol,
                            f.span,
                            vec![Arg::Text(name.to_string())],
                        );
                    } else if self.functions[*old].has_body {
                        self.diag(
                            DiagId::Redefinition,
                            f.span,
                            vec![Arg::Text(name.to_string())],
                        );
                    }
                    // A definition replaces a prototype; a redundant
                    // re-prototype of a definition is silent (the
                    // reference tolerates repeated prototypes).
                    false
                }
                Symbol::FloatConst { .. } | Symbol::Intrinsic(_) | Symbol::Class(_) => {
                    // Built-in/class shadow: the reference's hash table
                    // namespaces classes separately from functions and
                    // variables; a function named like a class coexists.
                    true
                }
                Symbol::Var(v) if v.linkage == Linkage::Import => {
                    // Defining an `import`-declared symbol: catalogued.
                    self.diag(
                        DiagId::DefineImportedSymbol,
                        f.span,
                        vec![Arg::Text(name.to_string())],
                    );
                    false
                }
                _ => {
                    self.diag(
                        DiagId::Redefinition,
                        f.span,
                        vec![Arg::Text(name.to_string())],
                    );
                    false
                }
            },
            None => true,
        };
        if is_new_binding {
            let id = self.push_symbol(Symbol::Fun(idx));
            self.scopes[0].bind(name.clone(), id);
        } else if let Some(id) = existing {
            // Keep the index fresh (prototype may predate the body).
            if let Symbol::Fun(old) = self.sym_mut(id) {
                *old = idx;
            }
        }
        if let Some(body) = f.body.as_ref() {
            self.fun_body(idx, body);
        }
    }

    /// Walks one function body in its own scope; validates returns,
    /// resolves `goto` targets, and reports missing/unnecessary returns.
    fn fun_body(&mut self, fun_idx: usize, body: &'a Block) {
        let outer = self.fctx.replace(FunCtx {
            returns_value: false,
            ret_novalue: false,
            labels: HashMap::new(),
            gotos: Vec::new(),
        });
        let ret_novalue = self.is_novalue(self.functions[fun_idx].ret);
        let (is_variadic, params) = {
            let info = &self.functions[fun_idx];
            (info.variadic, info.params.clone())
        };
        let mut param_ids: Vec<(Box<str>, SymId)> = Vec::with_capacity(params.len());
        for p in &params {
            let id = self.push_symbol(Symbol::Var(VarSymbol {
                ty: p.ty,
                linkage: Linkage::Defined,
                span: no_span(),
                is_param: true,
                static_: false,
                no_warn: true, // parameters never warn unused.
                used: false,
            }));
            param_ids.push((p.name.clone().unwrap_or_default(), id));
        }
        if let Some(ctx) = self.fctx.as_mut() {
            ctx.ret_novalue = ret_novalue;
        }
        // Parameter scope.
        self.push_scope();
        {
            let top = self.scopes.len() - 1;
            for (n, id) in param_ids {
                if !n.is_empty() {
                    self.scopes[top].bind(n, id);
                }
            }
            if is_variadic {
                // `argc`/`argv[]`: the synthesized variadic pair
                // (PrsVar.HC's PrsDotDotDot; `argv` dimension 127 per
                // the reference's "close enough" bound).
                let argc_ty = self.ty_i64;
                let argv_elem = self.ty_i64;
                let argv_ty = self.store.intern(TypeDef::Array {
                    elem: argv_elem,
                    dim: Some(127),
                });
                let argc = self.push_symbol(Symbol::Var(VarSymbol {
                    ty: argc_ty,
                    linkage: Linkage::Defined,
                    span: no_span(),
                    is_param: true,
                    static_: false,
                    no_warn: true,
                    used: false,
                }));
                let argv = self.push_symbol(Symbol::Var(VarSymbol {
                    ty: argv_ty,
                    linkage: Linkage::Defined,
                    span: no_span(),
                    is_param: true,
                    static_: false,
                    no_warn: true,
                    used: false,
                }));
                let top = self.scopes.len() - 1;
                self.scopes[top].bind(Box::from("argc"), argc);
                self.scopes[top].bind(Box::from("argv"), argv);
            }
        }
        self.block(body);
        self.pop_scope();
        // Missing return value: a body that completes without any
        // `return expr` in a value-returning function.
        let returns_value = self.fctx.as_ref().is_some_and(|c| c.returns_value);
        if !returns_value && !self.is_novalue(self.functions[fun_idx].ret) {
            let span = self.functions[fun_idx].span;
            self.diag(DiagId::MissingReturnValue, span, Vec::new());
        }
        // `goto` resolution against the body's label set.
        if let Some(ctx) = self.fctx.take() {
            for (label, span) in ctx.gotos {
                if !ctx.labels.contains_key(&*label) {
                    self.diag(
                        DiagId::UndefinedLabel,
                        span,
                        vec![Arg::Text(label.to_string())],
                    );
                }
            }
        }
        self.fctx = outer;
    }
}

// ---------------------------------------------------------------------------
// Extern-family declarations
// ---------------------------------------------------------------------------

impl<'a> Analyzer<'a, '_> {
    /// Maps a [`Bind`] to its linkage form.
    fn bind_linkage(bind: &Bind) -> Linkage {
        match bind {
            Bind::Plain => Linkage::Defined,
            Bind::Extern => Linkage::Extern,
            Bind::Import => Linkage::Import,
            Bind::UnderscoreExtern(_) => Linkage::UnderscoreExtern,
            Bind::UnderscoreImport(_) => Linkage::UnderscoreImport,
            Bind::Intern(_) => Linkage::Intern,
        }
    }

    /// The `_`-family system symbol of a bind, if any.
    fn bind_system_name(bind: &Bind) -> Option<&str> {
        match bind {
            Bind::UnderscoreExtern(id) | Bind::UnderscoreImport(id) => Some(&id.name),
            _ => None,
        }
    }

    /// Declares one `extern`-family statement: each item binds under the
    /// statement's binding form and is recorded in the unresolved-extern
    /// table for the embedder's resolver (JIT) / relocation input (AOT).
    fn declare_extern(&mut self, e: &'a ExternDecl) {
        let linkage = Self::bind_linkage(&e.bind);
        let sys_name = Self::bind_system_name(&e.bind).map(str::to_string);
        for item in &e.decls {
            match item {
                ExternItem::Fun(f) => {
                    // `import` in JIT mode: the reference rejects it
                    // (nothing to import into a freshly built JIT image).
                    if linkage == Linkage::Import && self.lx.opts().mode == CompileMode::Jit {
                        self.diag(DiagId::ImportNotNeeded, f.span, Vec::new());
                    }
                    // An `import` name refuses later definition.
                    let name = f.name.clone().map(|n| n.name).unwrap_or_default();
                    if !name.is_empty() {
                        self.record_extern(&name, e.span, sys_name.as_deref(), linkage);
                    }
                    self.declare_fun(f, linkage, sys_name.as_deref());
                }
                ExternItem::Var(p) => {
                    let name = p.name.clone().map(|n| n.name).unwrap_or_default();
                    if linkage == Linkage::Import && self.lx.opts().mode == CompileMode::Jit {
                        self.diag(DiagId::ImportNotNeeded, p.span, Vec::new());
                    }
                    if !name.is_empty() {
                        self.record_extern(&name, e.span, sys_name.as_deref(), linkage);
                    }
                    self.declare_global_var(p, linkage);
                }
                ExternItem::Class(cd) => {
                    self.declare_class(cd, linkage, sys_name.as_deref());
                }
            }
        }
    }

    /// Records an unresolved external reference (deduplicated by name:
    /// the reference's extern table holds one entry per symbol).
    fn record_extern(
        &mut self,
        name: &str,
        span: crate::diag::Span,
        sys_name: Option<&str>,
        linkage: Linkage,
    ) {
        if self.externs.iter().any(|e| &*e.name == name) {
            return;
        }
        self.externs.push(ExternRef {
            name: Box::from(name),
            span,
            system_name: sys_name.map(Box::from),
            linkage,
        });
    }
}

// ---------------------------------------------------------------------------
// Expressions
// ---------------------------------------------------------------------------

/// The permissive value of an evaluated expression.
///
/// Sema does not type-check: every expression produces a [`Val`] whose
/// type may be the `Error` fallback; the fields carry just enough
/// information for the catalogued diagnostics (lvalue/addressability,
/// call resolution) and constant folding.
#[derive(Debug, Clone, Default)]
struct Val {
    /// The expression's type (`Error` when unresolved).
    ty: TypeId,
    /// The folded constant, when the expression folds.
    konst: Option<Const>,
    /// Whether the expression is an assignable lvalue.
    lvalue: bool,
    /// The function index when the expression resolved to a function
    /// symbol (call checking, address-of diagnostics).
    fun: Option<usize>,
    /// The intrinsic when the expression resolved to one.
    intrinsic: Option<Intrinsic>,
    /// Whether the expression is a type name in value position (call
    /// reinterpretation: `x(Type)`).
    is_type: bool,
}

impl Val {
    /// A fresh value of the given type.
    fn of(ty: TypeId) -> Self {
        Self {
            ty,
            ..Self::default()
        }
    }
}

impl<'a> Analyzer<'a, '_> {
    /// Evaluates one expression permissively, returning its [`Val`].
    fn expr(&mut self, e: &'a Expr) -> Val {
        match e {
            Expr::Lit(lit) => self.lit(lit.clone()),
            Expr::Ident(id) => self.ident(id),
            Expr::Dollar { .. } => {
                // `$$` in an expression: the instruction address (M3
                // materializes); never a compile-time constant here.
                Val::of(self.ty_i64)
            }
            Expr::Defined { name, span } => self.defined(name.as_ref(), *span),
            Expr::SizeOf { target, stars, .. } => self.sizeof_expr(target, *stars),
            Expr::Offset { target, span } => self.offset_expr(target, *span),
            Expr::Unary {
                op,
                expr: inner,
                span,
            } => self.unary(*op, inner, *span),
            Expr::Binary { op, lhs, rhs, span } => self.binary(*op, lhs, rhs, *span),
            Expr::Assign {
                op,
                target,
                value,
                span,
            } => self.assign(*op, target, value, *span),
            Expr::Call { callee, args, span } => self.call(callee, args, *span),
            Expr::ImplicitCall { fmt, args, span } => self.implicit_call(fmt, args, *span),
            Expr::InitList { items, .. } => {
                for item in items {
                    self.expr(item);
                }
                Val {
                    ty: self.ty_error,
                    ..Val::default()
                }
            }
            Expr::Index { base, index, span } => self.index(base, index, *span),
            Expr::Member {
                base, name, arrow, ..
            } => self.member(base, name, *arrow),
            Expr::PostIncDec {
                op,
                expr: inner,
                span,
            } => self.post_incdec(*op, inner, *span),
            Expr::Cast {
                expr: inner,
                ty,
                span,
            } => self.cast(inner, ty, *span),
        }
    }

    fn lit(&mut self, lit: crate::parser::ast::ExprLit) -> Val {
        match lit {
            crate::parser::ast::ExprLit::Int(n) => Val {
                ty: self.ty_i64,
                konst: Some(Const::Int(n)),
                ..Val::default()
            },
            crate::parser::ast::ExprLit::Char(n) => Val {
                ty: self.ty_i64,
                konst: Some(Const::Int(n)),
                ..Val::default()
            },
            crate::parser::ast::ExprLit::Float(f) => Val {
                ty: self.ty_f64,
                konst: Some(Const::Float(f)),
                ..Val::default()
            },
            crate::parser::ast::ExprLit::Str(_) => {
                // A string literal is an address (pointer semantics);
                // the bytes themselves lower with M3.
                Val::of(self.ty_u8ptr)
            }
        }
    }

    fn ident(&mut self, id: &'a Ident) -> Val {
        match self.lookup(&id.name) {
            Some(sid) => {
                // Mark a variable reference (unused-local check) before
                // reading the symbol's shape.
                if let Symbol::Var(vm) = self.sym_mut(sid) {
                    vm.used = true;
                }
                match self.sym(sid) {
                    Symbol::Var(_) => Val {
                        ty: self.var_ty(sid),
                        lvalue: true,
                        ..Val::default()
                    },
                    Symbol::Fun(idx) => Val {
                        ty: self.ty_error,
                        fun: Some(*idx),
                        ..Val::default()
                    },
                    Symbol::Class(cid) => {
                        let ty = self.store.intern(TypeDef::Class(*cid));
                        Val {
                            ty,
                            is_type: true,
                            ..Val::default()
                        }
                    }
                    Symbol::FloatConst { value } => Val {
                        ty: self.ty_f64,
                        konst: Some(Const::Float(*value)),
                        ..Val::default()
                    },
                    Symbol::Intrinsic(i) => Val {
                        ty: self.ty_error,
                        intrinsic: Some(*i),
                        ..Val::default()
                    },
                }
            }
            None => {
                // Unresolved identifier in an expression: the reference's
                // "Illegal fwd ref" violation (PrsExp.HC:839). Analysis
                // continues with the permissive fallback.
                self.diag(
                    DiagId::IllegalForwardRef,
                    id.span,
                    vec![Arg::Text(id.name.to_string())],
                );
                Val {
                    ty: self.ty_error,
                    ..Val::default()
                }
            }
        }
    }

    /// The type of a variable symbol (borrow-safe accessor).
    fn var_ty(&self, sid: SymId) -> TypeId {
        match self.sym(sid) {
            Symbol::Var(v) => v.ty,
            _ => self.ty_error,
        }
    }

    /// `defined X` / `defined(X)`: TRUE for a declared type or symbol,
    /// FALSE otherwise. A non-identifier subject already folded to FALSE
    /// in the parser (name is `None`).
    fn defined(&mut self, name: Option<&Ident>, span: crate::diag::Span) -> Val {
        let present =
            name.is_some_and(|n| self.is_type_name(&n.name) || self.lookup(&n.name).is_some());
        let _ = span;
        Val {
            ty: self.ty_i64,
            konst: Some(Const::Int(i64::from(present))),
            ..Val::default()
        }
    }

    /// `sizeof X.y*` / `sizeof(X.y*)`: the operand is a type or member
    /// path. Diagnostics: operand not a type ([`DiagId::SizeOfOperandNotType`]
    /// is parser-owned; here a non-class member path raises
    /// [`DiagId::NotAClass`]), unknown member
    /// ([`DiagId::UnknownMember`]), undefined size
    /// ([`DiagId::SizeUndefined`]).
    fn sizeof_expr(&mut self, target: &'a Expr, stars: u8) -> Val {
        let mut path: Vec<String> = Vec::new();
        let root = match self.sizeof_path_root(target, &mut path) {
            Some(r) => r,
            None => return Val::of(self.ty_i64),
        };
        let mut cur = match self.root_type_for(&root) {
            Some(t) => t,
            None => {
                self.diag(
                    DiagId::NotAClass,
                    target_span(target),
                    vec![Arg::Text(root.clone())],
                );
                return Val::of(self.ty_i64);
            }
        };
        for m in &path {
            let class = match self.deref_to_class(cur, target_span(target)) {
                Some(c) => c,
                None => return Val::of(self.ty_i64),
            };
            match self.find_member(class, m) {
                Some(member) => cur = member.ty,
                None => {
                    self.diag(
                        DiagId::UnknownMember,
                        target_span(target),
                        vec![Arg::Text(m.clone())],
                    );
                    return Val::of(self.ty_i64);
                }
            }
        }
        let size = if stars > 0 {
            Some(PTR_SIZE)
        } else {
            self.store.size_of(cur)
        };
        match size {
            Some(n) => Val {
                ty: self.ty_i64,
                konst: Some(Const::Int(n)),
                ..Val::default()
            },
            None => {
                self.diag(DiagId::SizeUndefined, target_span(target), Vec::new());
                Val::of(self.ty_i64)
            }
        }
    }

    /// Extracts the root name and member path of a sizeof/offset operand.
    fn sizeof_path_root(&mut self, e: &Expr, path: &mut Vec<String>) -> Option<String> {
        match e {
            Expr::Ident(id) => {
                // Consume the identifier itself (resolving it here would
                // double-report when the root is a type).
                Some(id.name.to_string())
            }
            Expr::Member { base, name, .. } => {
                let root = self.sizeof_path_root(base, path)?;
                path.push(name.name.to_string());
                Some(root)
            }
            _ => None,
        }
    }

    /// The type a sizeof/offset root name denotes (type first, then
    /// variable — a class name shadows nothing here).
    fn root_type_for(&mut self, name: &str) -> Option<TypeId> {
        if let Some(idx) = BUILTIN_TYPES.iter().position(|t| t.name == name) {
            return Some(self.store.intern(TypeDef::Builtin(idx as u32)));
        }
        if let Some(cid) = self.store.class_by_name(name) {
            return Some(self.store.intern(TypeDef::Class(cid)));
        }
        let id = self.scopes[0].lookup(&self.scopes, name)?;
        match self.sym(id) {
            Symbol::Var(v) => Some(v.ty),
            Symbol::Class(cid) => Some(self.store.intern(TypeDef::Class(*cid))),
            _ => None,
        }
    }

    /// Strips pointer levels toward a class, diagnosing
    /// [`DiagId::NotAClass`] when the chain bottoms out at a non-class.
    fn deref_to_class(&mut self, ty: TypeId, span: crate::diag::Span) -> Option<ClassId> {
        let mut cur = ty;
        loop {
            match self.store.get(cur) {
                TypeDef::Class(c) => return Some(*c),
                TypeDef::Ptr(p) => cur = *p,
                _ => {
                    self.diag(DiagId::NotAClass, span, Vec::new());
                    return None;
                }
            }
        }
    }

    /// `offset(X.y.z)`: the byte offset of a member path (base classes
    /// fold in: a derived member's offset includes the base size).
    fn offset_expr(&mut self, target: &'a Expr, span: crate::diag::Span) -> Val {
        let mut path: Vec<String> = Vec::new();
        let root = match self.sizeof_path_root(target, &mut path) {
            Some(r) => r,
            None => {
                self.diag(DiagId::SizeOfOperandNotType, span, Vec::new());
                return Val::of(self.ty_i64);
            }
        };
        if path.is_empty() {
            // `offset(X)` without a member link: catalogued condition.
            self.diag(DiagId::OffsetNeedsDotMember, span, Vec::new());
            return Val::of(self.ty_i64);
        }
        let cur = match self.root_type_for(&root) {
            Some(t) => t,
            None => {
                self.diag(DiagId::NotAClass, span, vec![Arg::Text(root.clone())]);
                return Val::of(self.ty_i64);
            }
        };
        let mut total: i64 = 0;
        let mut cur = cur;
        for m in &path {
            let class = match self.deref_to_class(cur, span) {
                Some(c) => c,
                None => return Val::of(self.ty_i64),
            };
            match self.find_member(class, m) {
                Some(member) => {
                    total = total.checked_add(member.offset).unwrap_or(i64::MAX);
                    cur = member.ty;
                }
                None => {
                    self.diag(DiagId::UnknownMember, span, vec![Arg::Text(m.clone())]);
                    return Val::of(self.ty_i64);
                }
            }
        }
        Val {
            ty: self.ty_i64,
            konst: Some(Const::Int(total)),
            ..Val::default()
        }
    }

    fn unary(
        &mut self,
        op: crate::parser::ast::UnOp,
        inner: &'a Expr,
        span: crate::diag::Span,
    ) -> Val {
        match op {
            crate::parser::ast::UnOp::Deref => {
                let v = self.expr(inner);
                match self.store.get(v.ty) {
                    TypeDef::Ptr(p) => Val::of(*p),
                    TypeDef::Error => v,
                    // Dereferencing a non-pointer is not catalogued: the
                    // permissive rule keeps the operand type.
                    _ => v,
                }
            }
            crate::parser::ast::UnOp::Addr => {
                let v = self.expr(inner);
                // `&ExternFun` is catalogued (HC-EXP); other function
                // addresses are allowed; non-addressable values raise
                // "Must be address, not value".
                if let Some(idx) = v.fun {
                    let linkage = self.functions[idx].linkage;
                    if matches!(
                        linkage,
                        Linkage::Extern
                            | Linkage::Import
                            | Linkage::UnderscoreExtern
                            | Linkage::UnderscoreImport
                    ) {
                        let name = self.functions[idx].name.clone();
                        self.diag(
                            DiagId::AddrOfExternFun,
                            span,
                            vec![Arg::Text(name.to_string())],
                        );
                    }
                    let ret = self.functions[idx].ret;
                    return Val {
                        ty: self.store.intern(TypeDef::Ptr(ret)),
                        ..Val::default()
                    };
                }
                if !v.lvalue && !v.is_type && !matches!(self.store.get(v.ty), TypeDef::Error) {
                    self.diag(DiagId::NotAddressable, span, Vec::new());
                }
                Val {
                    ty: self.store.intern(TypeDef::Ptr(v.ty)),
                    ..Val::default()
                }
            }
            crate::parser::ast::UnOp::PreInc | crate::parser::ast::UnOp::PreDec => {
                let v = self.expr(inner);
                self.check_lvalue(&v, span);
                v
            }
            other => {
                let v = self.expr(inner);
                // `!`, unary `+`/`-`, `~`: value-preserving; the result
                // type follows the operand (permissive).
                let konst = match (other, v.konst.clone()) {
                    (crate::parser::ast::UnOp::Not, Some(Const::Int(n))) => {
                        Some(Const::Int(i64::from(n == 0)))
                    }
                    (crate::parser::ast::UnOp::Neg, Some(Const::Int(n))) => {
                        Some(Const::Int(n.wrapping_neg()))
                    }
                    (crate::parser::ast::UnOp::BCompl, Some(Const::Int(n))) => Some(Const::Int(!n)),
                    (crate::parser::ast::UnOp::Neg, Some(Const::Float(f))) => {
                        Some(Const::Float(-f))
                    }
                    _ => None,
                };
                let konst = match konst {
                    Some(k) => Some(k),
                    None => v.konst.clone(),
                };
                Val { konst, ..v }
            }
        }
    }

    /// The assignment-lvalue check shared by `=`, `op=`, `++`, `--`.
    fn check_lvalue(&mut self, v: &Val, span: crate::diag::Span) {
        if v.lvalue || v.fun.is_some() || v.intrinsic.is_some() {
            return;
        }
        // An `Error`-typed expression came from unresolved input already
        // diagnosed; do not double-report.
        if matches!(self.store.get(v.ty), TypeDef::Error) {
            return;
        }
        self.diag(DiagId::NotAssignable, span, Vec::new());
    }

    fn binary(
        &mut self,
        op: crate::parser::ast::BinOp,
        lhs: &'a Expr,
        rhs: &'a Expr,
        span: crate::diag::Span,
    ) -> Val {
        let l = self.expr(lhs);
        let r = self.expr(rhs);
        // Pointer arithmetic keeps the pointer type; a float operand
        // makes the expression float; otherwise the left type wins.
        let ty = if matches!(self.store.get(l.ty), TypeDef::Ptr(_))
            || matches!(self.store.get(r.ty), TypeDef::Ptr(_))
        {
            if matches!(self.store.get(l.ty), TypeDef::Ptr(_)) {
                l.ty
            } else {
                r.ty
            }
        } else if self.is_float(l.ty) || self.is_float(r.ty) {
            self.ty_f64
        } else {
            l.ty
        };
        let konst = match (l.konst, r.konst) {
            (Some(Const::Int(a)), Some(Const::Int(b))) => {
                constfold::fold_int_bin(op, a, b).map(Const::Int)
            }
            (Some(a), Some(b)) => {
                let (x, y) = (a.as_float(), b.as_float());
                match op {
                    crate::parser::ast::BinOp::Add => Some(Const::Float(x + y)),
                    crate::parser::ast::BinOp::Sub => Some(Const::Float(x - y)),
                    crate::parser::ast::BinOp::Mul => Some(Const::Float(x * y)),
                    crate::parser::ast::BinOp::Div => Some(Const::Float(x / y)),
                    crate::parser::ast::BinOp::Pow => Some(Const::Float(x.powf(y))),
                    _ => None,
                }
            }
            _ => None,
        };
        let _ = span;
        Val {
            ty,
            konst,
            ..Val::default()
        }
    }

    fn is_float(&self, ty: TypeId) -> bool {
        matches!(self.store.get(ty), TypeDef::Builtin(i)
            if BUILTIN_TYPES[*i as usize].signedness == Signedness::Float)
    }

    fn assign(
        &mut self,
        op: crate::parser::ast::AssignOp,
        target: &'a Expr,
        value: &'a Expr,
        span: crate::diag::Span,
    ) -> Val {
        let t = self.expr(target);
        self.check_lvalue(&t, span);
        let v = self.expr(value);
        let konst = match (t.konst, v.konst) {
            (Some(Const::Int(a)), Some(Const::Int(b))) => {
                constfold::fold_assign(op, a, b).map(Const::Int)
            }
            _ => None,
        };
        Val {
            ty: t.ty,
            konst,
            ..Val::default()
        }
    }

    fn index(&mut self, base: &'a Expr, index: &'a Expr, span: crate::diag::Span) -> Val {
        let b = self.expr(base);
        self.expr(index);
        match self.store.get(b.ty) {
            TypeDef::Array { elem, .. } => Val::of(*elem),
            TypeDef::Ptr(p) => Val::of(*p),
            // Indexing a scalar: "Not array or ptr". The Error fallback
            // stays silent (already diagnosed).
            TypeDef::Error => b,
            _ => {
                self.diag(DiagId::NotIndexable, span, Vec::new());
                b
            }
        }
    }

    fn member(&mut self, base: &'a Expr, name: &'a Ident, arrow: bool) -> Val {
        let b = self.expr(base);
        let class = if arrow {
            // `p->m` on a pointer strips one level; a non-pointer base
            // is permissive (the class lookup still applies).
            match self.store.get(b.ty) {
                TypeDef::Ptr(p) => *p,
                _ => b.ty,
            }
        } else {
            b.ty
        };
        let class_id = match self.store.get(class) {
            TypeDef::Class(c) => *c,
            TypeDef::Error => return b,
            _ => {
                self.diag(
                    DiagId::NotAClass,
                    name.span,
                    vec![Arg::Text(self.store.render(class))],
                );
                return Val::of(self.ty_error);
            }
        };
        match self.find_member(class_id, &name.name) {
            Some(m) => Val {
                ty: m.ty,
                lvalue: true,
                ..Val::default()
            },
            None => {
                self.diag(
                    DiagId::UnknownMember,
                    name.span,
                    vec![Arg::Text(name.name.to_string())],
                );
                Val::of(self.ty_error)
            }
        }
    }

    /// Finds a member through the base-class chain (offsets are
    /// absolute: the derived layout starts after the base).
    fn find_member(&self, class: ClassId, name: &str) -> Option<&MemberInfo> {
        let mut cur = Some(class);
        while let Some(cid) = cur {
            let info = self.store.class(cid)?;
            if let Some(m) = info.member(name) {
                return Some(m);
            }
            cur = info.base;
        }
        None
    }

    fn post_incdec(
        &mut self,
        op: crate::parser::ast::PostOp,
        inner: &'a Expr,
        span: crate::diag::Span,
    ) -> Val {
        let v = self.expr(inner);
        self.check_lvalue(&v, span);
        let _ = op;
        v
    }

    /// The postfix cast `expr (Type)`: the operand keeps its value; the
    /// result carries the target type (value model: truncate on store,
    /// extend on load — M3 materializes the conversion nodes).
    fn cast(&mut self, inner: &'a Expr, ty: &'a ast::Ty, span: crate::diag::Span) -> Val {
        self.expr(inner);
        let target = self.resolve_ty(ty);
        let _ = span;
        Val {
            ty: target,
            ..Val::default()
        }
    }
}

impl<'a> Analyzer<'a, '_> {
    /// A function call. Resolution order: function symbol → intrinsic →
    /// function-pointer variable → (reinterpreted) type cast `x(Type)`.
    /// Arity is checked against the declaration: too few arguments
    /// (without defaults) or too many (without `...`) raise
    /// [`DiagId::CallArgumentCount`]; empty slots require a default.
    fn call(&mut self, callee: &'a Expr, args: &'a [ast::Arg], span: crate::diag::Span) -> Val {
        // Reinterpreted cast: `x(Type)` where the callee is a type name
        // and not a function symbol. The reference parses this as a
        // call; sema reinterprets it as the postfix cast.
        if let Expr::Ident(id) = callee
            && self.is_type_name(&id.name)
        {
            {
                // Evaluate the callee operand for its diagnostics only.
                if let Some(cid) = self.lookup(&id.name) {
                    if matches!(
                        self.sym(cid),
                        Symbol::Var(_) | Symbol::Fun(_) | Symbol::Intrinsic(_)
                    ) {
                        // A value/function symbol of the same name wins:
                        // fall through to the real call path below.
                    } else {
                        let target = self.resolve_named_ty(id, 0, id.span);
                        return Val::of(target);
                    }
                } else {
                    let target = self.resolve_named_ty(id, 0, id.span);
                    return Val::of(target);
                }
            }
        }
        let cv = self.expr(callee);
        // Evaluate arguments (empty slots contribute nothing).
        for a in args {
            if let Some(e) = &a.expr {
                self.expr(e);
            }
        }
        if let Some(idx) = cv.fun {
            // Snapshot the declaration shape (the function table is
            // borrowed immutably; diagnostics need `&mut self`).
            let (n_params, variadic, defaults, ret) = {
                let info = &self.functions[idx];
                (
                    info.params.len(),
                    info.variadic,
                    info.params
                        .iter()
                        .map(|p| p.has_default)
                        .collect::<Vec<bool>>(),
                    info.ret,
                )
            };
            let empty: Vec<usize> = args
                .iter()
                .enumerate()
                .filter(|(_, a)| a.expr.is_none())
                .map(|(i, _)| i)
                .collect();
            if !call_arity_ok(args.len(), &empty, n_params, variadic, &defaults) {
                self.diag(
                    DiagId::CallArgumentCount,
                    span,
                    vec![Arg::Int(args.len() as i64), Arg::Int(n_params as i64)],
                );
            }
            // `lastclass` defaults: the parameter type is the previous
            // parameter's class, as a pointer (method-self convention).
            return Val::of(ret);
        }
        if let Some(i) = cv.intrinsic {
            let sig = builtins::intrinsic_sig(i);
            let n = sig.params.len();
            if args.len() != n {
                self.diag(
                    DiagId::CallArgumentCount,
                    span,
                    vec![Arg::Int(args.len() as i64), Arg::Int(n as i64)],
                );
            }
            // Flag-dependent intrinsics (Carry/GetRFlags/SetRFlags) are
            // declared here; their lowering is architecture-specific
            // (M7+). Sema records nothing more.
            let _ = i.is_flag_dependent();
            let ret_size = sig.ret_size;
            let ret_signed = sig.ret_signedness;
            let ty = self.scalar_by(ret_size, ret_signed);
            return Val::of(ty);
        }
        // Function-pointer variable call.
        let fp = match self.store.get(cv.ty) {
            TypeDef::FunPtr {
                ret,
                params,
                variadic,
                ..
            } => Some((
                *ret,
                params.len(),
                *variadic,
                params.iter().map(|p| p.has_default).collect::<Vec<bool>>(),
            )),
            _ => None,
        };
        match fp {
            Some((ret, n_params, variadic, defaults)) => {
                let empty: Vec<usize> = args
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.expr.is_none())
                    .map(|(i, _)| i)
                    .collect();
                if !call_arity_ok(args.len(), &empty, n_params, variadic, &defaults) {
                    self.diag(
                        DiagId::CallArgumentCount,
                        span,
                        vec![Arg::Int(args.len() as i64), Arg::Int(n_params as i64)],
                    );
                }
                Val::of(ret)
            }
            None => {
                // An unresolvable callee: permissive (the callee
                // evaluation already reported, or the callee is a value
                // whose call is not representable).
                Val::of(self.ty_error)
            }
        }
    }

    /// The implicit statement-led call: a string head is `Print(fmt,
    /// args…)`, a char-const head `PutChars(c, args…)`; both targets are
    /// built-in variadic declarations. Any other head resolves as a
    /// normal expression call.
    fn implicit_call(
        &mut self,
        fmt: &'a Expr,
        args: &'a [ast::Arg],
        span: crate::diag::Span,
    ) -> Val {
        let target = match fmt {
            Expr::Lit(crate::parser::ast::ExprLit::Str(_)) => IMPLICIT_PRINT,
            Expr::Lit(crate::parser::ast::ExprLit::Char(_)) => IMPLICIT_PUTCHARS,
            _ => {
                // The empty-string variable-format marker: the format is
                // the next expression; still a Print call.
                IMPLICIT_PRINT
            }
        };
        // Evaluate the format expression itself (string literals need
        // no checks; a variable format resolves normally).
        self.expr(fmt);
        for a in args {
            if let Some(e) = &a.expr {
                self.expr(e);
            }
        }
        // Resolve the builtin target and check the (variadic) call.
        match self.lookup(target).map(|id| self.sym(id)) {
            Some(Symbol::Fun(idx)) => Val::of(self.functions[*idx].ret),
            _ => {
                // Cannot happen: register_builtins binds both targets.
                let _ = span;
                Val::of(self.ty_u0)
            }
        }
    }

    // -- constant folding ----------------------------------------------------

    /// Folds one expression to a compile-time constant, per the
    /// documented constant subset (literals, arithmetic, casts,
    /// `sizeof`/`offset`, `defined`, and `$$` inside class layout).
    /// Returns `None` for anything outside the subset.
    fn fold(&mut self, e: &Expr) -> Option<Const> {
        match e {
            Expr::Lit(lit) => match lit {
                crate::parser::ast::ExprLit::Int(n) => Some(Const::Int(*n)),
                crate::parser::ast::ExprLit::Char(n) => Some(Const::Int(*n)),
                crate::parser::ast::ExprLit::Float(f) => Some(Const::Float(*f)),
                crate::parser::ast::ExprLit::Str(_) => None,
            },
            Expr::Dollar { .. } => None,
            Expr::Ident(id) => match self.lookup(&id.name) {
                Some(sid) => match self.sym(sid) {
                    Symbol::FloatConst { value } => Some(Const::Float(*value)),
                    _ => None,
                },
                None => None,
            },
            Expr::Defined { name, .. } => {
                let present = name
                    .as_ref()
                    .is_some_and(|n| self.is_type_name(&n.name) || self.lookup(&n.name).is_some());
                Some(Const::Int(i64::from(present)))
            }
            Expr::Unary { op, expr, .. } => {
                let v = self.fold(expr)?;
                match v {
                    Const::Int(n) => constfold::fold_int_un(*op, n).map(Const::Int),
                    Const::Float(f) => match op {
                        crate::parser::ast::UnOp::Neg => Some(Const::Float(-f)),
                        crate::parser::ast::UnOp::Plus => Some(Const::Float(f)),
                        _ => None,
                    },
                }
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                let l = self.fold(lhs)?;
                let r = self.fold(rhs)?;
                match (l, r) {
                    (Const::Int(a), Const::Int(b)) => {
                        constfold::fold_int_bin(*op, a, b).map(Const::Int)
                    }
                    (Const::Float(a), Const::Float(b)) => match op {
                        crate::parser::ast::BinOp::Add => Some(Const::Float(a + b)),
                        crate::parser::ast::BinOp::Sub => Some(Const::Float(a - b)),
                        crate::parser::ast::BinOp::Mul => Some(Const::Float(a * b)),
                        crate::parser::ast::BinOp::Div => Some(Const::Float(a / b)),
                        crate::parser::ast::BinOp::Pow => Some(Const::Float(a.powf(b))),
                        _ => None,
                    },
                    (Const::Int(a), Const::Float(b)) => {
                        let x = a as f64;
                        self.fold_float_bin(*op, x, b)
                    }
                    (Const::Float(a), Const::Int(b)) => {
                        let y = b as f64;
                        self.fold_float_bin(*op, a, y)
                    }
                }
            }
            Expr::Cast {
                expr: inner, ty, ..
            } => {
                let v = self.fold(inner)?;
                let target = self.resolve_ty(ty);
                let to_float = self.is_float(target);
                let to_size = self.store.size_of(target).unwrap_or(8) as u32;
                Some(constfold::fold_cast(v, to_size, to_float))
            }
            Expr::SizeOf {
                target: t, stars, ..
            } => {
                // Fold sizeof via the path resolver (no diagnostics: a
                // non-folding sizeof just fails to fold).
                let mut path = Vec::new();
                let root = self.sizeof_path_root(t, &mut path)?;
                let mut cur = self.root_type_for(&root)?;
                for m in &path {
                    let class = match self.store.get(cur) {
                        TypeDef::Class(c) => *c,
                        TypeDef::Ptr(p) => match self.store.get(*p) {
                            TypeDef::Class(c) => *c,
                            _ => return None,
                        },
                        _ => return None,
                    };
                    cur = self.find_member(class, m)?.ty;
                }
                let size = if *stars > 0 {
                    PTR_SIZE
                } else {
                    self.store.size_of(cur)?
                };
                Some(Const::Int(size))
            }
            Expr::Offset { target: t, .. } => {
                let mut path = Vec::new();
                let root = self.sizeof_path_root(t, &mut path)?;
                if path.is_empty() {
                    return None;
                }
                let mut cur = self.root_type_for(&root)?;
                let mut total = 0i64;
                for m in &path {
                    let class = match self.store.get(cur) {
                        TypeDef::Class(c) => *c,
                        TypeDef::Ptr(p) => match self.store.get(*p) {
                            TypeDef::Class(c) => *c,
                            _ => return None,
                        },
                        _ => return None,
                    };
                    let member = self.find_member(class, m)?;
                    total = total.checked_add(member.offset)?;
                    cur = member.ty;
                }
                Some(Const::Int(total))
            }
            _ => None,
        }
    }

    /// Mixed float/int binary folding.
    fn fold_float_bin(&mut self, op: crate::parser::ast::BinOp, a: f64, b: f64) -> Option<Const> {
        let r = match op {
            crate::parser::ast::BinOp::Add => a + b,
            crate::parser::ast::BinOp::Sub => a - b,
            crate::parser::ast::BinOp::Mul => a * b,
            crate::parser::ast::BinOp::Div => a / b,
            crate::parser::ast::BinOp::Pow => a.powf(b),
            _ => return None,
        };
        Some(Const::Float(r))
    }
}

/// The call-arity rule: too many arguments (without `...`) fail; every
/// empty argument slot needs a defaulted parameter at its position; and
/// every parameter beyond the supplied arguments needs a default. Shared
/// by function-symbol and function-pointer calls.
fn call_arity_ok(
    n_args: usize,
    empty_slots: &[usize],
    n_params: usize,
    variadic: bool,
    defaults: &[bool],
) -> bool {
    // Too many argument positions (empty slots occupy positions too).
    if n_args > n_params && !variadic {
        return false;
    }
    // Every empty slot needs a defaulted parameter at its position.
    for &i in empty_slots {
        if !defaults.get(i).is_some_and(|&d| d) {
            return false;
        }
    }
    // Parameters beyond the supplied arguments all need defaults.
    n_args >= n_params || defaults[n_args..].iter().all(|&d| d)
}

/// The span of a sizeof/offset operand (its innermost identifier).
fn target_span(e: &Expr) -> crate::diag::Span {
    match e {
        Expr::Ident(id) => id.span,
        Expr::Member { base, .. } => target_span(base),
        other => other_expr_span(other),
    }
}

/// Fallback span extraction for expression nodes.
fn other_expr_span(e: &Expr) -> crate::diag::Span {
    match e {
        Expr::Lit(_) => crate::diag::Span {
            file: crate::diag::FileId(0),
            start: crate::diag::Position { line: 0, col: 0 },
            end: crate::diag::Position { line: 0, col: 0 },
        },
        Expr::Dollar { span } => *span,
        Expr::Defined { span, .. } => *span,
        Expr::SizeOf { span, .. } => *span,
        Expr::Offset { span, .. } => *span,
        Expr::Unary { span, .. } => *span,
        Expr::Binary { span, .. } => *span,
        Expr::Assign { span, .. } => *span,
        Expr::Call { span, .. } => *span,
        Expr::ImplicitCall { span, .. } => *span,
        Expr::InitList { span, .. } => *span,
        Expr::Index { span, .. } => *span,
        Expr::Member { span, .. } => *span,
        Expr::PostIncDec { span, .. } => *span,
        Expr::Cast { span, .. } => *span,
        Expr::Ident(id) => id.span,
    }
}
