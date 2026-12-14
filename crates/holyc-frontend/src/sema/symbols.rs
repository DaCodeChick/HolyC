// SPDX-License-Identifier: AGPL-3.0-only
//! Symbols, linkage, and lexical scopes.
//!
//! The reference resolves names through chained hash tables; the
//! *observable* semantics are: one namespace, lexical block scoping with
//! inner shadowing, and declaration-order sensitivity (a name resolves
//! only after it is declared). This module models exactly that: a scope
//! chain over per-scope name maps, backed by a flat symbol arena.
//!
//! # Linkage
//!
//! [`Linkage`] records the declaration form (`static`, `public`,
//! `extern`, `import`, `_extern`, `_import`, `_intern`) and the system
//! symbol name the `_`-family binds to. The extern/import model is
//! first-class from M2 (architecture §13.2): the JIT resolver hook and
//! AOT relocations consume the [`super::Analysis::externs`] table built
//! from these records.
//!
//! # Built-ins
//!
//! Compiler-provided symbols live in a built-in layer below the unit's
//! scopes: the five documented float constants (`pi`, `log2_10`,
//! `log2_e`, `log10_2`, `loge_2`) and the `_intern`-bound intrinsic
//! family (`ToBool`, `ToF64`, `ToI64`, `Carry`, `GetRBP`, `GetRFlags`,
//! `SetRFlags`). A unit declaration shadows a built-in of the same name.

use std::collections::HashMap;

use crate::diag::Span;
use crate::sema::ty::{ClassId, TypeId};

/// A symbol identity in the analysis arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SymId(pub(crate) u32);

/// Where a declared symbol's definition lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Linkage {
    /// Plain unit-local definition (function body or global variable).
    Defined,
    /// `static` declaration.
    Static,
    /// `public` declaration (exported in AOT mode).
    Public,
    /// `extern` — bound to an existing symbol of the same name or left
    /// as a forward reference for the embedder to resolve.
    Extern,
    /// `import` — bound at load time; not needed in JIT mode.
    Import,
    /// `_extern SYM` — bound to a differently named existing symbol.
    UnderscoreExtern,
    /// `_import SYM` — differently named symbol bound at load time.
    UnderscoreImport,
    /// `_intern OPCODE` — bound to a compiler built-in operation.
    Intern,
}

/// A compiler-provided intrinsic function (the documented `_intern`
/// family). These are target-independent *declarations*; the flag
/// family's lowering is architecture-specific and lands with codegen —
/// sema records the intrinsic identity and its flag dependence, never an
/// instruction-set assumption.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Intrinsic {
    /// `ToBool(I64) -> Bool` — integer to boolean conversion.
    ToBool,
    /// `ToF64(I64) -> F64` — integer to float conversion.
    ToF64,
    /// `ToI64(F64) -> I64` — float to integer conversion (truncates).
    ToI64,
    /// `Carry() -> I64` — the arithmetic carry-out of the preceding
    /// operation (flag-dependent: backend-only lowering).
    Carry,
    /// `GetRBP() -> U8 *` — the frame-pointer value.
    GetRBP,
    /// `GetRFlags() -> I64` — the machine condition codes (flag-dependent).
    GetRFlags,
    /// `SetRFlags(I64)` — set the machine condition codes (flag-dependent).
    SetRFlags,
}

impl Intrinsic {
    /// Whether this intrinsic observes physical machine flag state (as
    /// opposed to a pure function of operand values). Flag-dependent
    /// intrinsics lower through architecture-specific mechanisms only
    /// (`holyc-mir` carry-layer rules; `docs/01-architecture.md` §7.5).
    #[must_use]
    pub const fn is_flag_dependent(self) -> bool {
        matches!(self, Self::Carry | Self::GetRFlags | Self::SetRFlags)
    }

