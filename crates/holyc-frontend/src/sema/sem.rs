// SPDX-License-Identifier: AGPL-3.0-only
//! The semantic output tables: resolved identities M3 consumes.
//!
//! M2's analysis produces more than diagnostics: every expression is
//! resolved to a type, a value category, a folded constant (when one
//! exists), a call target, a member identity, and any implicit
//! conversion its use site requires. M3 (MIR construction) consumes
//! these tables so it never re-derives semantics — there is exactly one
//! semantic analyzer.
//!
//! # Representation: stable node identities + side tables
//!
//! Every expression evaluated during analysis is assigned a
//! [`ExprSemId`] and its resolution is recorded in the analysis's
//! semantic table. The identity is **not** the source span (spans are
//! locations, not identities: two expressions can share one) and not a
//! raw pointer. [`super::Analysis::expr_sem`] maps a borrowed AST expression
//! back to its identity by address, which is exact for the analyzer's
//! own traversal (the table and the lookup share the unit's lifetime);
//! consumers never construct identities themselves.
//!
//! # Deferred obligations
//!
//! HolyC evaluates several constant positions with its compile-time
//! expression *engine* (array dimensions, `$$=` offsets, switch case
//! labels, global initializers, default arguments). M2 folds only the
//! documented constant subset; expressions outside it become
//! [`Deferred`] obligations — identifiable records M3's const-eval
//! resolves. A layout, dimension, or switch whose inputs are deferred
//! is **never published as a concrete result**: consumers distinguish
//! complete, deferred, and erroneous outcomes (see
//! [`DimState`] and [`ClassLayoutState`]).

use crate::diag::Span;
use crate::parser::ast::{self, Expr};
use crate::sema::constfold::Const;
use crate::sema::symbols::{Intrinsic, SymId};
use crate::sema::ty::{ClassId, TypeId};

/// A stable identity for one analyzed expression.
///
/// Assigned in traversal order; never reused within an analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ExprSemId(pub(crate) u32);

impl ExprSemId {
    /// The identity of the `i`-th analyzed expression (evaluation
    /// order) — the index into the analysis's semantic table.
    #[must_use]
    pub const fn from_index(i: u32) -> Self {
        Self(i)
    }

    /// The table index of this identity.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// A stable identity for one recorded lexical scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ScopeId(pub(crate) u32);

impl ScopeId {
    /// The identity of the `i`-th recorded scope (the index into the
    /// analysis's scope chain).
    #[must_use]
    pub const fn from_index(i: u32) -> Self {
        Self(i)
    }

    /// The scope-chain index of this identity.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// The value category of an expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueCategory {
    /// An assignable object (variable, member, indexed element).
    Lvalue,
    /// A computed value (literal, arithmetic, call result).
    Rvalue,
    /// A type name used where a value is syntactically expected — the
    /// reinterpret-cast shape (`x(Type)`); it denotes no value.
    Type,
}

/// The kind of implicit conversion a use site requires.
///
/// HolyC passes values as 64-bit words and does not type-check; the
/// conversion record tells M3 what the *slot* semantics demand (the
/// truncate-on-store / extend-on-load / reinterpret model), not an
/// error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConvKind {
    /// The destination is narrower than the source value.
    Truncate,
    /// The destination is wider than the source value.
    Extend,
    /// Float ↔ integer conversion (either direction).
    FloatInt,
    /// Bit-level reinterpretation between values whose representations
    /// differ (e.g. a class instance word-sliced into an integer of a
    /// different width).
    Reinterpret,
    /// The conversion is semantically demanded but representation-
    /// identical: M3 may emit **no** operation. This is deliberately
    /// distinct from `conv: None`, which means the use site demands no
    /// conversion at all — `AsIs` records that the word-model
    /// interconversion happened and was found to be a no-op.
    AsIs,
}

/// One required implicit conversion at a use site (assignment, call
/// argument, `return`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Conversion {
    /// The producing type.
    pub from: TypeId,
    /// The consuming type.
    pub to: TypeId,
    /// What the conversion demands.
    pub kind: ConvKind,
}

/// What a call expression resolved to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallTarget {
    /// A declared function (index into the analysis function table).
    Function(usize),
    /// A compiler intrinsic (the `_intern` family).
    Intrinsic(Intrinsic),
    /// A call through a function-pointer variable.
    Indirect,
    /// The reinterpret-cast shape (`Type(args)`): no call happens.
    Cast,
}

/// The resolved shape of one call site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallSem {
    /// The resolution target.
    pub target: CallTarget,
    /// Parameters filled from a default at this call site (omitted
    /// trailing arguments or empty slots), by parameter index.
    pub defaulted: Vec<usize>,
}

/// The state of one member's byte offset.
///
/// A member offset is a concrete fact only when the owning class's
/// layout is published; deferred and erroneous layouts propagate their
/// state into the offset itself, so a consumer can never read a
/// provisional number as a resolved one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MemberOffset {
    /// A concrete byte offset in the instance.
    Known(i64),
    /// The owning class's layout is deferred (M3 const-eval obligation);
    /// the provisional offset is not published.
    Deferred,
    /// The owning class's layout failed (recursion or overflow).
    Erroneous,
}

/// The resolved identity of one member access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MemberSem {
    /// The class the member was found in (after the base chain).
    pub class: ClassId,
    /// The member index within that class.
    pub member: usize,
    /// The member's byte offset in the instance (with its layout
    /// state — see [`MemberOffset`]).
    pub offset: MemberOffset,
}

