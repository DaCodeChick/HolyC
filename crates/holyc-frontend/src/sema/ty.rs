// SPDX-License-Identifier: AGPL-3.0-only
//! The semantic type system.
//!
//! Types are interned in a [`TypeStore`]: every semantic type is a small
//! [`TypeId`] handle into the store, so types compare by identity, hash
//! cheaply, and never recurse during comparison. The store also owns the
//! class/union table (names, layouts, members).
//!
//! # Design notes
//!
//! - The built-in scalar set is exactly the seventeen language type
//!   names. The plain `I16`/`U16`/`I32`/`U32`/`I64`/`U64` spellings are
//!   **not** language built-ins: they are sub-integer unions declared by
//!   embedder headers, an embedder concern. A unit that wants them
//!   declares the union itself (`I64i union I64 { ... }` — the front-type
//!   retype form, recorded on [`crate::parser::ast::ClassDecl::pre_type`]).
//! - Pointers are a chain of [`TypeDef::Ptr`]; the star count of a
//!   declarator becomes that many links. Pointer value semantics follow
//!   the `RT_PTR == RT_I64` runtime rule (signed, 8 bytes).
//! - [`TypeDef::Error`] is the permissive fallback for unresolved type
//!   names: analysis continues (HolyC does not type-check) and the
//!   diagnostic — not the type — records the problem.
//! - Aggregates carry what the layout engine computed (element sizes,
//!   class ids); the packed-layout algorithm lives in
//!   [`super::check`]'s class-registration pass.

use std::collections::HashMap;

use crate::parser::ast::ClassKind;

/// An interned type identity.
///
/// Two [`TypeId`]s are equal iff they denote the same interned type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TypeId(u32);

/// The uninitialized sentinel: an id no store can hand out (interning
/// counts from zero; the sentinel is unreachable in practice and traps
/// any accidental use through a store bounds-check).
impl Default for TypeId {
    fn default() -> Self {
        Self(u32::MAX)
    }
}

/// A class/union identity into the [`TypeStore`]'s class table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClassId(pub(crate) u32);

/// Signedness of a built-in scalar type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Signedness {
    /// Zero-size no-value family (`U0`, `I0`, `U0i`, `I0i`): no arithmetic
    /// signedness applies.
    NoValue,
    /// Signed integer.
    Signed,
    /// Unsigned integer.
    Unsigned,
    /// The single float type (`F64`, `F64i`).
    Float,
}

/// One built-in scalar type: name, width, and signedness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BuiltinType {
    /// The exact source spelling (case-sensitive).
    pub name: &'static str,
    /// Width in bytes.
    pub size: u32,
    /// Signedness class.
    pub signedness: Signedness,
}

/// The seventeen language built-in type names, in their canonical
/// declaration order (HC-TYP-01).
pub const BUILTIN_TYPES: &[BuiltinType] = &[
    BuiltinType {
        name: "I0i",
        size: 0,
        signedness: Signedness::NoValue,
    },
    BuiltinType {
        name: "I0",
        size: 0,
        signedness: Signedness::NoValue,
    },
    BuiltinType {
        name: "U0i",
        size: 0,
        signedness: Signedness::NoValue,
    },
    BuiltinType {
        name: "U0",
        size: 0,
        signedness: Signedness::NoValue,
    },
    BuiltinType {
        name: "I8i",
        size: 1,
        signedness: Signedness::Signed,
    },
    BuiltinType {
        name: "I8",
        size: 1,
        signedness: Signedness::Signed,
    },
    BuiltinType {
        name: "Bool",
        size: 1,
        signedness: Signedness::Signed,
    },
    BuiltinType {
        name: "U8i",
        size: 1,
        signedness: Signedness::Unsigned,
    },
    BuiltinType {
        name: "U8",
        size: 1,
        signedness: Signedness::Unsigned,
    },
    BuiltinType {
        name: "I16i",
        size: 2,
        signedness: Signedness::Signed,
    },
    BuiltinType {
        name: "U16i",
        size: 2,
        signedness: Signedness::Unsigned,
    },
    BuiltinType {
        name: "I32i",
        size: 4,
        signedness: Signedness::Signed,
    },
    BuiltinType {
        name: "U32i",
        size: 4,
        signedness: Signedness::Unsigned,
    },
    BuiltinType {
        name: "I64i",
        size: 8,
        signedness: Signedness::Signed,
    },
    BuiltinType {
        name: "U64i",
        size: 8,
        signedness: Signedness::Unsigned,
    },
    BuiltinType {
        name: "F64i",
        size: 8,
        signedness: Signedness::Float,
    },
    BuiltinType {
        name: "F64",
        size: 8,
        signedness: Signedness::Float,
    },
];

