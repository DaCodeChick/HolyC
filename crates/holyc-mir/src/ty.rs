// SPDX-License-Identifier: AGPL-3.0-only
//! MIR types: a small target-neutral type lattice over the semantic types.
//!
//! # Design
//!
//! MIR types exist to drive *codegen*, never to re-check the language
//! (HolyC does not type-check — architecture F4). The lattice is the
//! closed set the value model needs (`docs/01` §5.5):
//!
//! - [`MirType::Void`] — the no-value family (`U0` and friends);
//! - [`MirType::Int`] — integer storage of a declared width and
//!   signedness. *Evaluation* is 64-bit: every arithmetic operand and
//!   result is a 64-bit word (or [`MirType::F64`]/a pointer); narrow
//!   integer types appear only in storage position (loads extend,
//!   stores truncate, casts convert);
//! - [`MirType::F64`] — the single float type (F6; no F32 exists);
//! - [`MirType::Ptr`] — a pointer to a pointee type; pointer arithmetic
//!   scales by the pointee's element size;
//! - [`MirType::Array`] — a sized aggregate (element type × count);
//! - [`MirType::Struct`] — a class/union with a *published* packed
//!   layout ([`StructLayout`]); the layout table lives in the [`TypeCtx`];
//! - [`MirType::FunPtr`] — a function pointer (an opaque 8-byte word).
//!
//! # Target neutrality
//!
//! No MIR type hardcodes pointer width, endianness, or ISA facts. The
//! language's documented LP64-LE assumption (architecture F16) means
//! pointers and words are 64-bit in *codegen*; MIR states pointer
//! arithmetic in element counts and leaves the byte widths to the
//! target layer (`holyc-codegen::target`).
//!
//! # Conversion from semantic types
//!
//! [`from_semantic`] maps a semantic [holyc_frontend::sema::TypeDef]
//! into the lattice. The mapping is total and permissive (the semantic
//! `Error` fallback maps to [`MirType::Void`] — those expressions were
//! diagnosed upstream and carry no value semantics downstream).

use std::collections::HashMap;

use holyc_frontend::sema::{BuiltinType, Signedness, TypeDef, TypeId, TypeStore};

/// An interned MIR type identity.
///
/// Two [`TyId`]s are equal iff they denote the same interned type;
/// comparison and hashing are O(1) and never recurse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TyId(pub(crate) u32);

impl TyId {
    /// The mint-order index of this type identity (inspection output).
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// A class/union layout identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StructId(pub(crate) u32);

impl StructId {
    /// The mint-order index of this layout identity (inspection output).
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// One field of a published class/union layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldLayout {
    /// Field name (empty for anonymous slots — none exist in M3).
    pub name: Box<str>,
    /// Byte offset from the instance base. Negative offsets are legal:
    /// a `$$=` offset before the class base places members before it
    /// (HC-TYP-18); addressing is base-plus-offset arithmetic.
    pub offset: i64,
    /// The field's type.
    pub ty: TyId,
}

/// A published packed class/union layout.
///
/// MIR layouts are translated from *published* semantic layouts only:
/// a deferred or erroneous class layout never reaches executable
/// lowering (the const-eval pass resolves or rejects it first —
/// `docs/01` §5.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructLayout {
    /// The class/union name (empty for anonymous records).
    pub name: Box<str>,
    /// Total packed size in bytes (the semantic engine's published
    /// number, negative-offset regions included per its rule).
    pub size: i64,
    /// Fields in declaration order (anonymous nested unions flattened,
    /// as the semantic pass publishes them).
    pub fields: Vec<FieldLayout>,
}

impl StructLayout {
    /// The element size in bytes (a layout is always ≥ 0; a zero-size
    /// record is representable — `class E {};`).
    #[must_use]
    pub const fn size(&self) -> i64 {
        self.size
    }
}