/// The declaration an identifier use resolved to.
///
/// Every resolved identifier use in the semantic table records one of
/// these, so M3 never repeats scope-chain name resolution: the payload
/// *is* the declaration identity (a [`SymId`] into the analysis symbol
/// arena, a function-table index, or a class id). Declaration
/// information stays queryable through the analysis's symbol,
/// function, and class accessors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResolvedIdent {
    /// A variable declaration (global, local, parameter, or the
    /// synthetic variadic pair): the symbol identity.
    Var(SymId),
    /// A function declaration: the function-table index.
    Fun(usize),
    /// A class/union type name: the class identity.
    Class(ClassId),
    /// A compiler-provided float constant.
    FloatConst,
    /// A compiler-provided intrinsic.
    Intrinsic(Intrinsic),
}

/// The semantic resolution of one expression.
#[derive(Debug, Clone)]
pub struct ExprSem<'a> {
    /// The (permissive) resolved type.
    pub ty: TypeId,
    /// The value category.
    pub category: ValueCategory,
    /// The folded compile-time constant, when the expression folds.
    pub konst: Option<Const>,
    /// The call resolution, for call-shaped expressions.
    pub call: Option<CallSem>,
    /// The member resolution, for member accesses.
    pub member: Option<MemberSem>,
    /// The resolved declaration, for identifier uses.
    pub ident: Option<ResolvedIdent>,
    /// The implicit conversion this expression's value requires at its
    /// use site, when the consumer's type differs.
    pub conv: Option<Conversion>,
    /// The source expression (provenance).
    pub src: &'a Expr,
}

/// One local or parameter declaration retained for M3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalDecl {
    /// The declaring scope.
    pub scope: ScopeId,
    /// The declared name.
    pub name: Box<str>,
    /// The symbol identity.
    pub sym: SymId,
    /// Whether the declaration is a parameter.
    pub is_param: bool,
}

/// One recorded lexical scope.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScopeRecord {
    /// The enclosing scope, if any.
    pub parent: Option<ScopeId>,
    /// The function the scope belongs to (`None`: the global scope).
    pub fun: Option<usize>,
}

/// A constant-position expression M2 could not fold: a const-eval
/// obligation for M3, identified by its source expression.
#[derive(Debug, Clone)]
pub enum Deferred<'a> {
    /// An array dimension that does not fold (the dimension stays
    /// unspecified until M3 resolves it).
    ArrayDim {
        /// The array type whose dimension is unresolved.
        ty: TypeId,
        /// The dimension expression.
        expr: &'a Expr,
    },
    /// A `$$=` member offset that does not fold (the class layout is
    /// deferred, not published as concrete).
    MemberOffset {
        /// The class being laid out.
        class: ClassId,
        /// The name of the member the offset governs (empty when the
        /// offset precedes no named member).
        member: Box<str>,
        /// The offset expression.
        expr: &'a Expr,
    },
    /// A switch whose case labels do not all fold (range and duplicate
    /// analysis deferred for the whole switch).
    SwitchCases {
        /// The switch's source span.
        span: Span,
        /// The unresolved case-label expressions.
        exprs: Vec<&'a Expr>,
    },
    /// A global initializer that is not a folded constant.
    GlobalInit {
        /// The global's index in the analysis global table.
        global: usize,
        /// The initializer expression.
        expr: &'a Expr,
    },
    /// A default argument that is not a folded constant.
    ParamDefault {
        /// The function's index in the analysis function table.
        fun: usize,
        /// The parameter index.
        param: usize,
        /// The default expression.
        expr: &'a Expr,
    },
}

/// The resolution state of an array dimension.
#[derive(Clone, Copy, PartialEq)]
pub enum DimState<'a> {
    /// A known constant dimension.
    Known(u64),
    /// A genuinely unspecified dimension (`[]`).
    Unspecified,
    /// An explicit dimension awaiting const-eval (M3).
    Deferred(&'a ast::Expr),
}

impl core::fmt::Debug for DimState<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Known(n) => write!(f, "Known({n})"),
            Self::Unspecified => write!(f, "Unspecified"),
            Self::Deferred(_) => write!(f, "Deferred(<expr>)"),
        }
    }
}

/// The layout state of a class/union record: downstream consumers must
/// distinguish a published layout from a deferred or erroneous one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassLayoutState {
    /// The layout is complete and published.
    Complete,
    /// The layout waits on unresolved constant inputs (deferred
    /// obligations); the published numbers are not final.
    Deferred,
    /// The layout failed (recursion or overflow; diagnosed).
    Erroneous,
}

/// The size state of any type: the propagating answer to "how many
/// bytes is this?" that never exposes a provisional number.
///
/// Deferred inputs anywhere in the type's structure (a deferred array
/// dimension, a deferred or erroneous class member, an `extern class`
/// forward declaration) make the whole type [`Deferred`](Self::Deferred)
/// or [`Erroneous`](Self::Erroneous); pointers break the dependency
/// (a pointer to anything is 8 bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeState {
    /// A concrete size in bytes.
    Known(i64),
    /// The size waits on unresolved constant inputs (M3 obligations);
    /// this includes by-value containment in a deferred or `extern`
    /// class.
    Deferred,
    /// The size is genuinely unspecified (`[]` without a dimension,
    /// the `Error` fallback).
    Unspecified,
    /// The size is invalid (an erroneous class layout).
    Erroneous,
}