    /// The source spelling of this intrinsic.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ToBool => "ToBool",
            Self::ToF64 => "ToF64",
            Self::ToI64 => "ToI64",
            Self::Carry => "Carry",
            Self::GetRBP => "GetRBP",
            Self::GetRFlags => "GetRFlags",
            Self::SetRFlags => "SetRFlags",
        }
    }
}

/// What a symbol denotes.
#[derive(Debug, Clone)]
pub enum Symbol {
    /// A variable (global, local, parameter, or variadic `argc`/`argv`).
    Var(VarSymbol),
    /// A function (declaration or definition); index into the analysis
    /// function table.
    Fun(usize),
    /// A class or union type.
    Class(ClassId),
    /// A compiler-provided float constant (F64 bit pattern reinterpreted
    /// as the stored value).
    FloatConst {
        /// The F64 value.
        value: f64,
    },
    /// A compiler-provided intrinsic function.
    Intrinsic(Intrinsic),
}

/// A variable symbol.
#[derive(Debug, Clone)]
pub struct VarSymbol {
    /// Declared type.
    pub ty: TypeId,
    /// Linkage form.
    pub linkage: Linkage,
    /// Declaration span.
    pub span: Span,
    /// Whether this is a function parameter (parameters never trigger
    /// the unused-local warning).
    pub is_param: bool,
    /// `static` local/global marker.
    pub static_: bool,
    /// Set by a `no_warn` statement in scope (suppresses the
    /// unused-local warning; errors are never suppressible).
    pub no_warn: bool,
    /// Set when the variable is referenced by any expression.
    pub used: bool,
}

/// One entry of the analysis's unresolved-external table: a symbol the
/// unit references but does not define. The JIT resolver hook (M3) and
/// AOT relocations (M5) consume this; sema never invents definitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternRef {
    /// The symbol name as written.
    pub name: Box<str>,
    /// Where the reference occurs.
    pub span: Span,
    /// The differently named system symbol for the `_`-family binds, if any.
    pub system_name: Option<Box<str>>,
    /// The binding form used for the reference.
    pub linkage: Linkage,
}

/// A lexical scope: one frame of the scope chain.
///
/// Names map to symbol ids; re-declaring a name in the *same* scope is
/// the redefinition check's business (the analyzer consults
/// [`Self::lookup_in_self`] before inserting). Inner scopes shadow outer
/// ones by construction (lookup walks outward and stops at the first
/// hit). Scopes live in an analyzer-owned stack; `parent` is the index
/// of the enclosing scope in that stack.
#[derive(Debug, Default)]
pub struct Scope {
    parent: Option<usize>,
    map: HashMap<Box<str>, SymId>,
}

impl Scope {
    /// Creates a root scope (no parent).
    #[must_use]
    pub fn root() -> Self {
        Self::default()
    }

    /// Creates a child of the scope at stack index `parent`.
    #[must_use]
    pub fn child(parent: usize) -> Self {
        Self {
            parent: Some(parent),
            map: HashMap::new(),
        }
    }

    /// Looks a name up in this scope only.
    #[must_use]
    pub fn lookup_in_self(&self, name: &str) -> Option<SymId> {
        self.map.get(name).copied()
    }

    /// Iterates the scope's own bindings (name, symbol id), in
    /// unspecified order.
    pub fn iter(&self) -> impl Iterator<Item = (&Box<str>, &SymId)> {
        self.map.iter()
    }

    /// Looks a name up through the scope chain, walking `parent` links
    /// in the analyzer's scope stack.
    pub fn lookup(&self, scopes: &[Scope], name: &str) -> Option<SymId> {
        let mut cur = self;
        loop {
            if let Some(id) = cur.map.get(name) {
                return Some(*id);
            }
            cur = &scopes[cur.parent?];
        }
    }

    /// Binds a name in this scope. Returns the shadowed id, if any.
    pub fn bind(&mut self, name: Box<str>, id: SymId) -> Option<SymId> {
        self.map.insert(name, id)
    }
}
