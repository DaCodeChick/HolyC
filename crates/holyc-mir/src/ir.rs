// SPDX-License-Identifier: AGPL-3.0-only
//! The MIR instruction set and module representation.
//!
//! # Shape
//!
//! A [`Module`] holds interned types, published struct layouts, the
//! functions, the global data section, and the unresolved-external
//! table. A [`MirFunction`] is a list of [`Block`]s; every block ends
//! in exactly one terminator, and every control-flow edge targets a
//! declared block (the verifier enforces both —
//! `super::verify`). Every instruction and block carries its source
//! [holyc_frontend::diag::Span] (architecture §13.5: spans are
//! present from the first MIR milestone; retrofitting is not an option).
//!
//! # Value model in the IR
//!
//! Evaluation is 64-bit (architecture §5.5): arithmetic operands and
//! results are 64-bit words — `i64`/`u64` (signedness-driven), `f64`,
//! or pointers. Narrow storage exists only in storage position:
//! [`InstrKind::Load`] extends per the declared type's signedness and
//! [`InstrKind::Store`] truncates to the declared width. Every implicit
//! HolyC conversion is an explicit [`InstrKind::Conv`] node — nothing
//! is implicit downstream.
//!
//! # No short-circuit (HC-EXP-16a)
//!
//! Logical `&&`, `||`, and `^^` evaluate **both** operands in every
//! execution of the expression (architecture F7). The lowering emits
//! both operand evaluations unconditionally before combining; no
//! branch-shortcutting may be introduced (see `super::lower`).
//!
//! # No phi nodes
//!
//! HolyC has no value-merging construct that requires phi nodes:
//! cross-block mutable state lives in *storage* (locals, globals),
//! which is explicitly loaded and stored. Rvalue temporaries never
//! cross block boundaries in well-formed lowering; the verifier checks
//! that every use is dominated by its definition.
//!
//! # Carry semantics
//!
//! Per the M0 decision (crate docs), arithmetic carry-out is
//! representable explicitly (a widening operation whose high half is
//! the carry); *physical flag* state is not a MIR value. The
//! `_intern` flag builtins (`Carry`/`GetRFlags`/`SetRFlags`) appear as
//! opaque [`InstrKind::FlagOp`] markers — fusion-eligible regions with
//! no portable semantics — which architecture-specific lowering either
//! fuses (x86-64 islands) or rejects with a T-class capability
//! diagnostic. MIR never pretends a physical flag is a value.

use std::collections::HashMap;

use holyc_frontend::diag::Span;

use crate::ty::{TyId, TypeCtx};

/// A virtual register (an SSA-like single-assignment value slot).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VRegId(pub(crate) u32);

impl VRegId {
    /// The allocation-order index of this register.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// A basic block identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub(crate) u32);

impl BlockId {
    /// The allocation-order index of this block.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// A function identity within a module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FuncId(pub(crate) u32);

impl FuncId {
    /// The allocation-order index of this function.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// A compile-time constant value (the 64-bit word domain).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Const {
    /// An integer word (I64 semantics, wrapping).
    Int(i64),
    /// A float word (F64 semantics).
    Float(f64),
}

impl Const {
    /// Truthiness per HolyC: zero / 0.0 is false, everything else true.
    #[must_use]
    pub fn truthy(&self) -> bool {
        match self {
            Self::Int(i) => *i != 0,
            Self::Float(f) => *f != 0.0,
        }
    }
}

/// A MIR value: a register or an inline constant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    /// A virtual register (its type lives in the function's register table).
    Reg(VRegId),
    /// An inline constant.
    Const(Const),
}

impl Value {
    /// The register of this value, if it is one.
    #[must_use]
    pub const fn reg(self) -> Option<VRegId> {
        match self {
            Self::Reg(r) => Some(r),
            Self::Const(_) => None,
        }
    }
}

/// Integer binary operations (64-bit word semantics).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntBinOp {
    /// `+` (wrapping).
    Add,
    /// `-` (wrapping).
    Sub,
    /// `*` (wrapping).
    Mul,
    /// `/` (signedness-driven truncating division; div-by-zero is a
    /// runtime trap — the reference traps at execution too).
    Div,
    /// `%` (remainder, sign of dividend).
    Rem,
    /// `<<` (logical left shift; count masked to the operand width by
    /// the backend — a machine fact, not a MIR one).
    Shl,
    /// `>>` (arithmetic for signed, logical for unsigned operands).
    Shr,
    /// `&`.
    And,
    /// `|`.
    Or,
    /// `^`.
    Xor,
}