/// A MIR type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirType {
    /// The no-value family (`U0`): no bits, no operations.
    Void,
    /// An integer of the declared storage width (1..=64 bits) and
    /// signedness. Arithmetic sees the 64-bit word form; the declared
    /// width governs stores (truncate) and loads (extend).
    Int {
        /// Storage width in bits.
        bits: u16,
        /// Signed interpretation (drives load extension and shift /
        /// division / comparison signedness).
        signed: bool,
    },
    /// The single float type.
    F64,
    /// A pointer to a pointee type (arithmetic scales by the pointee's
    /// element size).
    Ptr(TyId),
    /// A sized array aggregate.
    Array {
        /// Element type.
        elem: TyId,
        /// Element count.
        count: u64,
    },
    /// A class/union with a published packed layout.
    Struct(StructId),
    /// A function pointer (an opaque word; calls through it are
    /// indirect).
    FunPtr,
}

impl MirType {
    /// The signedness of the 64-bit *word* form of this type — the
    /// signedness that drives shifts, division, and comparisons when a
    /// value of this type participates in arithmetic. Pointers follow
    /// the documented `RT_PTR == RT_I64` rule (signed).
    #[must_use]
    pub const fn word_signed(&self) -> Option<bool> {
        match self {
            Self::Int { signed, .. } => Some(*signed),
            Self::Ptr(_) => Some(true),
            Self::FunPtr => Some(true),
            Self::F64 | Self::Void | Self::Struct(_) | Self::Array { .. } => None,
        }
    }

    /// Whether this type is a 64-bit evaluation word (integer word,
    /// pointer, or float) — the operand domain of arithmetic. Small
    /// class values (≤ 8 bytes) ride the same 64-bit word across the ABI,
    /// but they are not arithmetic operands: they only move (copy,
    /// store, load, call boundaries), so they are excluded here.
    #[must_use]
    pub fn is_word(&self) -> bool {
        match self {
            Self::F64 | Self::Ptr(_) | Self::FunPtr => true,
            Self::Int { bits, .. } => *bits == 64,
            Self::Void | Self::Struct(_) | Self::Array { .. } => false,
        }
    }
}

/// The interned MIR type store.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TypeCtx {
    types: Vec<MirType>,
    intern: HashMap<MirType, TyId>,
    structs: Vec<StructLayout>,
    struct_index: HashMap<Box<str>, StructId>,
}

impl TypeCtx {
    /// Creates an empty context.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Interns a type, returning the existing identity for duplicates.
    pub fn intern(&mut self, ty: MirType) -> TyId {
        if let Some(&id) = self.intern.get(&ty) {
            return id;
        }
        let id = TyId(self.types.len() as u32);
        self.types.push(ty.clone());
        self.intern.insert(ty, id);
        id
    }

    /// The definition behind a type identity.
    ///
    /// # Panics
    ///
    /// Panics if `id` did not come from this context (internal
    /// invariant: every identity originates here).
    #[must_use]
    pub fn get(&self, id: TyId) -> &MirType {
        &self.types[id.0 as usize]
    }

    /// The definition behind a type identity, or `None` when the
    /// identity is not in this context's table (a dangling identity —
    /// the checked counterpart of [`TypeCtx::get`], for consumers that
    /// must stay total over external input such as the verifier).
    #[must_use]
    pub fn try_get(&self, id: TyId) -> Option<&MirType> {
        self.types.get(id.0 as usize)
    }

    /// Registers a published struct layout, returning its identity.
    pub fn add_struct(&mut self, layout: StructLayout) -> StructId {
        let id = StructId(self.structs.len() as u32);
        if !layout.name.is_empty() {
            self.struct_index.insert(layout.name.clone(), id);
        }
        self.structs.push(layout);
        id
    }

    /// A published struct layout by identity.
    ///
    /// # Panics
    ///
    /// Panics if `id` did not come from this context.
    #[must_use]
    pub fn layout(&self, id: StructId) -> &StructLayout {
        &self.structs[id.0 as usize]
    }

    /// A published struct layout by name.
    #[must_use]
    pub fn layout_by_name(&self, name: &str) -> Option<&StructLayout> {
        let id = self.struct_index.get(name)?;
        Some(&self.structs[id.0 as usize])
    }