/// Looks up a built-in type by exact source spelling.
#[must_use]
pub fn builtin_type(name: &str) -> Option<&'static BuiltinType> {
    BUILTIN_TYPES.iter().find(|t| t.name == name)
}

/// The width of a pointer in bytes (the `RT_PTR == RT_I64` rule).
pub const PTR_SIZE: i64 = 8;

/// One parameter of a function type: the parameter type plus its
/// default-argument affordances (defaults are part of HolyC's call
/// semantics, unlike C, so the function *type* carries them).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ParamType {
    /// Parameter type.
    pub ty: TypeId,
    /// The parameter carries a default argument.
    pub has_default: bool,
    /// The default is the `lastclass` keyword.
    pub default_is_lastclass: bool,
}

/// An identity for a deferred constant dimension: distinguishes one
/// unresolved `[expr]` declaration from another (and from a genuine
/// `[]`) on the interned array type, so the type itself carries its
/// dimension state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeferredId(pub(crate) u32);

impl DeferredId {
    /// The identity of the `i`-th deferred dimension the store minted.
    #[must_use]
    pub const fn from_index(i: u32) -> Self {
        Self(i)
    }

    /// The mint-order index of this identity.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// An interned type definition.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TypeDef {
    /// A built-in scalar (index into [`BUILTIN_TYPES`]).
    Builtin(u32),
    /// A pointer to another type.
    Ptr(TypeId),
    /// An array: element type and element count. `dim: None` with no
    /// `deferred` id is the unspecified `[]` form; `deferred: Some(_)`
    /// marks an explicit dimension awaiting const-eval (M3) — the
    /// identity keeps such declarations distinct on the interned type.
    Array {
        /// Element type.
        elem: TypeId,
        /// Element count, if known.
        dim: Option<i64>,
        /// The deferred-dimension identity, for explicit-but-unresolved
        /// dimensions.
        deferred: Option<DeferredId>,
    },
    /// A class or union (layout in the store's class table).
    Class(ClassId),
    /// A function pointer: return type, extra stars on the pointer,
    /// parameter types, variadic marker.
    FunPtr {
        /// Return type.
        ret: TypeId,
        /// Pointer depth beyond the first level.
        stars: u8,
        /// Parameters in declaration order.
        params: Vec<ParamType>,
        /// `...` variadic terminator.
        variadic: bool,
    },
    /// The permissive fallback for unresolved or erroneous types: analysis
    /// continues; diagnostics record the problem.
    Error,
}

/// One resolved class member.
#[derive(Debug, Clone, PartialEq)]
pub struct MemberInfo {
    /// Member name.
    pub name: Box<str>,
    /// Member type (includes the declarator's stars).
    pub ty: TypeId,
    /// Byte offset within the class (can be negative under `$$=`).
    ///
    /// Crate-internal: a member offset is a concrete fact only when the
    /// owning class's layout is published. Reading it straight off the
    /// record would expose a provisional number of a deferred layout as
    /// if it were resolved — consumers go through
    /// [`ClassInfo::member_offset`], which propagates the layout state.
    pub(crate) offset: i64,
    /// Total element count for array members (`None`: scalar,
    /// unspecified, or deferred).
    pub dim: Option<i64>,
    /// Total member size including array dimensions — concrete **only**
    /// when the member's size is a published fact. `None`: the size is
    /// unknown (a deferred constant input or an erroneous layout);
    /// provisional numbers are never stored here.
    pub size: Option<i64>,
    /// Reflective metadata clauses (`format "..."`, `data expr`).
    pub meta: Vec<crate::parser::ast::MemberMeta>,
}

/// A resolved class or union: packed layout, members, and provenance.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassInfo {
    /// Class name.
    pub name: Box<str>,
    /// `class` or `union`.
    pub kind: ClassKind,
    /// The single base class, if any (its members and size are inherited:
    /// the derived layout starts after the base).
    pub base: Option<ClassId>,
    /// The front-type name recorded from `Ty union Name { ... }`
    /// (`I64i union I64`), retained as type-name metadata for `lastclass`
    /// defaults and deferred reflection (architecture §13.6).
    pub pre_type_name: Option<Box<str>>,
    /// Total packed size in bytes (after the final negative-offset
    /// adjustment). Meaningful **only** for a publishable layout (see
    /// [`ClassInfo::published_size`]); provisional numbers of deferred
    /// layouts are internal state, never a published fact.
    pub(crate) size: i64,
    /// Members in declaration order (anonymous nested unions are
    /// flattened; their members share the enclosing union base).
    pub members: Vec<MemberInfo>,
    /// Name → member index.
    pub(crate) member_index: HashMap<Box<str>, usize>,
    /// `extern class Name;` forward declaration: the layout is unknown
    /// (size 0, no members) until a definition lands.
    pub is_extern: bool,
    /// Set when layout failed (recursion or overflow): the class record
    /// exists so diagnostics are emitted once, but the layout is invalid.
    pub layout_failed: bool,
    /// Set when a `$$=` offset did not fold: the layout has unresolved
    /// const-eval inputs (M3) and its published numbers are not final.
    pub layout_deferred: bool,
}