/// Float binary operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FloatBinOp {
    /// `+`.
    Add,
    /// `-`.
    Sub,
    /// `*`.
    Mul,
    /// `/`.
    Div,
    /// `` ` `` (the power operator — right-associative in the source
    /// grammar; associativity is a lowering concern).
    Pow,
}

/// Pointer binary operations (scaling by the pointee element size is
/// explicit: `offset` carries the byte displacement).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PtrBinOp {
    /// `ptr + n` (bytes).
    Add,
    /// `ptr - n` (bytes).
    Sub,
}

/// Comparison predicates (signedness of integer operands selects the
/// signed/unsigned machine comparison at lowering).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CmpOp {
    /// Equal.
    Eq,
    /// Not equal.
    Ne,
    /// Less than.
    Lt,
    /// Less than or equal.
    Le,
    /// Greater than.
    Gt,
    /// Greater than or equal.
    Ge,
}

/// Explicit conversion operations — the closed set of the value model
/// (architecture §5.5). Nothing converts implicitly: every width or
/// signedness change is one of these nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConvOp {
    /// Truncate to `bits` (the low half; store semantics made explicit).
    Trunc {
        /// Target width in bits.
        bits: u16,
    },
    /// Sign-extend from `bits` to the word.
    SExt {
        /// Source width in bits.
        bits: u16,
    },
    /// Zero-extend from `bits` to the word.
    ZExt {
        /// Source width in bits.
        bits: u16,
    },
    /// Bit-level reinterpretation with no value change (`f64`↔`i64`,
    /// pointer↔integer, small-class↔integer).
    Bitcast,
    /// Float → signed integer (truncation toward zero — the documented
    /// "normal C" float↔int conversion).
    FToS,
    /// Unsigned float → integer conversion (same truncation; kept
    /// distinct for the operand domain).
    FToU,
    /// Signed integer → float.
    STof,
    /// Unsigned integer → float.
    UTof,
}

/// The flag-dependent builtins (F24): opaque, fusion-eligible regions.
/// See the module docs (carry layer 2) — these carry *no* portable
/// semantics; architecture-specific lowering fuses or rejects them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FlagOp {
    /// `Carry()` — the carry-out of the preceding operation.
    Carry,
    /// `GetRFlags()` — the machine condition codes.
    GetRFlags,
    /// `SetRFlags(v)` — set the machine condition codes.
    SetRFlags,
    /// `GetRBP()` — the frame-pointer value (frame-chain dependent).
    GetRBP,
}

/// What a call resolves to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallTarget {
    /// A function in this module.
    Local(FuncId),
    /// An external symbol (the `extern` family and the built-in
    /// `Print`/`PutChars` host services); resolution is the embedder's
    /// (architecture §6.2). The flag records whether the call is the
    /// language's variadic form: variadic extern calls pass **only**
    /// the hidden `(argc, argv)` pair — the host shim reads every
    /// argument from the vector (recorded M3 host-ABI convention; it is
    /// the uniform shape across call sites of differing arity).
    Extern(Box<str>, bool /* variadic */),
}

/// Which declared storage a [`InstrKind::StorageAddr`] denotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StorageSlot {
    /// A wire parameter (the prologue copies the incoming register into
    /// the parameter's frame slot; the slot is the parameter's lvalue
    /// storage).
    Param(u32),
    /// A declared local (including the lowering's hidden variadic
    /// `argv` buffers and sret temporaries).
    Local(u32),
}

/// One instruction: zero or more results (pre-allocated registers,
/// recorded in the function's register table) and a kind.
#[derive(Debug, Clone, PartialEq)]
pub struct Instr {
    /// The source span.
    pub span: Span,
    /// Result registers, in declaration order (may be empty).
    pub results: Vec<(VRegId, TyId)>,
    /// The operation.
    pub kind: InstrKind,
}