    /// All published layouts (deterministic inspection output).
    #[must_use]
    pub fn layouts(&self) -> &[StructLayout] {
        &self.structs
    }

    /// The element size in bytes of a pointee type, for pointer
    /// arithmetic scaling. `Void` and unsized shapes scale as 1 byte
    /// (the byte-pointer convention).
    #[must_use]
    pub fn elem_size(&self, elem: TyId) -> i64 {
        self.size_of(elem).unwrap_or(1)
    }

    /// The size in bytes of a type, or `None` when it has no size
    /// (`Void`, arrays of unknown count do not exist here — array
    /// counts are always known in MIR).
    #[must_use]
    pub fn size_of(&self, id: TyId) -> Option<i64> {
        match self.get(id) {
            MirType::Void => Some(0),
            MirType::Int { bits, .. } => Some(i64::from(*bits) / 8),
            MirType::F64 => Some(8),
            MirType::Ptr(_) | MirType::FunPtr => Some(8),
            MirType::Array { elem, count } => Some(
                self.size_of(*elem)?
                    .checked_mul(i64::try_from(*count).ok()?)?,
            ),
            MirType::Struct(sid) => Some(self.layout(*sid).size),
        }
    }

    /// A human-readable rendering (inspection output and diagnostics).
    #[must_use]
    pub fn render(&self, id: TyId) -> String {
        match self.get(id) {
            MirType::Void => "void".to_string(),
            MirType::Int { bits, signed } => {
                format!("{}{bits}", if *signed { "i" } else { "u" })
            }
            MirType::F64 => "f64".to_string(),
            MirType::Ptr(p) => format!("{}*", self.render(*p)),
            MirType::Array { elem, count } => {
                format!("{}[{count}]", self.render(*elem))
            }
            MirType::Struct(sid) => self.layout(*sid).name.to_string(),
            MirType::FunPtr => "funptr".to_string(),
        }
    }
}

/// Maps one semantic built-in type into the MIR lattice.
fn builtin_to_mir(bt: &BuiltinType) -> MirType {
    match bt.signedness {
        Signedness::NoValue => MirType::Void,
        Signedness::Float => MirType::F64,
        Signedness::Signed | Signedness::Unsigned => MirType::Int {
            bits: u16::try_from(bt.size * 8).unwrap_or(64),
            signed: bt.signedness == Signedness::Signed,
        },
    }
}

/// Maps a semantic type into the MIR lattice.
///
/// # Errors
///
/// [`LowerTypeError::Deferred`] when the semantic type carries an
/// unresolved input (a deferred array dimension or a class layout that
/// is not published) — executable lowering never sees an incomplete
/// layout; [`LowerTypeError::Unspecified`] for a genuinely unspecified
/// `[]`; [`LowerTypeError::Error`] for the semantic `Error` fallback
/// (already diagnosed upstream — lowering reports it as unsupported
/// rather than fabricating semantics).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LowerTypeError {
    /// The type awaits const-eval resolution (deferred dimension or
    /// unpublished class layout).
    Deferred(String),
    /// The type has a genuinely unspecified shape (`[]`).
    Unspecified(String),
    /// The semantic `Error` fallback (diagnosed upstream).
    Error(String),
}

impl LowerTypeError {
    /// The human-readable description (diagnostics).
    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Self::Deferred(_) => "type layout awaits constant evaluation",
            Self::Unspecified(_) => "type has no specified size",
            Self::Error(_) => "type could not be resolved",
        }
    }
}

