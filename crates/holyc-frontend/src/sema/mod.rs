// SPDX-License-Identifier: AGPL-3.0-only
//! Semantic analysis (milestone M2).
//!
//! Sema turns a parsed [`Unit`](crate::parser::ast::Unit) into an
//! [`Analysis`]: resolved types and layouts, function signatures with
//! linkage, the unresolved-external table, and the collected top-level
//! statement block — plus every M2 diagnostic the language defines.
//!
//! # What M2 is (and is not)
//!
//! M2 is the *semantic* layer: name resolution, declaration and layout
//! validation, signature/arity checking, the compile-time-constant
//! subset (array dimensions, `sizeof`/`offset`, `defined`, switch case
//! labels), and diagnostics. It is **not** MIR: there is no lowering, no
//! instruction selection, and no evaluation of non-constant expressions
//! (compile-time execution of arbitrary expressions arrives with the M3
//! const-eval engine; M2 folds only the documented constant subset).
//!
//! # Permissiveness
//!
//! HolyC does not type-check (architecture F4): type mismatches in
//! assignments, arguments, and arithmetic are *not* errors. Sema assigns
//! every expression a type permissively (an unresolved name yields the
//! [`Error`](crate::sema::ty::TypeDef::Error) fallback so analysis
//! continues) and emits diagnostics **only** for catalogued conditions.
//!
//! # Single-pass, declaration-order semantics
//!
//! The reference resolves names through hash tables populated as it
//! compiles: a name resolves only after its declaration. Sema mirrors
//! that with one ordered pass — classes, functions, and globals become
//! visible at their declaration site; functions are recursive (the name
//! is bound before the body is walked) and a call to a not-yet-declared
//! function is a forward-reference violation.
//!
//! # Stack safety
//!
//! Sema walks the parser-produced AST recursively. Parser-produced trees
//! have bounded structural depth (`CompilerOptions::max_ast_depth`,
//! default 512) and bounded statement nesting
//! (`max_nesting_depth`, default 128); sema's per-level stack frames are
//! an order of magnitude smaller than the parser's guarded recursion
//! (no clones, no derived recursion — a plain match per node), so the
//! same limits keep sema's recursion within the smallest thread stack
//! any supported platform guarantees. Class-layout recursion (inheritance
//! chains, member chains) is iterative or cycle-guarded, never
//! unbounded recursion. Sema must not be pointed at embedder-assembled
//! unbounded trees without re-establishing a depth bound (the
//! `Expr` structural-depth invariant applies).
//!
//! # Modules
//!
//! - The `ty` module — the interned type system and the class table
//!   (re-exported types: [`ClassInfo`], [`TypeId`], [`TypeStore`], …).
//! - The `symbols` module — symbols, linkage, lexical scopes
//!   (re-exported: [`Linkage`], [`SymId`], [`ExternRef`]).
//! - The `builtins` module — built-in float constants and the intrinsic
//!   family (re-exported: [`BUILTIN_FLOAT_CONSTS`]).
//! - The `constfold` module — the constant-expression folder
//!   (re-exported: [`Const`]).
//! - The `check` module — the analyzer pass itself (re-exported:
//!   [`analyze`], [`Analysis`]).

mod builtins;
mod check;
mod constfold;
mod sem;
mod symbols;
mod ty;

pub use builtins::{
    BUILTIN_FLOAT_CONSTS, IMPLICIT_CALLER, IMPLICIT_EXCEPT_CH, IMPLICIT_PRINT, IMPLICIT_PUTCHARS,
    IMPLICIT_THROW, IntrinsicSig, float_const,
};
pub use check::{Analysis, analyze};
pub use constfold::Const;
pub use sem::{
    CallSem, CallTarget, ClassLayoutState, ConvKind, Conversion, Deferred, DimState, ExprSem,
    ExprSemId, LocalDecl, MemberOffset, MemberSem, ResolvedIdent, ScopeId, ScopeRecord, SizeState,
    ValueCategory,
};
pub use symbols::{ExternRef, Intrinsic, Linkage, Scope, SymId, Symbol, VarSymbol};
pub use ty::{
    BUILTIN_TYPES, BuiltinType, ClassId, ClassInfo, MemberInfo, PTR_SIZE, ParamType, Signedness,
    TypeDef, TypeId, TypeStore, builtin_type,
};

use crate::diag::Span;
use crate::parser::ast::{Block, Expr, FunFlags, Stmt};

/// A resolved function signature and (borrowed) body.
#[derive(Debug, Clone)]
pub struct FunInfo<'a> {
    /// Function name.
    pub name: Box<str>,
    /// Declaration span.
    pub span: Span,
    /// Return type.
    pub ret: TypeId,
    /// Parameters in declaration order.
    pub params: Vec<FunParam<'a>>,
    /// `...` variadic terminator (the `argc`/`argv` pair is materialized
    /// in the function's scope during analysis).
    pub variadic: bool,
    /// Declaration flags (`public`/`static`/`interrupt`/…).
    pub flags: FunFlags,
    /// Binding form.
    pub linkage: Linkage,
    /// The body, borrowed from the unit (`None` for declarations).
    pub body: Option<&'a Block>,
    /// Whether this record is a definition (has a body) rather than a
    /// declaration.
    pub has_body: bool,
    /// The `_intern` opcode expression, preserved for lowering (M3).
    pub intern_opcode: Option<&'a Expr>,
}

/// One resolved parameter.
#[derive(Debug, Clone)]
pub struct FunParam<'a> {
    /// Parameter name (`None`: an empty default-arg slot or anonymous
    /// member).
    pub name: Option<Box<str>>,
    /// Parameter type.
    pub ty: TypeId,
    /// The declared type's source name, retained for `lastclass` default
    /// materialization and deferred reflection (architecture §13.6).
    pub ty_name: Option<Box<str>>,
    /// The parameter carries a default argument.
    pub has_default: bool,
    /// The default is the `lastclass` keyword (bound to the previous
    /// argument's class name).
    pub default_is_lastclass: bool,
    /// The default-argument source expression (provenance; M3 executes
    /// non-constant defaults during const-eval).
    pub default_expr: Option<&'a crate::parser::ast::Expr>,
}

/// A resolved global (or class-tail) variable.
#[derive(Debug, Clone)]
pub struct GlobalInfo<'a> {
    /// Variable name.
    pub name: Box<str>,
    /// The declared symbol's identity — the exact binding a constant-
    /// position identifier reference resolves to (a shadowing local
    /// carries a different identity and never folds through this).
    pub sym: SymId,
    /// Declared type (stars and one array dimension folded in).
    pub ty: TypeId,
    /// Binding form.
    pub linkage: Linkage,
    /// Declaration span.
    pub span: Span,
    /// The initializer, borrowed from the unit.
    pub init: Option<&'a Expr>,
    /// The folded constant initializer, when the initializer is a
    /// compile-time constant (global-initializer const-eval input for
    /// M3; `None` for non-constant or absent initializers).
    pub init_const: Option<Const>,
}

/// The synthetic top-level initialization block.
///
/// HolyC has no `main()`: statements outside functions execute in source
/// order on start-up. Sema collects them here (F19); M3 lowers this list
/// into the init block MIR artifact. Declarations are *not* part of the
/// block — they take effect at declaration time; the block carries the
/// executable statements only.
#[derive(Debug, Default)]
pub struct InitBlock<'a> {
    /// Top-level executable statements in source order.
    pub stmts: Vec<&'a Stmt>,
}