/// The M3 instruction set.
#[derive(Debug, Clone, PartialEq)]
pub enum InstrKind {
    /// Integer binary operation on 64-bit words. The `signed` flag
    /// selects the signed interpretation of the operands (division,
    /// remainder, `>>`); it is the *operand's* declared signedness
    /// (the language's signedness-driven evaluation model).
    IntBin {
        /// The operation.
        op: IntBinOp,
        /// Operand signedness.
        signed: bool,
        /// Left operand.
        lhs: Value,
        /// Right operand.
        rhs: Value,
    },
    /// Float binary operation.
    FloatBin {
        /// The operation.
        op: FloatBinOp,
        /// Left operand.
        lhs: Value,
        /// Right operand.
        rhs: Value,
    },
    /// Pointer arithmetic by a byte displacement (the lowering scales
    /// element-index arithmetic by the pointee size explicitly — the
    /// scaling factor is a semantic fact, computed here).
    PtrBin {
        /// The operation.
        op: PtrBinOp,
        /// Pointer operand.
        ptr: Value,
        /// Byte displacement (signed).
        off: Value,
    },
    /// Pointer difference: `(a - b) / element_size` — the element
    /// count between two pointers of the same pointee type.
    PtrDiff {
        /// Left pointer.
        lhs: Value,
        /// Right pointer.
        rhs: Value,
        /// Pointee element size in bytes (semantic fact, computed here).
        elem_size: i64,
    },
    /// Comparison: produces the integer word `1`/`0`. Integer
    /// signedness selects the machine comparison; float operands
    /// compare as floats.
    Cmp {
        /// The predicate.
        op: CmpOp,
        /// `true` for float comparison; `Some(signed)` for integer.
        kind: CmpKind,
        /// Left operand.
        lhs: Value,
        /// Right operand.
        rhs: Value,
    },
    /// Explicit conversion (the value model's closed set).
    Conv {
        /// The conversion.
        op: ConvOp,
        /// The operand.
        val: Value,
    },
    /// Load from memory with the declared storage type: integer loads
    /// extend per signedness (the "extended to 64-bit when accessed"
    /// rule); `f64` loads move the word; small class (≤ 8 bytes)
    /// loads move the word bits.
    Load {
        /// The address operand (a pointer value).
        ptr: Value,
        /// The declared storage type.
        ty: TyId,
    },
    /// Store to memory with the declared storage type: integer stores
    /// truncate to the declared width (the truncate-on-store rule);
    /// small class stores move the word bits.
    Store {
        /// The address operand.
        ptr: Value,
        /// The value operand (word form).
        val: Value,
        /// The declared storage type.
        ty: TyId,
    },
    /// Byte-wise copy of `size` bytes (`dst` ← `src`): class value
    /// assignment above the scalar threshold. `size` is a constant
    /// (published layouts are static facts).
    MemCpy {
        /// Destination address.
        dst: Value,
        /// Source address.
        src: Value,
        /// Byte count.
        size: i64,
    },
    /// The address of a declared storage object (parameter frame slot
    /// or local frame slot): the lvalue foundation for assignment,
    /// `&`, member addressing, and indexing. Codegen allocates one
    /// frame slot per parameter and local (the deterministic storage
    /// model, architecture §5.5).
    StorageAddr {
        /// Which storage.
        slot: StorageSlot,
    },
    /// The address of a global data object (globals and string literals
    /// live in the module's data section; codegen emits the address via
    /// the target's data-reference mechanism).
    GlobalAddr {
        /// The global's index in the module.
        index: usize,
    },
    /// The address of a function (a function name used as a value:
    /// function-pointer initialization, comparison, and indirect
    /// calls). Codegen materializes it through the target's
    /// function-address mechanism: a module-local identity resolves
    /// through the declared function; an external symbol resolves
    /// through the declared extern's identity (the embedder's symbol
    /// table resolves the name — never a fabricated null).
    FuncAddr {
        /// The target: a module function or an external symbol.
        target: CallTarget,
    },
    /// A function call.
    ///
    /// ABI conventions are *materialized in the IR* (architecture
    /// §8.1): a > 8-byte class return is a hidden leading sret pointer
    /// argument with a void return; a > 8-byte class argument is a
    /// pointer to the caller's copy; a variadic call passes the hidden
    /// trailing `(argc, argv)` pair (the caller materializes the
    /// `argv` word array). Codegen sees plain scalars and pointers.
    Call {
        /// The target.
        target: CallTarget,
        /// Arguments in wire order (types are the declared/wire types).
        args: Vec<(Value, TyId)>,
        /// The sret pointer for a > 8-byte class return, if any.
        sret: Option<Value>,
    },
    /// An indirect call through a function-pointer value (same wire
    /// conventions as [`InstrKind::Call`], including the declared
    /// parameter positions followed by the hidden variadic pair).
    IndirectCall {
        /// The callee value.
        fp: Value,
        /// Arguments in wire order.
        args: Vec<(Value, TyId)>,
        /// The sret pointer, if any.
        sret: Option<Value>,
    },
    /// The address of the `$$` site (HC-EXP-07): a position patch
    /// point. Codegen materializes it through the verified patch-point
    /// mechanism (M0 §4.7) at the documented function granularity, with
    /// the T-class constraint diagnostic at the use site.
    PatchPoint,
    /// A flag-dependent builtin (opaque; see the module docs).
    FlagOp {
        /// Which builtin.
        op: FlagOp,
        /// The argument (`SetRFlags` only).
        arg: Option<Value>,
    },
}

