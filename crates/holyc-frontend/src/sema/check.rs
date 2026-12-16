// SPDX-License-Identifier: AGPL-3.0-only
//! The M2 semantic-analysis pass.
//!
//! One ordered pass over the parsed unit: classes, functions, and globals
//! become visible at their declaration site; function bodies are walked
//! with lexical scopes;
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
//! return completion (HC-FUN-21 defines *no* diagnostic there).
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
use crate::sema::builtins::{
    self, IMPLICIT_CALLER, IMPLICIT_EXCEPT_CH, IMPLICIT_PRINT, IMPLICIT_PUTCHARS, IMPLICIT_THROW,
};
use crate::sema::constfold::{self, Const};
use crate::sema::sem::{
    CallSem, CallTarget, ClassLayoutState, ConvKind, Conversion, Deferred, DimState, ExprSem,
    ExprSemId, LocalDecl, MemberOffset, MemberSem, ResolvedIdent, ScopeId, ScopeRecord, SizeState,
    ValueCategory,
};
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
    /// The semantic expression table (one entry per evaluated
    /// expression, in evaluation order).
    expr_sem: Vec<ExprSem<'a>>,
    /// AST-node address → semantic identity.
    expr_ids: HashMap<usize, ExprSemId>,
    /// Local and parameter declarations (provenance for M3 lowering).
    local_decls: Vec<LocalDecl>,
    /// The recorded scope chain.
    scope_records: Vec<ScopeRecord>,
    /// Deferred const-eval obligations (M3).
    deferred: Vec<Deferred<'a>>,
    /// Non-forward class definitions in declaration order, with their
    /// class records (retained for embedder-side layout queries).
    class_decls: Vec<(ClassId, &'a ClassDecl)>,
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

    /// The no-value (`U0`-family) test: zero-size built-ins and the
    /// permissive error type (an unresolved return type is not a
    /// value-returning one). M3 consumes this to decide whether a call
    /// site materializes a return slot.
    #[must_use]
    pub fn is_novalue_type(&self, ty: TypeId) -> bool {
        match self.store.get(ty) {
            TypeDef::Builtin(i) => BUILTIN_TYPES[*i as usize].size == 0,
            TypeDef::Error => true,
            _ => false,
        }
    }

    /// A class by name.
    #[must_use]
    pub fn class(&self, name: &str) -> Option<&ClassInfo> {
        let id = self.store.class_by_name(name)?;
        self.store.class(id)
    }

    /// The type denoted by a class name (the interned
    /// [`TypeDef::Class`] identity).
    #[must_use]
    pub fn class_type(&self, name: &str) -> Option<TypeId> {
        let cid = self.store.class_by_name(name)?;
        Some(self.store.class_type(cid))
    }

    /// The packed size of a named class — `Some` only when the layout
    /// is published (complete, no deferred or failed inputs, not an
    /// `extern class` forward declaration). Deferred and erroneous
    /// layouts never expose a size.
    #[must_use]
    pub fn class_size(&self, name: &str) -> Option<i64> {
        let info = self.class(name)?;
        info.published_size()
    }

    /// The size state of any type: the propagating answer that never
    /// exposes a provisional number. Deferred inputs anywhere in the
    /// type's structure (deferred array dimensions, deferred or
    /// erroneous class members, `extern class` forward declarations)
    /// make the whole type deferred or erroneous; pointers break the
    /// by-value dependency.
    #[must_use]
    pub fn size_state(&self, ty: TypeId) -> SizeState {
        size_state_of(&self.store, ty)
    }

    /// The semantic entry for one expression identity.
    #[must_use]
    pub fn expr_sem(&self, id: ExprSemId) -> Option<&ExprSem<'a>> {
        self.expr_sem.get(id.0 as usize)
    }

    /// The resolved declaration of one identifier use, when the
    /// expression is an identifier: M3 reads the identity from the
    /// semantic table and never repeats scope-chain name resolution.
    #[must_use]
    pub fn ident_sem(&self, id: ExprSemId) -> Option<ResolvedIdent> {
        self.expr_sem.get(id.0 as usize)?.ident
    }

    /// One symbol record (variable, function declaration, class, or
    /// built-in entity): the declaration information a
    /// [`ResolvedIdent`] points at.
    #[must_use]
    pub fn symbol(&self, id: SymId) -> Option<&Symbol> {
        self.symbols.get(id.0 as usize)
    }

    /// One global variable record, by index.
    #[must_use]
    pub fn global(&self, i: usize) -> Option<&GlobalInfo<'a>> {
        self.globals.get(i)
    }

    /// The number of analyzed expressions (the semantic table size).
    #[must_use]
    pub fn expr_count(&self) -> usize {
        self.expr_sem.len()
    }

    /// The semantic identity of one AST expression, when the analyzer
    /// evaluated it (unit-side provenance lookup: exact for the
    /// analyzed unit, never spans, never pointers as identities).
    #[must_use]
    pub fn expr_identity(&self, e: &Expr) -> Option<ExprSemId> {
        self.expr_ids.get(&(e as *const Expr as usize)).copied()
    }

    /// The local and parameter declarations of one function, in
    /// declaration order.
    pub fn local_decls(&self, fun: usize) -> impl Iterator<Item = &LocalDecl> {
        self.local_decls
            .iter()
            .filter(move |d| self.scope_records[d.scope.0 as usize].fun == Some(fun))
    }

    /// The local declarations of the synthetic top-level (init)
    /// statement chain: declarations inside top-level control-flow
    /// statements (a `for`-init declaration, a nested block's
    /// declarations). Unit-leading declarations are globals and never
    /// appear here. Source order, matching the analysis walk.
    pub fn init_local_decls(&self) -> impl Iterator<Item = &LocalDecl> {
        self.local_decls
            .iter()
            .filter(move |d| self.scope_records[d.scope.0 as usize].fun.is_none())
    }

    /// The recorded scope chain (all scopes ever opened, including
    /// function-body scopes popped during analysis).
    #[must_use]
    pub fn scope_records(&self) -> &[ScopeRecord] {
        &self.scope_records
    }

    /// The deferred const-eval obligations (array dimensions, `$$=`
    /// offsets, switch labels, global initializers, default arguments)
    /// M3 must resolve.
    #[must_use]
    pub fn deferred(&self) -> &[Deferred<'a>] {
        &self.deferred
    }

    /// The non-forward class definitions in declaration order, paired
    /// with their class records. The declaration provenance lets a
    /// consumer (M3 const-eval) re-derive a deferred layout's member
    /// list when the semantic pass could not publish it.
    #[must_use]
    pub fn class_decls(&self) -> &[(ClassId, &'a ClassDecl)] {
        &self.class_decls
    }

    /// The resolution state of one type's array dimension: known,
    /// unspecified, or deferred to M3 const-eval.
    #[must_use]
    pub fn dim_state(&self, ty: TypeId) -> DimState<'a> {
        match self.store.get(ty) {
            TypeDef::Array { dim, deferred, .. } => match dim {
                Some(n) if *n >= 0 => DimState::Known(u64::try_from(*n).unwrap_or(u64::MAX)),
                _ if deferred.is_some() => self
                    .deferred
                    .iter()
                    .find_map(|d| match d {
                        Deferred::ArrayDim { ty: t, expr } if *t == ty => {
                            Some(DimState::Deferred(expr))
                        }
                        _ => None,
                    })
                    .unwrap_or(DimState::Unspecified),
                _ => DimState::Unspecified,
            },
            _ => DimState::Unspecified,
        }
    }

    /// The layout state of a named class/union: complete (published),
    /// deferred (unresolved `$$=` inputs), or erroneous (recursion /
    /// overflow). `None` for an unknown name.
    #[must_use]
    pub fn layout_state(&self, name: &str) -> Option<ClassLayoutState> {
        let info = self.class(name)?;
        Some(if info.layout_failed {
            ClassLayoutState::Erroneous
        } else if info.layout_deferred || info.is_extern {
            ClassLayoutState::Deferred
        } else {
            ClassLayoutState::Complete
        })
    }

    /// Resolves a `sizeof`-shaped query: the size in bytes of
    /// `root.member1.member2…` (`stars` adds a pointer size at the end).
    ///
    /// # Contract
    ///
    /// - `None` when the root name does not denote a type, when any
    ///   member step does not resolve, or when the *final* type has no
    ///   published size (a deferred or erroneous class, an unspecified
    ///   array dimension, the `Error` fallback).
    /// - Intermediate classes on the path do **not** need published
    ///   layouts: a member's *type* is a semantic fact recorded at
    ///   declaration, independent of the containing class's offsets —
    ///   `sizeof` of a member of a deferred class resolves whenever the
    ///   member's own type does. (Offset queries gate on publication;
    ///   see [`Self::offset_path`].)
    /// - `stars > 0` returns the pointer size unconditionally (the
    ///   `sizeof(T*)` shape); the star count itself is not validated
    ///   against the root type.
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
    /// `root.member1.member2…` — `None` when any step does not resolve
    /// **or** when any class on the path has an unpublished (deferred
    /// or erroneous) layout: provisional offsets are never returned.
    pub fn offset_path(&mut self, root: &str, members: &[String]) -> Option<i64> {
        let mut total = 0i64;
        let mut cur = self.root_type(root)?;
        for m in members {
            let class = self.deref_class(cur)?;
            let (owner, _, member) = self.find_member_with(class, m)?;
            let published = self.store.class(owner)?.is_publishable();
            total = total.checked_add(member.offset)?;
            if !published {
                return None;
            }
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

    /// Member lookup with the owning class (for layout-state checks).
    fn find_member_with(&self, class: ClassId, name: &str) -> Option<(ClassId, usize, MemberInfo)> {
        let mut cur = Some(class);
        while let Some(cid) = cur {
            let info = self.store.class(cid)?;
            if let Some(&idx) = info.member_index.get(name) {
                return Some((cid, idx, info.members[idx].clone()));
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

/// The propagating size-state query shared by the analyzer and the
/// finished analysis: deferred inputs anywhere in a type's structure
/// make the whole type deferred or erroneous; pointers break the
/// by-value dependency.
fn size_state_of(store: &TypeStore, ty: TypeId) -> SizeState {
    match store.get(ty) {
        TypeDef::Array {
            elem,
            dim,
            deferred,
        } => {
            if deferred.is_some() {
                return SizeState::Deferred;
            }
            match size_state_of(store, *elem) {
                SizeState::Known(es) => match dim {
                    Some(n) if *n >= 0 => es
                        .checked_mul(*n)
                        .map(SizeState::Known)
                        .unwrap_or(SizeState::Erroneous),
                    _ => SizeState::Unspecified,
                },
                SizeState::Deferred => SizeState::Deferred,
                other => other,
            }
        }
        TypeDef::Class(c) => match store.class(*c) {
            None => SizeState::Erroneous,
            Some(ci) if ci.layout_failed => SizeState::Erroneous,
            Some(ci) if !ci.is_publishable() => SizeState::Deferred,
            Some(ci) => SizeState::Known(ci.size),
        },
        TypeDef::Error => SizeState::Erroneous,
        _ => store
            .size_of(ty)
            .map(SizeState::Known)
            .unwrap_or(SizeState::Erroneous),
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
    /// Label names defined in the body (duplicate detection).
    labels: HashMap<Box<str>, ()>,
    /// Protected-region depth at which each label is defined (the
    /// HC-D073 `goto`-into-a-protected-region check).
    label_depths: HashMap<Box<str>, u32>,
    /// `goto` targets pending resolution at body end, each with the
    /// protected-region depth at the `goto` site.
    gotos: Vec<(Box<str>, crate::diag::Span, u32)>,
    /// The protected-region nesting depth currently being analyzed.
    try_depth: u32,
    /// The function's declared return type (`return` conversions).
    ret: TypeId,
}

/// Records the protected-region depth of every label in the body (the
/// HC-D073 analysis). The protected body sits one handler deeper; the
/// catch lane runs under the outer protection.
fn collect_label_depths(
    stmts: &[crate::parser::ast::Stmt],
    depth: u32,
    out: &mut HashMap<Box<str>, u32>,
) {
    use crate::parser::ast::{Stmt, SwitchItem};
    for s in stmts {
        match s {
            Stmt::Label { label, .. } => {
                out.entry(label.name.clone()).or_insert(depth);
            }
            Stmt::Block(b) => collect_label_depths(&b.stmts, depth, out),
            Stmt::If { then, els, .. } => {
                collect_label_depths(core::slice::from_ref(then), depth, out);
                if let Some(e) = els {
                    collect_label_depths(core::slice::from_ref(e), depth, out);
                }
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::Lock { body, .. } => {
                collect_label_depths(core::slice::from_ref(body), depth, out);
            }
            Stmt::For {
                init, body, update, ..
            } => {
                if let Some(i) = init {
                    collect_label_depths(core::slice::from_ref(i), depth, out);
                }
                if let Some(u) = update {
                    collect_label_depths(core::slice::from_ref(u), depth, out);
                }
                collect_label_depths(core::slice::from_ref(body), depth, out);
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
                    collect_label_depths(stmts, depth, out);
                }
            }
            Stmt::Try { body, catch, .. } => {
                collect_label_depths(core::slice::from_ref(body), depth + 1, out);
                collect_label_depths(core::slice::from_ref(catch), depth, out);
            }
            Stmt::FunDecl(_) | Stmt::ClassDecl(_) | Stmt::Extern(_) => {}
            _ => {}
        }
    }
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
    /// The semantic expression table: one entry per evaluated
    /// expression, in evaluation order.
    expr_sem: Vec<ExprSem<'a>>,
    /// AST-node address → semantic identity (unit-side lookup).
    expr_ids: HashMap<usize, ExprSemId>,
    /// Local and parameter declarations in declaration order.
    local_decls: Vec<LocalDecl>,
    /// Recorded scope chain (persistent identities).
    scope_records: Vec<ScopeRecord>,
    /// Current scope identities, parallel to `scopes`.
    scope_ids: Vec<ScopeId>,
    /// Constant-position obligations deferred to M3 const-eval.
    deferred: Vec<Deferred<'a>>,
    /// Non-forward class definitions retained for the deferred-layout
    /// completion pass (declaration order alone can defer a layout whose
    /// inputs resolve later in the unit).
    class_decls: Vec<(ClassId, &'a ClassDecl)>,
    /// The layout completion pass is running: layout diagnostics are
    /// suppressed (already reported at the declaration site) and layout
    /// obligations are not re-recorded (the obligation table is rebuilt
    /// from the fixpoint state).
    completing: bool,
    /// The function currently being analyzed (scope provenance).
    cur_fun: Option<usize>,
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
            expr_sem: Vec::new(),
            expr_ids: HashMap::new(),
            local_decls: Vec::new(),
            // The root scope's chain record, parallel to `scopes`.
            scope_records: vec![ScopeRecord {
                parent: None,
                fun: None,
            }],
            scope_ids: vec![ScopeId(0)],
            deferred: Vec::new(),
            class_decls: Vec::new(),
            completing: false,
            cur_fun: None,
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
        let id = ScopeId(self.scope_records.len() as u32);
        let parent_id = self.scope_ids.last().copied();
        self.scope_records.push(ScopeRecord {
            parent: parent_id,
            fun: self.cur_fun,
        });
        self.scope_ids.push(id);
        self.scopes.len() - 1
    }

    /// Pops the innermost scope, reporting unused locals (function
    /// bodies only: init-block variables live for the program's duration
    /// and are not warning-scope "locals").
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
        self.scope_ids.pop();
    }

    /// Resolves a name through the scope chain.
    fn lookup(&self, name: &str) -> Option<SymId> {
        self.scope().lookup(&self.scopes, name)
    }

    /// Whether a name is a known type (built-in or declared class).
    fn is_type_name(&self, name: &str) -> bool {
        builtin_type(name).is_some() || self.store.class_by_name(name).is_some()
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
        expr_sem: an.expr_sem,
        expr_ids: an.expr_ids,
        local_decls: an.local_decls,
        scope_records: an.scope_records,
        deferred: an.deferred,
        class_decls: an.class_decls,
    }
}

impl<'a> Analyzer<'a, '_> {
    /// The full analysis pass.
    fn run(&mut self, unit: &'a Unit) {
        self.register_builtins();
        for stmt in &unit.stmts {
            self.top_level(stmt);
        }
        // Deferred-layout completion: layouts deferred by declaration
        // order (unresolved `$$=`, deferred dimensions, not-yet-complete
        // member or base classes) are resolved against the now-complete
        // symbol table, to a fixpoint.
        self.complete_deferred_layouts();
    }

    /// Resolves deferred class layouts and array dimensions whose
    /// constant inputs became available after the declaration-order
    /// pass (the forward-class completion case: a class contained by
    /// value in a layout declared earlier completes later, and the
    /// containing layout must be re-laid out).
    ///
    /// The pass iterates to a fixpoint: each round resolves the array
    /// dimensions that now fold and re-lays out every still-deferred
    /// class; a round that publishes nothing ends it. The obligation
    /// table is rebuilt afterwards: satisfied dimension obligations and
    /// obligations of published classes are dropped; unresolved ones
    /// remain for the M3 const-eval engine (which evaluates a superset
    /// of the documented constant subset).
    fn complete_deferred_layouts(&mut self) {
        self.completing = true;
        // Bound: each round either publishes at least one dimension or
        // one class layout, or it ends; the class count bounds the rounds.
        let rounds = self.class_decls.len() + 2;
        for _ in 0..rounds {
            let mut progress = false;
            // 1. Array dimensions that fold against the complete table.
            let dims: Vec<(TypeId, &'a Expr)> = self
                .deferred
                .iter()
                .filter_map(|d| match d {
                    Deferred::ArrayDim { ty, expr } => Some((*ty, *expr)),
                    _ => None,
                })
                .collect();
            for (ty, expr) in dims {
                if let Some(c) = self.fold(expr) {
                    let n = c.as_int();
                    if n >= 0
                        && matches!(
                            self.store.get(ty),
                            TypeDef::Array { deferred, .. } if deferred.is_some()
                        )
                    {
                        self.store.set_array_dim(ty, n);
                        progress = true;
                    }
                }
            }
            // 2. Re-lay out every still-deferred (not failed) class.
            let targets: Vec<(ClassId, &'a ClassDecl)> = self
                .class_decls
                .iter()
                .copied()
                .filter(|&(cid, _)| {
                    self.store
                        .class(cid)
                        .is_some_and(|ci| ci.layout_deferred && !ci.layout_failed)
                })
                .collect();
            for (cid, cd) in targets {
                if self.layout_and_apply(cid, cd) {
                    progress = true;
                }
            }
            if !progress {
                break;
            }
        }
        // Rebuild the obligation table: drop resolved dimension
        // obligations and the obligations of published classes.
        self.deferred.retain(|d| match d {
            Deferred::ArrayDim { ty, .. } => matches!(
                self.store.get(*ty),
                TypeDef::Array { deferred, .. } if deferred.is_some()
            ),
            Deferred::MemberOffset { class, .. } => self
                .store
                .class(*class)
                .is_some_and(|ci| ci.layout_deferred && !ci.layout_failed),
            _ => true,
        });
        self.completing = false;
    }

    /// Registers the compiler-provided symbols in the root scope: float
    /// constants, the intrinsic family, and the implicit-call targets.
    /// A unit declaration of the same name shadows a built-in without a
    /// redefinition diagnostic (the shadow is an overwrite).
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
        // The M4 exception-model surfaces (resolved through the session's
        // symbol table like the `Print`/`PutChars` host services):
        // `U0 throw(I64)`, `I64 ExceptCh()`, `U8 *Caller(I64)`.
        self.declare_exception_fun(IMPLICIT_THROW, self.ty_u0, Some(("ch", self.ty_i64)));
        self.declare_exception_fun(IMPLICIT_EXCEPT_CH, self.ty_i64, None);
        self.declare_exception_fun(IMPLICIT_CALLER, self.ty_u8ptr, Some(("num", self.ty_i64)));
    }

    /// Declares one exception-model builtin (`throw`/`ExceptCh`/
    /// `Caller`): a plain (non-variadic) external-shape declaration
    /// whose resolution is the embedder's (the session registers the
    /// runtime symbols).
    fn declare_exception_fun(&mut self, name: &str, ret: TypeId, param: Option<(&str, TypeId)>) {
        let idx = self.functions.len();
        let params = match param {
            Some((pname, pty)) => vec![FunParam {
                name: Some(Box::from(pname)),
                ty: pty,
                ty_name: None,
                has_default: false,
                default_is_lastclass: false,
                default_expr: None,
            }],
            None => Vec::new(),
        };
        self.functions.push(FunInfo {
            name: Box::from(name),
            // Built-in declarations have no source span; the driver's
            // diagnostics never anchor to them.
            span: no_span(),
            ret,
            params,
            variadic: false,
            flags: FunFlags::default(),
            linkage: Linkage::Extern,
            body: None,
            has_body: false,
            intern_opcode: None,
        });
        let id = self.push_symbol(Symbol::Fun(idx));
        self.scopes[0].bind(Box::from(name), id);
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
                default_expr: None,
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
    fn resolve_ty(&mut self, ty: &'a Ty) -> TypeId {
        match &ty.base {
            TyBase::Named(n) => self.resolve_named_ty(n, ty.stars, ty.span),
            TyBase::FunPtr(sig) => self.resolve_funptr_ty(sig),
        }
    }

    /// Resolves a function-pointer type.
    fn resolve_funptr_ty(&mut self, sig: &'a FunSig) -> TypeId {
        let ret = self.resolve_ty(&sig.ret);
        let mut params = Vec::with_capacity(sig.params.len());
        for p in &sig.params {
            let (has_default, lastclass) = match &p.init {
                Some(Expr::Ident(i)) if &*i.name == "lastclass" => (true, true),
                Some(_) => (true, false),
                None => (false, false),
            };
            params.push(ParamType {
                ty: self.decl_ty(&p.ty, &p.dims, None),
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
    /// unspecified `[]` form (the M2 permissive rule: arbitrary
    /// dimension expressions are compile-time-executed by the language;
    /// M2 has no execution engine — the M3 const-eval subsumes this).
    fn decl_ty(&mut self, ty: &'a Ty, dims: &'a [ArrayDim], init: Option<&'a Expr>) -> TypeId {
        // `[]` dimension inference from a brace initializer (the
        // reference counts the initializer's items and resizes the
        // storage): supported when the declaration has a single
        // dimension and it is the unspecified form. For a
        // multidimensional declaration the *leading* `[]` is inferred
        // from the row count when every later dimension is fixed
        // (row-major flattening: each top-level brace item is one
        // row — `P arr[][2] = { {1,2}, {3,4} }` infers 2 rows; M3
        // backlog F-C).
        let inferred = match (init, dims) {
            (Some(Expr::InitList { items, .. }), [d]) if d.count.is_none() => {
                Some(items.len() as i64)
            }
            (Some(Expr::InitList { items, .. }), [first, rest @ ..])
                if first.count.is_none() && !rest.is_empty() =>
            {
                Some(items.len() as i64)
            }
            _ => None,
        };
        let mut result = self.resolve_ty(ty);
        for d in dims {
            let dim = d
                .count
                .as_ref()
                .and_then(|e| self.fold(e))
                .map(|c| c.as_int())
                .or(inferred);
            // An explicit dimension that does not fold is a deferred
            // const-eval obligation (M3): the interned type carries the
            // deferred identity, keeping such declarations distinct
            // from each other and from a genuine `[]`. During layout
            // completion the live deferred identity of the original
            // obligation is reused (matched by element type and the
            // dimension expression), so the obligation table keeps
            // pointing at the live type across re-layouts.
            let live = if dim.is_none() && d.count.is_some() && self.completing {
                self.live_deferred_array(result, d.count.as_ref())
            } else {
                None
            };
            let deferred = if dim.is_none() && d.count.is_some() {
                Some(match live {
                    Some((_, id)) => id,
                    None => self.store.mint_deferred_dim(),
                })
            } else {
                None
            };
            result = self.store.intern(TypeDef::Array {
                elem: result,
                dim,
                deferred,
            });
            if deferred.is_some()
                && live.is_none()
                && let Some(e) = &d.count
            {
                self.deferred.push(Deferred::ArrayDim {
                    ty: result,
                    expr: e,
                });
            }
        }
        result
    }

    /// The live deferred array type recorded for one dimension
    /// declaration site during the original declaration-order pass
    /// (matched by element type and the dimension expression's identity)
    /// — the layout completion pass reuses it so obligation records and
    /// re-laid-out member types stay the same type.
    fn live_deferred_array(
        &self,
        elem: TypeId,
        expr: Option<&'a Expr>,
    ) -> Option<(TypeId, crate::sema::ty::DeferredId)> {
        let expr_ptr = expr.map(|e| e as *const Expr as usize);
        for d in &self.deferred {
            if let Deferred::ArrayDim { ty, expr: de } = d
                && let TypeDef::Array {
                    elem: e2,
                    dim: None,
                    deferred: Some(id),
                } = self.store.get(*ty)
                && *e2 == elem
                && expr_ptr == Some(*de as *const Expr as usize)
            {
                return Some((*ty, *id));
            }
        }
        None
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
            Stmt::Expr { expr, span } => {
                // A bare function name as a statement is the
                // paren-less call (F23 / HC-FUN-03): `Dir;` calls
                // `Dir` with zero arguments — missing required
                // parameters take their defaults or fail the usual
                // arity check. Any other expression is an ordinary
                // value statement.
                let bare_fun = if let Expr::Ident(id) = expr {
                    self.lookup(&id.name)
                        .is_some_and(|sid| matches!(self.sym(sid), Symbol::Fun(_)))
                } else {
                    false
                };
                if bare_fun {
                    let v = self.call(expr, &[], *span);
                    // Record the resolved call shape on the
                    // identifier's own semantic entry (the call
                    // machinery evaluated and recorded the ident —
                    // the identity table maps the node back).
                    if let Some(&sid) = self.expr_ids.get(&(expr as *const Expr as usize)) {
                        let entry = &mut self.expr_sem[sid.0 as usize];
                        entry.call = v.call;
                        entry.ty = v.ty;
                    }
                } else {
                    self.expr(expr);
                }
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
                    ctx.gotos.push((label.name.clone(), *span, ctx.try_depth));
                }
            }
            Stmt::Return { value, .. } => {
                // HC-FUN-21: returning a value from a no-value function
                // is *not* a catalogued condition — no such diagnostic
                // exists; the value is simply discarded at M3.
                if let Some(v) = value {
                    let rv = self.expr(v);
                    // The return use site: record the conversion to the
                    // declared return type.
                    let ret = self.fctx.as_ref().map_or(rv.ty, |c| c.ret);
                    if let (Some(conv), Some(sid)) = (self.conv_for(rv.ty, ret), rv.sem) {
                        self.expr_sem[sid.0 as usize].conv = Some(conv);
                    }
                }
            }
            Stmt::Lock { body, .. } => self.stmt(body, top),
            Stmt::Try { body, catch, .. } => {
                // The protected body runs one handler deeper; the catch
                // lane runs under the outer protection (its handler was
                // popped at throw-selection time).
                if let Some(ctx) = self.fctx.as_mut() {
                    ctx.try_depth += 1;
                }
                self.stmt(body, top);
                if let Some(ctx) = self.fctx.as_mut() {
                    ctx.try_depth -= 1;
                }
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
            // A class/union declaration inside a function body: the
            // record is declared (its name lands in the root scope —
            // class names namespace separately) and the trailing
            // declarator list declares *locals* of the record type
            // (`union { ... } x;` / `class C { ... } c;`).
            Stmt::ClassDecl(cd) => {
                self.declare_class(cd, Linkage::Defined, None);
                for p in &cd.tail_vars {
                    self.declare_local_var(p);
                }
            }
            Stmt::FunDecl(_) | Stmt::Extern(_) => {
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
    ///
    /// # Range protocol (HC-STM-06…09)
    ///
    /// - Reversed range bounds are normalized (swapped) — `case 5...1`
    ///   is `case 1...5`.
    /// - A bare `case:` continues from the previous case value plus one
    ///   (the first bare case starts at 0).
    /// - After collection, `lo` in `1..=16` clamps to `0`, and the
    ///   (widened) width must satisfy `0 < hi - lo + 1 <= 0xFFFF`.
    /// - Duplicate values across case labels and ranges are errors,
    ///   detected by interval sweep (never by materializing the range).
    ///
    /// # Case-less switches
    ///
    /// A switch with no `case`/bare-`case` label (a plain block, or
    /// `default`-only) fails the range protocol — its bounds were never
    /// initialized (`lo > hi`) — and raises
    /// [`DiagId::SwitchRangeInvalid`]. This is recorded project behavior
    /// (the switch-range error fires), not a guess.
    ///
    /// # Unresolved case values
    ///
    /// A case expression that does not fold to a constant defers the
    /// switch's range and duplicate analysis entirely (a recorded
    /// const-eval obligation, M3): unresolved labels never produce
    /// fabricated diagnostics from sentinel bounds.
    fn stmt_switch(&mut self, sw: &'a ast::Switch, top: bool) {
        self.expr(&sw.value);
        // Resolved case intervals (inclusive bounds), in source order.
        let mut intervals: Vec<(i64, i64, crate::diag::Span)> = Vec::new();
        let mut saw_case = false;
        // The previous case's last value: a bare `case:` continues from
        // it (HC-STM-06).
        let mut prev: Option<i64> = None;
        // Any unresolved label defers the analysis (below).
        let mut unresolved = false;
        // The unresolved label expressions (the deferred obligation).
        let mut deferred_exprs: Vec<&'a Expr> = Vec::new();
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
                    let a = self.fold(lo_e).map(|c| c.as_int());
                    let b = match hi_e {
                        Some(e) => Some(self.fold(e).map(|c| c.as_int())),
                        None => a.map(Some),
                    };
                    match (a, b) {
                        (Some(a), Some(Some(b))) => {
                            // Reversed bounds are normalized (HC-STM-07).
                            let (a, b) = if a <= b { (a, b) } else { (b, a) };
                            intervals.push((a, b, *span));
                            prev = Some(b);
                        }
                        (Some(_), Some(None)) | (Some(_), None) | (None, _) => {
                            // The label or one of its bounds does not
                            // fold: defer (never fabricate from sentinels).
                            unresolved = true;
                            deferred_exprs.push(lo_e);
                            if let Some(e) = hi_e {
                                deferred_exprs.push(e);
                            }
                        }
                    }
                    for s in stmts {
                        self.stmt(s, top);
                    }
                }
                SwitchItem::NullCase { stmts, span, .. } => {
                    // The bare case: one above the previous value, or 0
                    // for the first (HC-STM-06).
                    saw_case = true;
                    match prev {
                        Some(p) => match p.checked_add(1) {
                            Some(v) => {
                                intervals.push((v, v, *span));
                                prev = Some(v);
                            }
                            None => unresolved = true,
                        },
                        None => {
                            intervals.push((0, 0, *span));
                            prev = Some(0);
                        }
                    }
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
            // Case-less switch: the range protocol rejects the
            // uninitialized bounds (documented above).
            let span = sw.items.first().map_or(sw.span, other_span);
            self.diag(DiagId::SwitchRangeInvalid, span, Vec::new());
            return;
        }
        if unresolved {
            // Deferred: the obligation carries the unresolved label
            // expressions; M3 const-eval resolves them and re-runs this
            // analysis. M2 emits nothing further for this switch.
            self.deferred.push(Deferred::SwitchCases {
                span: sw.span,
                exprs: deferred_exprs,
            });
            return;
        }
        // Range bounds: the extreme resolved interval ends.
        let (mut lo, mut hi) = (i64::MAX, i64::MIN);
        for &(a, b, _) in &intervals {
            lo = lo.min(a);
            hi = hi.max(b);
        }
        // The range protocol: clamp `lo` into 0 when `0 < lo <= 16`,
        // then require `0 < hi-lo+1 <= 0xFFFF` — computed in a widened
        // representation so extreme bounds never overflow.
        let lo0 = if (1..=16).contains(&lo) { 0 } else { lo };
        let width = (hi as i128) - (lo0 as i128) + 1;
        if lo > hi || !(0 < width && width <= 0xFFFF) {
            let span = intervals.first().map_or(sw.span, |&(_, _, sp)| sp);
            self.diag(DiagId::SwitchRangeInvalid, span, Vec::new());
            return;
        }
        // Duplicate values by interval sweep: sort by lower bound; an
        // interval overlapping the running union contributes one
        // diagnostic per overlap region (the overlapping lower bound and
        // the later label's span).
        let mut sorted: Vec<(i64, i64, usize, crate::diag::Span)> = intervals
            .iter()
            .enumerate()
            .map(|(i, &(a, b, sp))| (a, b, i, sp))
            .collect();
        sorted.sort_by_key(|&(a, _, i, _)| (a, i));
        let mut run_hi: Option<(i64, usize, crate::diag::Span)> = None;
        for &(a, b, i, sp) in &sorted {
            if let Some((rh, ri, rsp)) = run_hi
                && a <= rh
            {
                // Overlap region starts at `a`.
                self.diag(
                    DiagId::DuplicateCase,
                    if i >= ri { sp } else { rsp },
                    vec![Arg::Int(a)],
                );
                if b > rh {
                    run_hi = Some((b, i, sp));
                }
                continue;
            }
            run_hi = Some((b.max(run_hi.map_or(b, |(rh, ..)| rh)), i, sp));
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

/// The result of laying out one member list.
#[derive(Debug)]
struct MembersOut {
    /// Laid-out members in declaration order (anonymous nested unions
    /// are flattened into the enclosing list).
    members: Vec<MemberInfo>,
    /// Whether any member failed to lay out (diagnosed once per cause).
    failed: bool,
    /// Whether an unchecked offset computation overflowed somewhere
    /// without a member-level span (union extents): the class-level
    /// overflow diagnostic fires at the declaration site.
    overflow: bool,
    /// The running position after the list: the class mode's next-offset
    /// (the furthest member end, possibly rewound by `$$=`) or the
    /// union mode's furthest member end.
    running: i64,
    /// The union member base (union mode only; moved by `$$=`).
    union_base: i64,
    /// The largest negative `$$=` offset seen (added back into the final
    /// size).
    neg_offset: i64,
    /// Whether a constant input stayed unresolved (a `$$=` offset or
    /// a deferred member size): the layout is deferred, not final.
    deferred: bool,
}

/// The size-propagation result of one member type: the layout engine's
/// internal three-way answer (the published surface uses
/// [`SizeState`]/[`MemberOffset`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SizeProp {
    /// A concrete size in bytes.
    Known(i64),
    /// A deferred constant input (deferred dimension, deferred or
    /// `extern` member class): the layout stays an obligation.
    Deferred,
    /// No size (unspecified dimension, `Error`, erroneous class).
    Failed,
}

impl<'a> Analyzer<'a, '_> {
    /// Registers a class or union declaration (global scope) and lays it
    /// out bottom-up: the base class is always fully laid out first
    /// (declaration-order single pass — a base declared later is not yet
    /// visible and raises [`DiagId::NotAClass`]).
    ///
    /// Layout rules (HC-TYP-05/09/17/18):
    /// - Members pack back-to-back at 1-byte alignment; no alignment gaps.
    /// - `$$=expr;` sets the running position (and thus the *next*
    ///   member's offset); negative values extend into the region before
    ///   the class base and are accumulated as the layout's negative
    ///   offset, which is added back into the final size.
    /// - Derived classes inherit the base's layout: member offsets are
    ///   relative to the derived instance base and the base's size is
    ///   folded into the total. A non-published base propagates its
    ///   deferred/erroneous state.
    /// - Unions (HC-TYP-17): every member sits at the union base (0, or
    ///   the last `$$=` value); the union's size is the furthest member
    ///   end from its base. Anonymous nested unions overlay at the
    ///   enclosing list's running position.
    /// - The bodyless forward-declaration form (`extern class Name;`)
    ///   records an unknown layout; a later definition fills it in
    ///   silently.
    /// - Deferred constant inputs (unresolved `$$=`, deferred array
    ///   dimensions, deferred member classes) mark the layout deferred —
    ///   never erroneous — and their provisional numbers are not
    ///   published.
    fn declare_class(
        &mut self,
        cd: &'a ClassDecl,
        linkage: Linkage,
        _sys_name: Option<&str>,
    ) -> Option<ClassId> {
        let name = cd.name.name.clone();
        // The bodyless forward-declaration form is documented only for
        // the `extern`-family binding (`extern class Name;` — pointer
        // references until the definition lands). A *bare* bodyless
        // `class Name;` is not a language construct: gate the
        // permissive parse form here rather than inheriting it as if it
        // were a language rule (the extern path below stays open).
        if cd.forward && !Self::extern_family(linkage) {
            self.diag(DiagId::ExpectedLBrace, cd.name.span, Vec::new());
            return None;
        }
        // The bodyless forward-declaration form (`extern class Name;`):
        // there is no member list to lay out. The first registration
        // records the forward declaration (its layout state is deferred —
        // pointer uses are valid, by-value uses await the definition);
        // a repeat (or one after a definition) is a redefinition and
        // never overwrites the existing record.
        if cd.forward {
            return match self.store.class_by_name(&name) {
                None => {
                    let cid = self.store.add_class(ClassInfo {
                        name: name.clone(),
                        kind: cd.kind,
                        base: None,
                        pre_type_name: cd.pre_type.as_ref().map(Self::ty_plain_name),
                        size: 0,
                        members: Vec::new(),
                        member_index: HashMap::new(),
                        is_extern: true,
                        layout_failed: false,
                        layout_deferred: false,
                    });
                    let id = self.push_symbol(Symbol::Class(cid));
                    self.scopes[0].bind(name.clone(), id);
                    Some(cid)
                }
                Some(existing) => {
                    self.diag(
                        DiagId::Redefinition,
                        cd.name.span,
                        vec![Arg::Text(name.to_string())],
                    );
                    Some(existing)
                }
            };
        }
        // Redefinition: an existing extern forward declaration is
        // silently upgraded by its definition; any other existing
        // binding (including a prior definition) is a redefinition.
        let upgrading_extern = self
            .scopes[0]
            .lookup(&self.scopes, &name)
            .is_some_and(|id| matches!(self.sym(id), Symbol::Class(c) if self.store.class(*c).is_some_and(|ci| ci.is_extern)));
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
                // takes effect (it overwrites), under the redefinition
                // diagnostic already emitted.
                cid
            }
            None => {
                let cid = self.store.add_class(ClassInfo {
                    name: name.clone(),
                    kind: cd.kind,
                    base: None,
                    pre_type_name: cd.pre_type.as_ref().map(Self::ty_plain_name),
                    size: 0,
                    members: Vec::new(),
                    member_index: HashMap::new(),
                    is_extern: linkage == Linkage::Extern,
                    layout_failed: false,
                    layout_deferred: false,
                });
                let id = self.push_symbol(Symbol::Class(cid));
                self.scopes[0].bind(name.clone(), id);
                cid
            }
        };
        // Retain the declaration for the deferred-layout completion pass
        // (a layout deferred by declaration-order inputs — an unresolved
        // `$$=`, a deferred dimension, a not-yet-complete member class —
        // is re-laid out once its inputs resolve).
        self.class_decls.push((cid, cd));
        self.layout_and_apply(cid, cd);
        Some(cid)
    }

    /// Resolves the base class, lays out the member list, and publishes
    /// (or defers/fails) the class record — the shared tail of the
    /// declaration path and the deferred-layout completion pass.
    ///
    /// During completion (``completing`` set) the pass is
    /// diagnostic-silent: every condition it would report was already
    /// reported at the declaration site, and the re-run must not
    /// double-report.
    ///
    /// Returns whether the resulting layout is published (complete, no
    /// failed or deferred inputs).
    fn layout_and_apply(&mut self, cid: ClassId, cd: &'a ClassDecl) -> bool {
        let name = self.store.class_name(cid).unwrap_or_default().to_string();
        let is_union = cd.kind == ClassKind::Union;
        // Resolve the base class (a single base is supported; the parser
        // rejects multiple bases). The base is re-resolved per layout so
        // a base that completed after this declaration (the forward
        // class case) is picked up by the completion pass.
        let base = cd.base.as_ref().and_then(|b| self.class_id_of(b));
        if let Some(b) = cd.base.as_ref().filter(|_| base.is_none())
            && !self.completing
        {
            self.diag(
                DiagId::NotAClass,
                b.span,
                vec![Arg::Text(b.name.to_string())],
            );
        }
        // The base class seeds the running position for both kinds. A
        // base whose layout is not published propagates its state: a
        // deferred base (unresolved offsets, deferred dimensions, an
        // `extern class` forward declaration) defers this layout — its
        // extent is unknown; an erroneous base fails this layout.
        let mut out = match base {
            Some(b) => {
                let (size, deferred, failed) = match self.store.class(b) {
                    Some(ci) if ci.layout_failed => (0, false, true),
                    Some(ci) if !ci.is_publishable() => (0, true, false),
                    _ => {
                        let ty = self.store.intern(TypeDef::Class(b));
                        (self.store.size_of(ty).unwrap_or(0), false, false)
                    }
                };
                MembersOut {
                    members: Vec::new(),
                    failed,
                    overflow: false,
                    running: size,
                    union_base: 0,
                    neg_offset: 0,
                    deferred,
                }
            }
            None => MembersOut {
                members: Vec::new(),
                failed: false,
                overflow: false,
                running: 0,
                union_base: 0,
                neg_offset: 0,
                deferred: false,
            },
        };
        self.store.push_layout(cid);
        // A named union's member base is 0 (the union-mode entry),
        // independent of any base class's extent; a class's running
        // position starts after the base.
        self.layout_members_into(&cd.members, cid, is_union, 0, base, &mut out);
        self.store.pop_layout();
        // An offset computation overflowed somewhere without a
        // member-level span: reject at the declaration site.
        if out.overflow && !self.completing {
            self.diag(
                DiagId::ClassLayoutOverflow,
                cd.name.span,
                vec![Arg::Text(name.clone())],
            );
        }
        // Final size: the running position plus the accumulated negative
        // `$$=` offset. Implementation limitation: an overflowing total
        // is rejected rather than wrapped.
        let Some(size) = out.running.checked_add(out.neg_offset) else {
            if !self.completing {
                self.diag(
                    DiagId::ClassLayoutOverflow,
                    cd.name.span,
                    vec![Arg::Text(name.clone())],
                );
            }
            if let Some(ci) = self.store.class_mut(cid) {
                ci.layout_failed = true;
            }
            return false;
        };
        if let Some(ci) = self.store.class_mut(cid) {
            ci.base = base;
            ci.size = size;
            ci.members = out.members;
            ci.member_index = ci
                .members
                .iter()
                .enumerate()
                .map(|(i, m)| (m.name.clone(), i))
                .filter(|(n, _)| !n.is_empty())
                .collect();
            ci.layout_failed = out.failed || out.overflow;
            ci.layout_deferred = out.deferred;
        }
        !out.failed && !out.overflow && !out.deferred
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

    /// Lays out one member list (a class/union declaration body or an
    /// anonymous nested union) into `out` (seeded by the caller with the
    /// base-class state).
    ///
    /// Class mode: members pack at the running position; `$$=v` moves the
    /// running position to `v` (negative values accumulate into
    /// `neg_offset` and are added back into the final size). Union mode:
    /// every member sits at the union base (0, or the last `$$=` value)
    /// and the running position is the furthest member end. Anonymous
    /// nested unions overlay at the current running position and advance
    /// it by their extent. Deferred member inputs (unresolved `$$=`,
    /// deferred array dimensions, deferred or `extern` member classes)
    /// set the deferred flag — the layout stays an obligation, never an
    /// erroneous one, and its provisional numbers are not published.
    /// Whether the base-class chain publishes a member with this name
    /// (the duplicate condition spans the chain, matching the reference
    /// compiler's chain-walking member find).
    fn in_base_chain(&self, base: Option<ClassId>, name: &str) -> bool {
        let mut cur = base;
        while let Some(cid) = cur {
            let Some(info) = self.store.class(cid) else {
                return false;
            };
            if info.member_index.contains_key(name) {
                return true;
            }
            cur = info.base;
        }
        false
    }

    fn layout_members_into(
        &mut self,
        members: &'a [ClassMember],
        self_id: ClassId,
        union_mode: bool,
        union_start: i64,
        base: Option<ClassId>,
        out: &mut MembersOut,
    ) {
        if union_mode {
            out.union_base = union_start;
        }
        for (mi, m) in members.iter().enumerate() {
            match m {
                ClassMember::Offset(e) => {
                    if let Some(v) = self.fold(e).map(|c| c.as_int()) {
                        // The negative-offset accumulation is checked: a
                        // `$$=` magnitude outside the representable range
                        // (only reachable at `i64::MIN`) is rejected with
                        // the overflow condition — never saturated, which
                        // would fabricate a published layout.
                        match v.checked_neg() {
                            Some(neg) => out.neg_offset = out.neg_offset.max(neg),
                            None => {
                                if !self.completing {
                                    self.diag(
                                        DiagId::ClassLayoutOverflow,
                                        other_expr_span(e),
                                        vec![Arg::Text(
                                            self.store
                                                .class_name(self_id)
                                                .unwrap_or_default()
                                                .to_string(),
                                        )],
                                    );
                                }
                                out.failed = true;
                            }
                        }
                        if union_mode {
                            out.union_base = v;
                        } else {
                            out.running = v;
                        }
                    } else {
                        // An unresolved `$$=` leaves the running
                        // position untouched; the obligation is recorded
                        // for the const-eval consumer (M3) and the
                        // layout is marked deferred (never published as
                        // final). The governed member is the next named
                        // variable in the list.
                        let member = members[mi + 1..].iter().find_map(|nm| match nm {
                            ClassMember::Var(p) => p.name.as_ref().map(|n| n.name.clone()),
                            _ => None,
                        });
                        // During layout completion the original
                        // obligation is already recorded (and rebuilt
                        // from the fixpoint state); do not duplicate it.
                        if !self.completing {
                            self.deferred.push(Deferred::MemberOffset {
                                class: self_id,
                                member: member.unwrap_or_default(),
                                expr: e,
                            });
                        }
                        let _ = member;
                        out.deferred = true;
                    }
                }
                // Anonymous nested union: its members join the enclosing
                // member list (they land in the same member table, so
                // `outer.inner_member` resolves directly), all overlaying
                // at the enclosing list's
                // running position (class mode) or the union base (union
                // mode); the enclosing running position advances by the
                // union's extent.
                ClassMember::Union(inner) => {
                    let base = if union_mode {
                        out.union_base
                    } else {
                        out.running
                    };
                    let mut sub = MembersOut {
                        members: Vec::new(),
                        failed: out.failed,
                        overflow: false,
                        running: base,
                        union_base: base,
                        neg_offset: 0,
                        deferred: out.deferred,
                    };
                    self.layout_members_into(inner, self_id, true, base, None, &mut sub);
                    out.failed |= sub.failed;
                    out.overflow |= sub.overflow;
                    out.deferred |= sub.deferred;
                    // The sub-list's extent above its base — checked:
                    // an overflowing computation is rejected, never
                    // saturated into a fabricated advance (a rewound
                    // extent leaves the running position untouched).
                    match sub.running.checked_sub(base) {
                        Some(extent) if extent >= 0 => match base.checked_add(extent) {
                            Some(end) => out.running = out.running.max(end),
                            None => out.overflow = true,
                        },
                        Some(_) => {}
                        None => out.overflow = true,
                    }
                    out.members.extend(sub.members);
                }
                ClassMember::Var(p) => {
                    let name = p.name.clone().map(|n| n.name).unwrap_or_default();
                    // Duplicate member name (the reference compiler's
                    // "Duplicate member" condition, raised across the
                    // whole base-class chain): `pad` and `reserved` are
                    // exempt — repeated declarations of either are the
                    // layout-control idiom, and both names remain
                    // ordinary identifiers (never keywords). Anonymous
                    // slots (no name) never collide. Exempt duplicates
                    // still take their own storage: each contributes
                    // independently to the packed layout.
                    if !name.is_empty() && !matches!(&*name, "pad" | "reserved") {
                        let dup = out.members.iter().any(|m| m.name == name)
                            || self.in_base_chain(base, &name);
                        if dup && !self.completing {
                            self.diag(
                                DiagId::DuplicateMember,
                                p.span,
                                vec![Arg::Text(name.to_string())],
                            );
                        }
                    }
                    let ty = self.decl_ty(&p.ty, &p.dims, None);
                    // Recursive by-value containment — through array
                    // element chains and nested anonymous records —
                    // cannot terminate. Pointers and function pointers
                    // break the containment (a self-referential pointer
                    // is legal).
                    if self.contains_layout_in_progress(ty, self_id) {
                        if !self.completing {
                            self.diag(
                                DiagId::RecursiveClassLayout,
                                p.span,
                                vec![Arg::Text(name.to_string())],
                            );
                        }
                        out.failed = true;
                        continue;
                    }
                    let off = if union_mode {
                        out.union_base
                    } else {
                        out.running
                    };
                    let (dim, meta) = self.member_shape(ty, p);
                    match self.member_size_prop(ty) {
                        SizeProp::Known(size) => {
                            let Some(end) = off.checked_add(size) else {
                                // Implementation limitation: no wrapped layout.
                                if !self.completing {
                                    self.diag(
                                        DiagId::ClassLayoutOverflow,
                                        p.span,
                                        vec![Arg::Text(name.to_string())],
                                    );
                                }
                                out.failed = true;
                                continue;
                            };
                            out.running = if union_mode {
                                out.running.max(end)
                            } else {
                                end
                            };
                            out.members.push(MemberInfo {
                                name,
                                ty,
                                offset: off,
                                dim,
                                size: Some(size),
                                meta,
                            });
                        }
                        // A deferred constant input in the member's type
                        // (deferred dimension, deferred or `extern`
                        // member class): the layout stays deferred — an
                        // obligation, not an error — and the provisional
                        // offset is not published (the member's size
                        // stays `None`).
                        SizeProp::Deferred => {
                            out.deferred = true;
                            out.members.push(MemberInfo {
                                name,
                                ty,
                                offset: off,
                                dim,
                                size: None,
                                meta,
                            });
                        }
                        // The member's size is undefined (unspecified
                        // dimension, `Error`, or an erroneous member
                        // class): diagnosed here unless the type is the
                        // `Error` fallback (already diagnosed at
                        // resolution) or an erroneous class (diagnosed
                        // at its own declaration).
                        SizeProp::Failed => {
                            let diagnose = !self.completing
                                && !matches!(self.store.get(ty), TypeDef::Error)
                                && !matches!(self.store.get(ty), TypeDef::Class(_));
                            if diagnose {
                                self.diag(
                                    DiagId::SizeUndefined,
                                    p.span,
                                    vec![Arg::Text(name.to_string())],
                                );
                            }
                            out.failed = true;
                        }
                    }
                }
            }
        }
    }

    /// Whether `ty` contains, by value (through array element chains
    /// only — pointers and function pointers break containment), the
    /// class being laid out or any class whose layout is in progress.
    fn contains_layout_in_progress(&self, ty: TypeId, self_id: ClassId) -> bool {
        let mut cur = ty;
        loop {
            match self.store.get(cur) {
                TypeDef::Array { elem, .. } => cur = *elem,
                TypeDef::Class(c) => return *c == self_id || self.store.layout_in_progress(*c),
                _ => return false,
            }
        }
    }

    /// The layout size of one member type: the three-way propagation
    /// answer (no diagnostics — the caller decides what the failure
    /// mode reports). Deferred inputs anywhere in the type make the
    /// member deferred; pointers break the dependency.
    fn member_size_prop(&self, ty: TypeId) -> SizeProp {
        match self.store.get(ty) {
            TypeDef::Array {
                elem,
                dim,
                deferred,
            } => {
                if deferred.is_some() {
                    return SizeProp::Deferred;
                }
                match self.member_size_prop(*elem) {
                    SizeProp::Known(es) => match dim {
                        Some(n) if *n >= 0 => es
                            .checked_mul(*n)
                            .map(SizeProp::Known)
                            .unwrap_or(SizeProp::Failed),
                        _ => SizeProp::Failed,
                    },
                    other => other,
                }
            }
            TypeDef::Class(c) => match self.store.class(*c) {
                Some(ci) if ci.layout_failed => SizeProp::Failed,
                Some(ci) if !ci.is_publishable() => SizeProp::Deferred,
                Some(ci) => SizeProp::Known(ci.size),
                None => SizeProp::Failed,
            },
            TypeDef::Error => SizeProp::Failed,
            _ => self
                .store
                .size_of(ty)
                .map(SizeProp::Known)
                .unwrap_or(SizeProp::Failed),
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
    /// Whether a linkage is an `extern`-family binding form (the
    /// `extern`/`import`/`_extern`/`_import`/`_intern` declarations).
    /// Each symbol may be extern'd only once: a second extern-family
    /// declaration of the same name is a redefinition.
    const fn extern_family(linkage: Linkage) -> bool {
        matches!(
            linkage,
            Linkage::Extern
                | Linkage::Import
                | Linkage::UnderscoreExtern
                | Linkage::UnderscoreImport
                | Linkage::Intern
        )
    }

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
        // invalid size (HC-TYP-12); an unspecified dimension is fine
        // (inferred from a brace initializer's item count).
        let ty = match &p.inline_class {
            Some(cd) => self.inline_var_ty(cd, p),
            None => self.decl_ty(&p.ty, &p.dims, p.init.as_ref()),
        };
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
                Symbol::Var(v) if v.linkage == Linkage::Import && !Self::extern_family(linkage) => {
                    self.diag(
                        DiagId::DefineImportedSymbol,
                        p.span,
                        vec![Arg::Text(name.to_string())],
                    );
                }
                Symbol::Var(v)
                    if Self::extern_family(v.linkage) && Self::extern_family(linkage) =>
                {
                    // Each symbol may be extern'd only once: a second
                    // extern-family declaration is a redefinition.
                    self.diag(
                        DiagId::Redefinition,
                        p.span,
                        vec![Arg::Text(name.to_string())],
                    );
                }
                Symbol::Var(v) if Self::extern_family(v.linkage) => {
                    // `extern`-then-define: the forward reference is
                    // fulfilled (recorded project decision).
                }
                Symbol::Class(_) => {
                    // Class names namespace separately from functions
                    // and variables (recorded project decision).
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
        // A non-constant initializer is a deferred const-eval obligation
        // (M3); the global is declared permissively either way.
        if let (Some(e), None) = (&p.init, init_const) {
            self.deferred.push(Deferred::GlobalInit {
                global: self.globals.len(),
                expr: e,
            });
        }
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
            sym: id,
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
    fn check_decl_dims(&mut self, dims: &'a [ArrayDim], _span: crate::diag::Span) {
        for d in dims {
            if let Some(e) = &d.count
                && let Some(Const::Int(n)) = self.fold(e)
                && n <= 0
            {
                self.diag(DiagId::InvalidArraySize, d.span, vec![Arg::Int(n)]);
            }
        }
    }

    /// The type of a variable declared with an inline anonymous
    /// `class`/`union` retype (`I64i union { ... } x;`): the anonymous
    /// record is declared (laid out) and *is* the variable's type. A
    /// `static` local inline union is the unsupported static-union
    /// condition ([`DiagId::StaticUnionUnsupported`]); the variable is
    /// typed permissively (`Error`) and analysis continues.
    fn inline_var_ty(&mut self, cd: &'a ast::ClassDecl, p: &'a ast::Param) -> TypeId {
        if p.static_ && cd.kind == ClassKind::Union {
            self.diag(DiagId::StaticUnionUnsupported, p.span, Vec::new());
            self.declare_class(cd, Linkage::Defined, None);
            return self.ty_error;
        }
        self.declare_class(cd, Linkage::Defined, None)
            .map_or(self.ty_error, |c| self.store.intern(TypeDef::Class(c)))
    }

    /// Declares a local variable: binds in the current scope (shadowing
    /// is allowed), records the parameter-less `VarSymbol`.
    fn declare_local_var(&mut self, p: &'a ast::Param) {
        let name = p.name.clone().map(|n| n.name).unwrap_or_default();
        if name.is_empty() {
            return;
        }
        self.check_decl_dims(&p.dims, p.span);
        // Brace-list initialization is the static-storage form (the
        // reference's local-declaration lane parses the initializer as
        // a single expression): a brace list on an automatic local is
        // a language rule, diagnosed at the initializer.
        if !p.static_
            && let Some(Expr::InitList { span, .. }) = p.init
        {
            self.diag(DiagId::LocalInitList, span, Vec::new());
        }
        let ty = match &p.inline_class {
            Some(cd) => self.inline_var_ty(cd, p),
            None => self.decl_ty(&p.ty, &p.dims, p.init.as_ref()),
        };
        let id = self.push_symbol(Symbol::Var(VarSymbol {
            ty,
            linkage: Self::plain_linkage(p.static_, false),
            span: p.span,
            is_param: false,
            static_: p.static_,
            no_warn: false,
            used: false,
        }));
        // Local redefinition in the same block: allowed (the fresh
        // binding overwrites); not a catalogued diagnostic for locals.
        let depth = self.scopes.len();
        self.scopes[depth - 1].bind(name.clone(), id);
        if let Some(sid) = self.scope_ids.last().copied() {
            self.local_decls.push(LocalDecl {
                scope: sid,
                name,
                sym: id,
                is_param: false,
            });
        }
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
            // A default argument that is not a folded constant is a
            // deferred const-eval obligation (M3): the parameter still
            // carries its default marker; only the execution is owed.
            if has_default
                && !lastclass
                && let (Some(e), None) = (&p.init, self.fold(p.init.as_ref().unwrap()))
            {
                self.deferred.push(Deferred::ParamDefault {
                    fun: self.functions.len(),
                    param: params.len(),
                    expr: e,
                });
            }
            params.push(FunParam {
                name: p.name.clone().map(|n| n.name),
                ty: base_ty,
                ty_name: Some(Self::ty_plain_name(&p.ty)),
                has_default,
                default_is_lastclass: lastclass,
                default_expr: p.init.as_ref(),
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
                    let prev = self.functions[*old].clone();
                    if Self::extern_family(prev.linkage) && Self::extern_family(linkage) {
                        // Each symbol may be extern'd only once: a
                        // second extern-family declaration is a
                        // redefinition.
                        self.diag(
                            DiagId::Redefinition,
                            f.span,
                            vec![Arg::Text(name.to_string())],
                        );
                    } else if prev.linkage == Linkage::Import && !prev.has_body {
                        // Defining an `import`-declared function:
                        // catalogued (HC-ERR).
                        self.diag(
                            DiagId::DefineImportedSymbol,
                            f.span,
                            vec![Arg::Text(name.to_string())],
                        );
                    } else if prev.has_body {
                        self.diag(
                            DiagId::Redefinition,
                            f.span,
                            vec![Arg::Text(name.to_string())],
                        );
                    }
                    // A definition replaces a prototype; a repeated
                    // plain prototype of a definition is silent.
                    false
                }
                Symbol::FloatConst { .. } | Symbol::Intrinsic(_) | Symbol::Class(_) => {
                    // Built-in/class shadow: class names namespace
                    // separately from functions and variables; a
                    // function named like a class coexists.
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

    /// Walks one function body in its own scope and resolves `goto`
    /// targets against the body's label set.
    fn fun_body(&mut self, fun_idx: usize, body: &'a Block) {
        let outer = self.fctx.replace(FunCtx {
            labels: HashMap::new(),
            label_depths: {
                let mut m = HashMap::new();
                collect_label_depths(&body.stmts, 0, &mut m);
                m
            },
            gotos: Vec::new(),
            try_depth: 0,
            ret: self.functions[fun_idx].ret,
        });
        let outer_fun = self.cur_fun.replace(fun_idx);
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
        // Parameter scope.
        self.push_scope();
        {
            let top = self.scopes.len() - 1;
            for (n, id) in param_ids {
                if !n.is_empty() {
                    self.scopes[top].bind(n.clone(), id);
                    if let Some(sid) = self.scope_ids.last().copied() {
                        self.local_decls.push(LocalDecl {
                            scope: sid,
                            name: n,
                            sym: id,
                            is_param: true,
                        });
                    }
                }
            }
            if is_variadic {
                // `argc`/`argv[]`: the synthesized variadic pair
                // (`argv` dimension 127: the language's documented
                // variadic-argument bound).
                let argc_ty = self.ty_i64;
                let argv_elem = self.ty_i64;
                let argv_ty = self.store.intern(TypeDef::Array {
                    elem: argv_elem,
                    dim: Some(127),
                    deferred: None,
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
                if let Some(sid) = self.scope_ids.last().copied() {
                    self.local_decls.push(LocalDecl {
                        scope: sid,
                        name: Box::from("argc"),
                        sym: argc,
                        is_param: true,
                    });
                    self.local_decls.push(LocalDecl {
                        scope: sid,
                        name: Box::from("argv"),
                        sym: argv,
                        is_param: true,
                    });
                }
            }
        }
        self.block(body);
        self.pop_scope();
        // HC-FUN-21: falling off the end of a value-returning function
        // yields an undefined value with **no diagnostic** — the
        // reference emits none; M2 must not invent one.
        // `goto` resolution against the body's label set.
        if let Some(ctx) = self.fctx.take() {
            for (label, span, depth) in ctx.gotos {
                if !ctx.labels.contains_key(&*label) {
                    self.diag(
                        DiagId::UndefinedLabel,
                        span,
                        vec![Arg::Text(label.to_string())],
                    );
                } else if let Some(&d0) = ctx.label_depths.get(&*label)
                    && d0 > depth
                {
                    // HC-D073: the target label sits inside a protected
                    // region the `goto` site is not part of.
                    self.diag(
                        DiagId::GotoIntoProtectedRegion,
                        span,
                        vec![Arg::Text(label.to_string())],
                    );
                }
            }
        }
        self.fctx = outer;
        self.cur_fun = outer_fun;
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
                    // `import` in JIT mode: rejected (there is nothing
                    // to import into a freshly built JIT image).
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
    /// the extern table holds one entry per symbol).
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
    /// The resolved member identity, for member accesses.
    member: Option<MemberSem>,
    /// The resolved declaration, for identifier uses.
    ident: Option<ResolvedIdent>,
    /// The resolved call target, for call-shaped expressions.
    call: Option<CallSem>,
    /// This expression's semantic-table identity (set by the
    /// [`Analyzer::expr`] wrapper).
    sem: Option<ExprSemId>,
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
    /// Evaluates one expression permissively and records its semantic
    /// resolution in the semantic table, returning the [`Val`].
    fn expr(&mut self, e: &'a Expr) -> Val {
        let mut v = self.expr_inner(e);
        let id = ExprSemId(self.expr_sem.len() as u32);
        let category = if v.is_type {
            ValueCategory::Type
        } else if v.lvalue {
            ValueCategory::Lvalue
        } else {
            ValueCategory::Rvalue
        };
        self.expr_sem.push(ExprSem {
            ty: v.ty,
            category,
            konst: v.konst,
            call: v.call.take(),
            member: v.member.take(),
            ident: v.ident.take(),
            conv: None,
            src: e,
        });
        self.expr_ids.insert(e as *const Expr as usize, id);
        v.sem = Some(id);
        v
    }

    /// The implicit conversion a use site requires from `from` to `to`
    /// when the consumer demands a different representation (the
    /// truncate-on-store / extend-on-load value model over HolyC's
    /// 64-bit-word values — no conventional-C conversion restrictions
    /// apply). `None`: the value carries over as-is with no conversion
    /// demanded at all.
    fn conv_for(&self, from: TypeId, to: TypeId) -> Option<Conversion> {
        if from == to {
            return None;
        }
        use crate::sema::ty::{Signedness, TypeDef};
        let (fd, td) = (self.store.get(from), self.store.get(to));
        if matches!(fd, TypeDef::Error) || matches!(td, TypeDef::Error) {
            return None;
        }
        let mk = |kind: ConvKind| Some(Conversion { from, to, kind });
        let scalar = |td: &TypeDef| -> Option<(u32, bool)> {
            let TypeDef::Builtin(b) = td else { return None };
            let bt = BUILTIN_TYPES.get(*b as usize)?;
            Some((bt.size, bt.signedness == Signedness::Float))
        };
        // A word type (pointer, function pointer, class, array) on
        // either side: the 64-bit-word interconversion. Representation-
        // identical pairs record `AsIs` (demanded but no emitted
        // operation — deliberately distinct from `conv: None`); wider
        // mismatches are bit-level reinterpretations.
        let is_word = |td: &TypeDef| {
            matches!(
                td,
                TypeDef::Ptr(_)
                    | TypeDef::FunPtr { .. }
                    | TypeDef::Class(_)
                    | TypeDef::Array { .. }
            )
        };
        if is_word(fd) || is_word(td) {
            let same = match (self.store.size_of(from), self.store.size_of(to)) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            };
            return mk(if same {
                ConvKind::AsIs
            } else {
                ConvKind::Reinterpret
            });
        }
        let (fs, ff) = scalar(fd)?;
        let (ts, tf) = scalar(td)?;
        match (ff, tf) {
            (true, true) => None,
            (true, false) => mk(ConvKind::FloatInt),
            (false, true) => mk(ConvKind::FloatInt),
            (false, false) => match fs.cmp(&ts) {
                // The destination is the consumer: wider is an extend,
                // narrower is a truncate.
                std::cmp::Ordering::Less => mk(ConvKind::Extend),
                std::cmp::Ordering::Greater => mk(ConvKind::Truncate),
                std::cmp::Ordering::Equal => None,
            },
        }
    }

    /// Evaluates one expression permissively, returning its [`Val`].
    fn expr_inner(&mut self, e: &'a Expr) -> Val {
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
                        ident: Some(ResolvedIdent::Var(sid)),
                        ..Val::default()
                    },
                    Symbol::Fun(idx) => Val {
                        ty: self.ty_error,
                        fun: Some(*idx),
                        ident: Some(ResolvedIdent::Fun(*idx)),
                        ..Val::default()
                    },
                    Symbol::Class(cid) => {
                        let cid = *cid;
                        let ty = self.store.intern(TypeDef::Class(cid));
                        Val {
                            ty,
                            is_type: true,
                            ident: Some(ResolvedIdent::Class(cid)),
                            ..Val::default()
                        }
                    }
                    Symbol::FloatConst { value } => Val {
                        ty: self.ty_f64,
                        konst: Some(Const::Float(*value)),
                        ident: Some(ResolvedIdent::FloatConst),
                        ..Val::default()
                    },
                    Symbol::Intrinsic(i) => Val {
                        ty: self.ty_error,
                        intrinsic: Some(*i),
                        ident: Some(ResolvedIdent::Intrinsic(*i)),
                        ..Val::default()
                    },
                }
            }
            None => {
                // Unresolved identifier in an expression: the illegal
                // forward-reference violation. Analysis continues with
                // the permissive fallback.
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
                // A function (or intrinsic) symbol has no type: its
                // `sizeof` is defined only through debug info, which
                // this pipeline does not produce — the "size not
                // defined" condition (HC-TYP-13).
                if self.root_is_fun(&root) {
                    self.diag(DiagId::SizeUndefined, target_span(target), Vec::new());
                } else {
                    self.diag(
                        DiagId::NotAClass,
                        target_span(target),
                        vec![Arg::Text(root.clone())],
                    );
                }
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
                // A deferred layout is an obligation, not an error: no
                // diagnostic fires, the value simply does not fold (M3
                // const-eval resolves it).
                if size_state_of(&self.store, cur) != SizeState::Deferred {
                    self.diag(DiagId::SizeUndefined, target_span(target), Vec::new());
                }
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

    /// Whether a sizeof/offset root name resolves to a function or
    /// intrinsic symbol (whose `sizeof` is the debug-info size).
    fn root_is_fun(&self, name: &str) -> bool {
        self.scopes[0]
            .lookup(&self.scopes, name)
            .is_some_and(|id| matches!(self.sym(id), Symbol::Fun(_) | Symbol::Intrinsic(_)))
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
        let mut deferred_path = false;
        let mut cur = cur;
        for m in &path {
            let class = match self.deref_to_class(cur, span) {
                Some(c) => c,
                None => return Val::of(self.ty_i64),
            };
            match self.find_member_with(class, m) {
                Some((owner, _, member)) => {
                    // An unpublished (deferred or erroneous) owning class
                    // never yields a concrete offset: the value simply
                    // does not fold (the deferred state is an M3
                    // obligation, not a diagnostic).
                    if !self
                        .store
                        .class(owner)
                        .is_some_and(|ci| ci.is_publishable())
                    {
                        deferred_path = true;
                    }
                    total = total.checked_add(member.offset).unwrap_or(i64::MAX);
                    cur = member.ty;
                }
                None => {
                    self.diag(DiagId::UnknownMember, span, vec![Arg::Text(m.clone())]);
                    return Val::of(self.ty_i64);
                }
            }
        }
        if deferred_path {
            return Val::of(self.ty_i64);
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
                let konst = match (other, v.konst) {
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
                    None => v.konst,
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
        // The value use site: record the conversion to the target type.
        if let (Some(conv), Some(sid)) = (self.conv_for(v.ty, t.ty), v.sem) {
            self.expr_sem[sid.0 as usize].conv = Some(conv);
        }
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
            // An indexed element is an lvalue (there is no const
            // qualification: every array/pointer element is assignable,
            // including sub-integer union byte access).
            TypeDef::Array { elem, .. } => Val {
                ty: *elem,
                lvalue: true,
                ..Val::default()
            },
            TypeDef::Ptr(p) => Val {
                ty: *p,
                lvalue: true,
                ..Val::default()
            },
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
            Some(m) => {
                let member = self
                    .find_member_with(class_id, &name.name)
                    .map(|(c, i, m)| {
                        // The offset carries the owning class's layout
                        // state: a provisional number is never published
                        // as a concrete offset.
                        let offset = match self.store.class(c) {
                            Some(ci) if ci.layout_failed => MemberOffset::Erroneous,
                            Some(ci) if !ci.is_publishable() => MemberOffset::Deferred,
                            _ => MemberOffset::Known(m.offset),
                        };
                        MemberSem {
                            class: c,
                            member: i,
                            offset,
                        }
                    });
                Val {
                    ty: m.ty,
                    lvalue: true,
                    member,
                    ..Val::default()
                }
            }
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

    /// Finds a member with its owning class and index (the member may
    /// live in a base class).
    fn find_member_with(&self, class: ClassId, name: &str) -> Option<(ClassId, usize, MemberInfo)> {
        let mut cur = Some(class);
        while let Some(cid) = cur {
            let info = self.store.class(cid)?;
            if let Some(&idx) = info.member_index.get(name) {
                return Some((cid, idx, info.members[idx].clone()));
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
            // A value/function symbol of the same name wins: fall
            // through to the real call path below.
            let shadowed = self.lookup(&id.name).is_some_and(|cid| {
                matches!(
                    self.sym(cid),
                    Symbol::Var(_) | Symbol::Fun(_) | Symbol::Intrinsic(_)
                )
            });
            if !shadowed {
                // The cast shape: the parenthesized content is the
                // target type, so the form carries exactly one argument
                // slot. Arguments are still evaluated (their diagnostics
                // — including unresolved identifiers — are preserved),
                // and surplus slots are an arity violation.
                for a in args {
                    if let Some(e) = &a.expr {
                        self.expr(e);
                    }
                }
                if args.len() != 1 {
                    self.diag(
                        DiagId::CallArgumentCount,
                        span,
                        vec![Arg::Int(args.len() as i64), Arg::Int(1)],
                    );
                }
                let target = self.resolve_named_ty(id, 0, id.span);
                return Val {
                    ty: target,
                    is_type: true,
                    call: Some(CallSem {
                        target: CallTarget::Cast,
                        defaulted: Vec::new(),
                    }),
                    ..Val::default()
                };
            }
        }
        let cv = self.expr(callee);
        // Evaluate arguments (empty slots contribute nothing); the
        // values feed the parameter-conversion recording below.
        let arg_vals: Vec<Option<Val>> = args
            .iter()
            .map(|a| a.expr.as_ref().map(|e| self.expr(e)))
            .collect();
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
            // Record the parameter conversions and the defaults filled
            // at this call site.
            let param_tys: Vec<TypeId> = self.functions[idx].params.iter().map(|p| p.ty).collect();
            for (j, av) in arg_vals.iter().flatten().enumerate() {
                if let (Some(pt), Some(sid)) = (param_tys.get(j).copied(), av.sem)
                    && let Some(conv) = self.conv_for(av.ty, pt)
                {
                    self.expr_sem[sid.0 as usize].conv = Some(conv);
                }
            }
            let mut defaulted: Vec<usize> = empty
                .iter()
                .copied()
                .filter(|&i| defaults.get(i).copied().unwrap_or(false))
                .collect();
            for (i, &d) in defaults.iter().enumerate().skip(args.len().min(n_params)) {
                if d {
                    defaulted.push(i);
                }
            }
            defaulted.sort_unstable();
            defaulted.dedup();
            return Val {
                call: Some(CallSem {
                    target: CallTarget::Function(idx),
                    defaulted,
                }),
                ..Val::of(ret)
            };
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
            let ty = match sig.ret {
                builtins::RetKind::Scalar { size, signedness } => self.scalar_by(size, signedness),
                // `GetRBP() -> U8 *`: a genuine pointer type over the
                // byte built-in, not a same-width integer substitute.
                builtins::RetKind::PtrU8 => {
                    let u8 = self.store.intern(TypeDef::Builtin(builtin_idx("U8")));
                    self.store.intern(TypeDef::Ptr(u8))
                }
            };
            return Val {
                call: Some(CallSem {
                    target: CallTarget::Intrinsic(i),
                    defaulted: Vec::new(),
                }),
                ..Val::of(ty)
            };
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
                Val {
                    call: Some(CallSem {
                        target: CallTarget::Indirect,
                        defaulted: Vec::new(),
                    }),
                    ..Val::of(ret)
                }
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
            Some(Symbol::Fun(idx)) => Val {
                // Record the resolution: the lowering lowers the
                // implicit call exactly like an explicit variadic
                // call to the builtin declaration.
                call: Some(CallSem {
                    target: CallTarget::Function(*idx),
                    defaulted: Vec::new(),
                }),
                ..Val::of(self.functions[*idx].ret)
            },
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
    fn fold(&mut self, e: &'a Expr) -> Option<Const> {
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
                    // The M3-extended constant subset: a constant-position
                    // reference to a *folded global constant* folds.
                    // Identity match on the global's own symbol — a
                    // shadowing local (different identity) never folds
                    // through this rule.
                    Symbol::Var(_) => self
                        .globals
                        .iter()
                        .find(|g| g.sym == sid)
                        .and_then(|g| g.init_const),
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
                    let (owner, _, member) = self.find_member_with(class, m)?;
                    // A provisional offset never folds: an unpublished
                    // owning class defers the whole expression.
                    if !self
                        .store
                        .class(owner)
                        .is_some_and(|ci| ci.is_publishable())
                    {
                        return None;
                    }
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