impl ClassInfo {
    /// Looks up a member by name.
    #[must_use]
    pub fn member(&self, name: &str) -> Option<&MemberInfo> {
        self.member_index.get(name).map(|&i| &self.members[i])
    }

    /// Whether this class's layout is published: complete, with no
    /// failed or deferred inputs and not an `extern class` forward
    /// declaration.
    #[must_use]
    pub const fn is_publishable(&self) -> bool {
        !self.layout_failed && !self.layout_deferred && !self.is_extern
    }

    /// The published size in bytes — `Some` only for a publishable
    /// layout ([`ClassInfo::is_publishable`]). Deferred and erroneous
    /// layouts never expose a size.
    #[must_use]
    pub const fn published_size(&self) -> Option<i64> {
        if self.is_publishable() {
            Some(self.size)
        } else {
            None
        }
    }

    /// The published byte offset of a member — `Some` only when the
    /// class's layout is published (the same gating as
    /// [`ClassInfo::published_size`]). A deferred layout's provisional
    /// offsets are never readable as concrete values.
    #[must_use]
    pub fn member_offset(&self, name: &str) -> Option<i64> {
        if !self.is_publishable() {
            return None;
        }
        self.member(name).map(|m| m.offset)
    }

    /// The published byte offset of the member at position `idx` in
    /// declaration order — the index-addressed twin of
    /// [`ClassInfo::member_offset`] with identical gating (layout
    /// consumers walk members by index).
    #[must_use]
    pub fn member_offset_idx(&self, idx: usize) -> Option<i64> {
        if !self.is_publishable() {
            return None;
        }
        self.members.get(idx).map(|m| m.offset)
    }
}

/// The interned type store: types and classes live here.
#[derive(Debug, Clone, Default)]
pub struct TypeStore {
    types: Vec<TypeDef>,
    intern: HashMap<TypeDef, TypeId>,
    classes: Vec<ClassInfo>,
    class_index: HashMap<Box<str>, ClassId>,
    /// The interned `TypeDef::Class` identity for each class (parallel
    /// to `classes`), so class-name queries never mutate the store.
    class_types: Vec<TypeId>,
    /// Classes whose layout is currently being computed (recursion guard).
    in_progress: Vec<ClassId>,
    /// Deferred-dimension identities minted so far.
    deferred_dims: u32,
}

impl TypeStore {
    /// Creates an empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Mints a fresh deferred-dimension identity (one per explicit
    /// but unresolved array dimension).
    pub fn mint_deferred_dim(&mut self) -> DeferredId {
        let id = DeferredId(self.deferred_dims);
        self.deferred_dims += 1;
        id
    }

    /// Publishes a resolved dimension on a deferred array type, in
    /// place: the element count becomes concrete and the deferred
    /// identity clears, so [`TypeStore::size_of`] and the size-state
    /// queries start reporting the resolved size. The type identity is
    /// unchanged (consumers holding the [`TypeId`] see the resolution).
    pub(crate) fn set_array_dim(&mut self, id: TypeId, dim: i64) {
        if let TypeDef::Array {
            dim: d, deferred, ..
        } = &mut self.types[id.0 as usize]
        {
            *d = Some(dim);
            *deferred = None;
        }
    }

    /// Interns a type definition, returning the existing id for duplicates.
    pub fn intern(&mut self, def: TypeDef) -> TypeId {
        if let Some(&id) = self.intern.get(&def) {
            return id;
        }
        let id = TypeId(self.types.len() as u32);
        self.types.push(def.clone());
        self.intern.insert(def, id);
        id
    }

    /// The definition behind a type id.
    ///
    /// # Panics
    ///
    /// Panics if `id` did not come from this store (an internal
    /// invariant: all ids originate here).
    #[must_use]
    pub fn get(&self, id: TypeId) -> &TypeDef {
        &self.types[id.0 as usize]
    }

    /// The size of a type in bytes, or `None` when the size is not a
    /// published fact: classes with deferred/erroneous layouts and
    /// `extern class` forward declarations, arrays with unspecified or
    /// deferred dimensions, element types without a size, and `Error`.
    /// Deferred inputs propagate transitively (a class containing a
    /// deferred member is itself deferred — its members could not have
    /// published sizes); pointers break the dependency.
    #[must_use]
    pub fn size_of(&self, id: TypeId) -> Option<i64> {
        match self.get(id) {
            TypeDef::Builtin(i) => Some(i64::from(BUILTIN_TYPES[*i as usize].size)),
            TypeDef::Ptr(_) => Some(PTR_SIZE),
            TypeDef::Array { elem, dim, .. } => {
                let n = (*dim)?;
                Some(self.size_of(*elem)?.checked_mul(n)?)
            }
            TypeDef::Class(c) => self.class(*c)?.published_size(),
            TypeDef::FunPtr { .. } => Some(PTR_SIZE),
            TypeDef::Error => None,
        }
    }