/// The operand domain of a comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CmpKind {
    /// Integer comparison with the given signedness.
    Int {
        /// Operand signedness.
        signed: bool,
    },
    /// Float comparison.
    Float,
    /// Pointer comparison (address order; signed per the pointer rule).
    Ptr,
}

/// A block terminator.
#[derive(Debug, Clone, PartialEq)]
pub enum Term {
    /// Unconditional jump.
    Jump(BlockId),
    /// Conditional branch on a word value (nonzero → `then`).
    Branch {
        /// The condition value.
        cond: Value,
        /// The nonzero target.
        then: BlockId,
        /// The zero target.
        els: BlockId,
    },
    /// Return from the function (the value for word returns; small
    /// class returns ride the word; > 8-byte class returns go through
    /// the sret pointer and return nothing).
    Return {
        /// The returned value, if any.
        val: Option<Value>,
    },
    /// A switch on a word value: the first `(lo, hi)` interval whose
    /// inclusive range contains the value jumps to its block; no match
    /// with a default jumps to the default; no match without a default
    /// jumps to `next` — the block resuming after the switch (the
    /// documented no-match semantics — HC-STM/roadmap F9; the reference
    /// pre-fills its jump table with the resume label). Intervals never
    /// overlap (the semantic pass rejects duplicates).
    Switch {
        /// The switch value.
        val: Value,
        /// `(lo, hi, block)` case intervals in source order.
        cases: Vec<(i64, i64, BlockId)>,
        /// The `default:` target, if any.
        default: Option<BlockId>,
        /// The resume block: the no-match-without-default target.
        next: BlockId,
    },
}

/// A basic block: instructions followed by exactly one terminator.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    /// The block's instructions.
    pub instrs: Vec<Instr>,
    /// The terminator (exactly one — the verifier enforces it).
    pub term: Term,
}

/// A function parameter (post-ABI-materialization: defaults are
/// filled at call sites, so a definition's parameters are exactly the
/// wire parameters, including any hidden sret / variadic vectors).
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    /// Parameter name (inspection output and diagnostics).
    pub name: Box<str>,
    /// Parameter type.
    pub ty: TyId,
}

/// A function local: declared-width storage (loads extend, stores
/// truncate — the deterministic storage model, architecture §5.5).
#[derive(Debug, Clone, PartialEq)]
pub struct Local {
    /// Local name.
    pub name: Box<str>,
    /// Declared type (storage width).
    pub ty: TyId,
    /// Source span.
    pub span: Span,
}

/// A MIR function.
#[derive(Debug, Clone, PartialEq)]
pub struct MirFunction {
    /// The symbol name (C ABI; `_`-family binds carry the system name).
    pub name: Box<str>,
    /// The declaration span.
    pub span: Span,
    /// Whether the symbol is exported (linked out of the module).
    /// `static` functions and compiler-synthesized functions are not.
    pub export: bool,
    /// Wire parameters (post-ABI-materialization).
    pub params: Vec<Param>,
    /// The return type (`Void` for no-value functions and sret-returned
    /// class functions).
    pub ret: TyId,
    /// Locals in declaration order (each owns declared-width storage).
    pub locals: Vec<Local>,
    /// The register table: one entry per allocated virtual register.
    pub vregs: Vec<(VRegId, TyId)>,
    /// The basic blocks.
    pub blocks: Vec<Block>,
    /// The entry block.
    pub entry: BlockId,
}