/// Translates one semantic type into the MIR lattice, registering any
/// class layouts it encounters.
///
/// Class layouts are translated from *published* semantic layouts;
/// deferred/erroneous layouts and deferred dimensions surface as
/// [`LowerTypeError`], never as fabricated numbers.
pub fn from_semantic(
    ctx: &mut TypeCtx,
    store: &TypeStore,
    ty: TypeId,
) -> Result<TyId, LowerTypeError> {
    let def = store.get(ty);
    let mir = match def {
        TypeDef::Builtin(i) => {
            let bt = &holyc_frontend::sema::BUILTIN_TYPES[*i as usize];
            builtin_to_mir(bt)
        }
        TypeDef::Ptr(p) => MirType::Ptr(from_semantic(ctx, store, *p)?),
        TypeDef::Array {
            elem,
            dim,
            deferred,
        } => {
            let elem = from_semantic(ctx, store, *elem)?;
            match dim {
                Some(n) if *n >= 0 => MirType::Array {
                    elem,
                    count: u64::try_from(*n).unwrap_or(0),
                },
                _ if deferred.is_some() => {
                    return Err(LowerTypeError::Deferred(store.render(ty)));
                }
                _ => return Err(LowerTypeError::Unspecified(store.render(ty))),
            }
        }
        TypeDef::Class(cid) => {
            let info = store
                .class(*cid)
                .ok_or_else(|| LowerTypeError::Error(store.render(ty)))?;
            if !info.is_publishable() {
                return Err(LowerTypeError::Deferred(store.render(ty)));
            }
            let mut fields = Vec::with_capacity(info.members.len());
            for (i, m) in info.members.iter().enumerate() {
                let fty = from_semantic(ctx, store, m.ty)?;
                // Offsets and size are read through the publish-gated
                // accessors: a deferred layout never leaks a provisional
                // number (the gate also rejects the class above, so the
                // unwrap is the invariant made explicit).
                let offset = info
                    .member_offset_idx(i)
                    .ok_or_else(|| LowerTypeError::Deferred(store.render(ty)))?;
                fields.push(FieldLayout {
                    name: m.name.clone(),
                    offset,
                    ty: fty,
                });
            }
            // Layouts intern structurally: an identical published
            // layout (same name, size, fields) shares one identity.
            let layout = StructLayout {
                name: info.name.clone(),
                size: info
                    .published_size()
                    .ok_or_else(|| LowerTypeError::Deferred(store.render(ty)))?,
                fields,
            };
            ctx.intern_struct(layout)
        }
        TypeDef::FunPtr { .. } => MirType::FunPtr,
        TypeDef::Error => return Err(LowerTypeError::Error(store.render(ty))),
    };
    Ok(ctx.intern(mir))
}

impl TypeCtx {
    /// Registers a layout with structural deduplication (identical
    /// layouts — name, size, fields — share one identity).
    fn intern_struct(&mut self, layout: StructLayout) -> MirType {
        if let Some(i) = self.structs.iter().position(|l| *l == layout) {
            return MirType::Struct(StructId(i as u32));
        }
        let id = self.add_struct(layout);
        MirType::Struct(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interning_is_identity_stable() {
        let mut ctx = TypeCtx::new();
        let a = ctx.intern(MirType::Int {
            bits: 64,
            signed: true,
        });
        let b = ctx.intern(MirType::Int {
            bits: 64,
            signed: true,
        });
        assert_eq!(a, b);
        let p = ctx.intern(MirType::Ptr(a));
        assert_eq!(ctx.size_of(p), Some(8));
        assert_eq!(ctx.render(p), "i64*");
    }

    #[test]
    fn sizes_follow_the_word_model() {
        let mut ctx = TypeCtx::new();
        let void = ctx.intern(MirType::Void);
        assert_eq!(ctx.size_of(void), Some(0));
        let u8m = ctx.intern(MirType::Int {
            bits: 8,
            signed: false,
        });
        assert_eq!(ctx.size_of(u8m), Some(1));
        let f64m = ctx.intern(MirType::F64);
        assert_eq!(ctx.size_of(f64m), Some(8));
        let u8t = ctx.intern(MirType::Int {
            bits: 8,
            signed: false,
        });
        let arr = ctx.intern(MirType::Array {
            elem: u8t,
            count: 10,
        });
        assert_eq!(ctx.size_of(arr), Some(10));
    }
}