    /// Registers a class, returning its id. Re-registering a name in the
    /// same analysis is the caller's redefinition concern, not the
    /// store's.
    pub fn add_class(&mut self, info: ClassInfo) -> ClassId {
        let id = ClassId(self.classes.len() as u32);
        // Anonymous classes (empty names — inline union/class retype
        // declarations) are never name-resolvable: they occupy no name
        // slot and cannot collide.
        if !info.name.is_empty() {
            self.class_index.insert(info.name.clone(), id);
        }
        let ty = self.intern(TypeDef::Class(id));
        self.class_types.push(ty);
        self.classes.push(info);
        id
    }

    /// The interned type identity denoted by a class.
    #[must_use]
    pub fn class_type(&self, id: ClassId) -> TypeId {
        self.class_types[id.0 as usize]
    }

    /// The class record for `id`.
    #[must_use]
    pub fn class(&self, id: ClassId) -> Option<&ClassInfo> {
        self.classes.get(id.0 as usize)
    }

    /// The class record for `id`, mutably.
    pub(crate) fn class_mut(&mut self, id: ClassId) -> Option<&mut ClassInfo> {
        self.classes.get_mut(id.0 as usize)
    }

    /// Looks up a class by name.
    #[must_use]
    pub fn class_by_name(&self, name: &str) -> Option<ClassId> {
        self.class_index.get(name).copied()
    }

    /// The class name for `id`.
    #[must_use]
    pub fn class_name(&self, id: ClassId) -> Option<&str> {
        self.classes.get(id.0 as usize).map(|c| &*c.name)
    }

    /// Marks `id` as having its layout computed (recursion guard).
    pub(crate) fn push_layout(&mut self, id: ClassId) {
        self.in_progress.push(id);
    }

    /// Whether `id`'s layout is currently being computed (a member of
    /// itself would recurse forever).
    #[must_use]
    pub fn layout_in_progress(&self, id: ClassId) -> bool {
        self.in_progress.contains(&id)
    }

    /// Ends the layout computation for `id`.
    pub(crate) fn pop_layout(&mut self) {
        self.in_progress.pop();
    }

    /// A human-readable rendering of a type (diagnostics and golden
    /// tests); resolves classes and built-ins by name.
    #[must_use]
    pub fn render(&self, id: TypeId) -> String {
        let mut stars = 0;
        let mut cur = id;
        while let TypeDef::Ptr(p) = self.get(cur) {
            stars += 1;
            cur = *p;
        }
        let base = match self.get(cur) {
            TypeDef::Builtin(i) => BUILTIN_TYPES[*i as usize].name.to_string(),
            TypeDef::Class(c) => self.class_name(*c).unwrap_or("<class>").to_string(),
            TypeDef::Array { elem, dim, .. } => {
                let n = dim.map_or(String::new(), |d| d.to_string());
                format!("{}[{}]", self.render(*elem), n)
            }
            TypeDef::FunPtr { .. } => "(*)(...)".to_string(),
            TypeDef::Error => "<error>".to_string(),
            TypeDef::Ptr(_) => unreachable!("stars stripped above"),
        };
        format!("{}{}", "*".repeat(stars), base)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Interning is identity-stable and deduplicating.
    #[test]
    fn intern_dedups() {
        let mut s = TypeStore::new();
        let i64i = BUILTIN_TYPES.iter().position(|t| t.name == "I64i").unwrap() as u32;
        let a = s.intern(TypeDef::Builtin(i64i));
        let b = s.intern(TypeDef::Builtin(i64i));
        assert_eq!(a, b);
        let p = s.intern(TypeDef::Ptr(a));
        assert_eq!(s.size_of(p), Some(PTR_SIZE));
        assert_eq!(s.size_of(a), Some(8));
    }

    /// The built-in table holds exactly the seventeen entries.
    #[test]
    fn builtin_table_shape() {
        assert_eq!(BUILTIN_TYPES.len(), 17);
        assert_eq!(builtin_type("F64").unwrap().size, 8);
        assert_eq!(builtin_type("Bool").unwrap().size, 1);
        assert_eq!(builtin_type("U0").unwrap().size, 0);
        // The plain kernel spellings are not built-ins (HC-TYP-01/04).
        assert!(builtin_type("I64").is_none());
        assert!(builtin_type("int").is_none());
        assert!(builtin_type("F32").is_none());
    }
}