impl MirFunction {
    /// The type of a register value in this function.
    ///
    /// Parameters, locals-as-addresses, and instruction results all
    /// occupy the function's register table (the builder registers
    /// parameters as the low register numbers).
    ///
    /// # Panics
    ///
    /// Panics for an unknown register (an internal invariant: the
    /// builder allocates every register before any use).
    #[must_use]
    pub fn value_ty(&self, r: VRegId) -> TyId {
        self.vregs[r.index() as usize].1
    }
}

/// A global data object's initializer (a semantic image — the target
/// layer serializes it with the target's endianness; MIR states no byte
/// order).
#[derive(Debug, Clone, PartialEq)]
pub enum GlobalInit {
    /// Zero initialization (no initializer, or an initializer the
    /// compile-time lane could not resolve — recorded, diagnosed at the
    /// declaration, never fabricated as a value).
    Zero,
    /// An integer word (I64 storage; the declared width truncates on
    /// serialization).
    Int(i64),
    /// An F64 word.
    Float(f64),
    /// An array of constant words (scalar-array initializers): the
    /// target layer serializes each word at the element's declared
    /// width with the target's endianness.
    Words(Vec<Const>),
    /// A byte image (string literals and byte-array initializers —
    /// byte order is content, not endianness).
    Bytes(Vec<u8>),
}

/// A global data object.
#[derive(Debug, Clone, PartialEq)]
pub struct Global {
    /// The symbol name.
    pub name: Box<str>,
    /// The declared type.
    pub ty: TyId,
    /// The initializer image.
    pub init: GlobalInit,
    /// Whether the object is exported.
    pub export: bool,
    /// The source span.
    pub span: Span,
}

/// One unresolved external reference (the JIT resolver / AOT relocation
/// input; architecture §6.2, §13.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternRef {
    /// The symbol name as bound (the `_`-family system name when
    /// present).
    pub name: Box<str>,
    /// The name as written in source (diagnostics).
    pub written: Box<str>,
    /// The source span of the reference.
    pub span: Span,
}

/// A bodyless (external) function declaration: the wire signature the
/// codegen declares for the symbol, and the identity a function address
/// (`FuncAddr`) materializes through.
///
/// The declared parameter types are the *wire* types (arrays decayed,
/// big classes pointer-to-copy); a variadic declaration carries the
/// documented host convention — the hidden `(argc, argv)` pair shape
/// for the embedder host services (a user-declared variadic extern is
/// rejected at lowering, never declared through this lane).
#[derive(Debug, Clone, PartialEq)]
pub struct ExternFnDecl {
    /// The symbol name the embedder resolves.
    pub name: Box<str>,
    /// The wire parameter types (hidden sret and variadic pair
    /// included when the convention demands them).
    pub params: Vec<TyId>,
    /// The return type (void for a hidden-sret return).
    pub ret: TyId,
    /// Whether the declaration is the variadic host shape.
    pub variadic: bool,
    /// The declaration's source span.
    pub span: Span,
}

/// The MIR module: the complete lowering product.
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    /// The interned type context (types and published layouts).
    pub types: TypeCtx,
    /// Functions in definition order.
    pub functions: Vec<MirFunction>,
    /// Function name → identity (call-target resolution and the JIT
    /// symbol table).
    pub functions_by_name: HashMap<Box<str>, FuncId>,
    /// The global data section.
    pub globals: Vec<Global>,
    /// Global name → index (string-literal dedup and init references).
    pub globals_by_name: HashMap<Box<str>, usize>,
    /// The unresolved-external table.
    pub externs: Vec<ExternRef>,
    /// The bodyless function declarations (wire signatures): the
    /// codegen declares every one, and function addresses resolve
    /// through them.
    pub extern_fns: Vec<ExternFnDecl>,
    /// The synthetic top-level initialization function (F19), if the
    /// unit has top-level statements. The driver executes it after
    /// successful compilation.
    pub init: Option<FuncId>,
}

impl Module {
    /// Creates an empty module.
    #[must_use]
    pub fn new() -> Self {
        Self {
            types: TypeCtx::new(),
            functions: Vec::new(),
            functions_by_name: HashMap::new(),
            globals: Vec::new(),
            globals_by_name: HashMap::new(),
            externs: Vec::new(),
            extern_fns: Vec::new(),
            init: None,
        }
    }
}

impl Default for Module {
    fn default() -> Self {
        Self::new()
    }
}
