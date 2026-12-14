// SPDX-License-Identifier: AGPL-3.0-only
//! Spanned AST for the HolyC front-end (M1: parse-only).
//!
//! Everything funnels through [`Stmt`] — including declarations — because
//! top-level *and* in-function statements share one dispatch path.
//! Top-level statements outside functions are collected and executed in
//! order on start-up (there is no `main()`; execution begins with the
//! first top-level statement).
//!
//! - Function-vs-variable disambiguation: after the type and name, `(`
//!   means function ([`Stmt::FunDecl`]); anything else is a variable
//!   declarator ([`Stmt::VarDecl`]).
//! - Semantic resolution (symbol tables, class layouts, lval checks) is
//!   **not** represented — M1 is parse-only; M2 adds the symbol table and
//!   the checks that consult it.
//!
//! Language quirks deliberately representable here (documented in
//! `research/notes/m1-implementation.md`):
//!
//! - Null `case:` labels ([`SwitchItem::NullCase`]) and `...` case ranges
//!   ([`SwitchItem::Case`] — the `...` ellipsis spelling only; `..` is
//!   *not* accepted between case values).
//! - `start:`/`end:` sub-switch groups ([`SwitchItem::Start`]/[`SwitchItem::End`]).
//! - Unbound `switch [expr]` headers ([`Switch::nobound`]).
//! - Non-trailing default args and empty argument slots
//!   ([`Param::init`], [`Arg::expr`] is `None`, `Test(,3);`).
//! - Variadic `...` parameters ([`FunSig::variadic`]).
//! - Class-member `$$=` offsets ([`ClassMember::Offset`]).
//! - Postfix typecasts ([`Expr::Cast`]) — the prefix `(Type)x` shape is
//!   rejected with [`crate::diag::DiagId::PrefixCast`], never parsed as
//!   a cast.
//! - Implicit `Print`/`PutChars` calls from statement-led string/char-const
//!   literals: captured as [`Expr::ImplicitCall`] (format + comma args);
//!   the `Print` vs `PutChars` choice is M2 sema.

use crate::diag::Span;
use crate::lexer::Token;

/// One parsed compilation unit: the collected top-level statements
/// (executed in order on start-up).
#[derive(Debug, Clone, PartialEq)]
pub struct Unit {
    /// Top-level statements and declarations, in source order.
    pub stmts: Vec<Stmt>,
}

/// A source identifier with its span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ident {
    /// The identifier text.
    pub name: Box<str>,
    /// Source span.
    pub span: Span,
}

/// Binding of a declaration: the `extern`-family keyword with the payload
/// its syntax carries.
///
/// Each payload lives only in the variant that admits it: `_extern`/
/// `_import` carry the differently named system sym, `_intern` carries the
/// opcode expression; the plain forms carry none. Invalid combinations (a
/// target without a `_`-family keyword, an opcode without `_intern`) are
/// unrepresentable.
#[derive(Debug, Clone, PartialEq)]
pub enum Bind {
    /// Plain declaration (no `extern`-family keyword).
    Plain,
    /// `extern` — bind to existing sym (JIT) / forward reference.
    Extern,
    /// `import` — bind at `Load()` time.
    Import,
    /// `_extern` — bind to a *differently named* existing sym (C↔asm);
    /// payload: the system sym (must start with `_`).
    UnderscoreExtern(Ident),
    /// `_import` — differently named, imported at `Load()`; payload: the
    /// system sym (must start with `_`).
    UnderscoreImport(Ident),
    /// `_intern` — bind to a built-in opcode; payload: the opcode value.
    Intern(Expr),
}

/// One array dimension (`[n]` or bare `[]`).
#[derive(Debug, Clone, PartialEq)]
pub struct ArrayDim {
    /// Element count expression; `None` is the unspecified `[]` form.
    pub count: Option<Expr>,
    /// Source span of the `[...]`.
    pub span: Span,
}

/// Register placement of a local variable: a `reg`/`noreg` prefix placed
/// before the local name (repeats allowed; the last prefix wins).
///
/// The enum makes the invalid combinations — a register name without
/// `reg`, or `noreg` with a name — unrepresentable.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RegSpec {
    /// No `reg`/`noreg` prefix.
    #[default]
    None,
    /// `noreg`.
    NoReg,
    /// `reg` — the register is chosen by the compiler.
    Reg,
    /// `reg NAME` — an explicitly named register (e.g. `reg R15`).
    RegNamed(Ident),
}

/// A type expression: base type with pointer stars and array dims.
#[derive(Debug, Clone, PartialEq)]
pub struct Ty {
    /// Pointer-star count (dialect limit: HolyC 4, ZealC 3 — enforced
    /// at parse time).
    pub stars: u8,
    /// The base type.
    pub base: TyBase,
    /// Source span.
    pub span: Span,
}

/// Base type of a [`Ty`].
#[derive(Debug, Clone, PartialEq)]
pub enum TyBase {
    /// Named type: built-in (`I64`, `F64`, …) or class name. M1 does not
    /// resolve class names (parse-only; M2 sema).
    Named(Ident),
    /// Function-pointer type `(*)(params)` with its own star count.
    FunPtr(Box<FunSig>),
}

/// A function signature: return type, stars, parameters (function-pointer
/// types and function declarations share it).
#[derive(Debug, Clone, PartialEq)]
pub struct FunSig {
    /// Extra stars on the pointer to the function.
    pub stars: u8,
    /// Return type.
    pub ret: Box<Ty>,
    /// Parameters, in declaration order.
    pub params: Vec<Param>,
    /// `...` variadic terminator — synthesizes the `argc`/`argv[]`
    /// member pair; M2 materializes them.
    pub variadic: bool,
    /// Source span (from `(` to `)`).
    pub span: Span,
}

/// One declarator: parameter, class member, or variable.
///
/// A single type covers all three list contexts: parameters forbid
/// array dims, variables and members carry them, and the `=expr` tail
/// serves both as a parameter default (defaults need not be trailing)
/// and a variable initializer.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    /// Declared type (includes stars).
    pub ty: Ty,
    /// Name; `None` is an empty default-arg position or an anonymous
    /// member slot.
    pub name: Option<Ident>,
    /// Array dimensions (empty for parameters and scalars).
    pub dims: Vec<ArrayDim>,
    /// `=expr` tail: initializer for variables/members, default argument
    /// for parameters.
    pub init: Option<Expr>,
    /// Register placement.
    pub reg: RegSpec,
    /// `static` local-variable flag; false for parameters, members and
    /// non-static variables.
    pub static_: bool,
    /// Reflective metadata clauses trailing a class member declaration
    /// (`I64 percentile format "percent";`). Empty for every context
    /// except class members — metadata is reflective data, not code.
    pub meta: Vec<MemberMeta>,
    /// An inline **anonymous** `class`/`union` retype body declared with
    /// this variable (`I64i union { ... } x;`): the anonymous record is
    /// declared alongside the variable and *is* the variable's type.
    /// `None` for every other declaration form. The record's name is
    /// empty (anonymous classes are never name-resolvable).
    pub inline_class: Option<Box<ClassDecl>>,
    /// Source span.
    pub span: Span,
}

/// One reflective metadata clause on a class member: a name with an
/// optional string or expression value (`format "..."`, `data expr`).
#[derive(PartialEq)]
pub struct MemberMeta {
    /// The metadata keyword/identifier.
    pub name: Ident,
    /// The optional value: a string literal or an expression.
    pub value: Option<MetaValue>,
}

impl Clone for MemberMeta {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            value: self.value.clone(),
        }
    }
}

/// The value of a [`MemberMeta`] clause.
#[derive(Debug, Clone, PartialEq)]
pub enum MetaValue {
    /// A string-literal value.
    Str(Box<str>),
    /// An expression value.
    Expr(Expr),
}

impl std::fmt::Debug for MemberMeta {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemberMeta")
            .field("name", &self.name)
            .field("value", &self.value)
            .finish()
    }
}

/// Function declaration flags — the leading flag keywords before a
/// declaration; each is an independent bit.
///
/// `argpop` and `noargpop` are recorded independently: both keywords may
/// appear on one declaration, and the language resolves the pair where it
/// matters — a function that does *not* pop its args is one flagged
/// `noargpop`, even when `argpop` is also present. `interrupt` implies
/// `noargpop`; the implication is applied when the flags collapse into a
/// [`FunDecl`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FunFlags {
    /// `public`.
    pub public: bool,
    /// `static`.
    pub static_: bool,
    /// `interrupt`.
    pub interrupt: bool,
    /// `haserrcode`.
    pub haserrcode: bool,
    /// `argpop`.
    pub argpop: bool,
    /// `noargpop`.
    pub noargpop: bool,
    /// `asm` — the function body is an asm block.
    pub asm: bool,
}

impl FunFlags {
    /// Whether any flag bit is set.
    #[must_use]
    pub const fn any(self) -> bool {
        self.public
            || self.static_
            || self.interrupt
            || self.haserrcode
            || self.argpop
            || self.noargpop
            || self.asm
    }
}

/// A function declaration (definition when [`FunDecl::body`] is `Some`).
#[derive(Debug, Clone, PartialEq)]
pub struct FunDecl {
    /// Declaration flags.
    pub flags: FunFlags,
    /// Binding keyword and its syntax-carried payload (`Plain` for
    /// definitions).
    pub bind: Bind,
    /// Return type.
    pub ret: Ty,
    /// Function name (`None` for function-pointer declarators).
    pub name: Option<Ident>,
    /// Parameters.
    pub params: Vec<Param>,
    /// `...` variadic terminator (`FunSig::variadic` for the signature
    /// form; the declaration form records it here).
    pub variadic: bool,
    /// Body block; `None` for pure declarations (`extern I64 Foo();`).
    pub body: Option<Block>,
    /// Source span (name start to body end).
    pub span: Span,
}

/// One class/union member.
///
/// Function members use the fun-pointer member form
/// (`U0 (*derive)(CMathODE *o,...)`) — there is no separate
/// member-function declaration syntax, so a function member is
/// [`ClassMember::Var`] whose [`Param::ty`] base is [`TyBase::FunPtr`].
#[derive(Debug, Clone, PartialEq)]
// Boxing `Var` would add an allocation per class member with no
// measured benefit: member lists are small and parsed in batches; the
// size difference is compile-time-only cost (recorded decision).
#[allow(clippy::large_enum_variant)]
pub enum ClassMember {
    /// Variable member (or fun-pointer member — see above).
    Var(Param),
    /// `$$=expr;` explicit member offset.
    Offset(Expr),
    /// Anonymous nested union member (the union shares the enclosing
    /// class's offset base).
    Union(Vec<ClassMember>),
}

/// Class kind keyword.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClassKind {
    /// `class`.
    Class,
    /// `union`.
    Union,
}

/// A class or union declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassDecl {
    /// `class` or `union`.
    pub kind: ClassKind,
    /// Class name.
    pub name: Ident,
    /// Optional single base class (`class Child : Parent`).
    pub base: Option<Ident>,
    /// Optional *front type*: the type written in front of the
    /// `class`/`union` keyword (`I64i union I64 { ... }`). It is recorded
    /// metadata — the type name a sub-integer union presents itself as —
    /// and does not change the member layout.
    pub pre_type: Option<Ty>,
    /// Members in declaration order.
    pub members: Vec<ClassMember>,
    /// Variables of this class declared right after the body
    /// (`class Foo {...} a, b;`).
    pub tail_vars: Vec<Param>,
    /// The bodyless forward-declaration form (`extern class Name;`):
    /// no member list follows the name; the record awaits its
    /// definition. A braced empty body (`class E {};`) is a real
    /// (zero-size) definition, not a forward declaration.
    pub forward: bool,
    /// Source span.
    pub span: Span,
}

/// A statement or declaration — the single dispatch funnel.
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    /// `{ stmts }` (a trailing `,` continues the statement list).
    Block(Block),
    /// Expression statement.
    Expr {
        /// The expression.
        expr: Expr,
        /// Source span.
        span: Span,
    },
    /// `if (expr) stmt [else stmt]` — no `else if` sugar exists.
    If {
        /// Condition.
        cond: Expr,
        /// Then-branch (single statement).
        then: Box<Stmt>,
        /// Optional final `else` branch.
        els: Option<Box<Stmt>>,
        /// Source span.
        span: Span,
    },
    /// `while (expr) stmt`.
    While {
        /// Condition.
        cond: Expr,
        /// Body.
        body: Box<Stmt>,
        /// Source span.
        span: Span,
    },
    /// `do stmt while (expr);` — trailing `;` required.
    DoWhile {
        /// Body (single statement).
        body: Box<Stmt>,
        /// Condition.
        cond: Expr,
        /// Source span.
        span: Span,
    },
    /// `for (init; cond; update) stmt` — init/update are *statements*;
    /// `cond` is an expression that may be empty (`for (;;)`).
    For {
        /// Initialization statement (consumes its `;`).
        init: Option<Box<Stmt>>,
        /// Condition expression; `None` when empty.
        cond: Option<Expr>,
        /// Update statement (parsed only when not `)`; no `;`).
        update: Option<Box<Stmt>>,
        /// Body.
        body: Box<Stmt>,
        /// Source span.
        span: Span,
    },
    /// `switch` (bound or unbound).
    Switch(Switch),
    /// `break;` (loop-context checking is M2).
    Break {
        /// Source span.
        span: Span,
    },
    /// `goto label;`.
    Goto {
        /// Target label.
        label: Ident,
        /// Source span.
        span: Span,
    },
    /// `return [expr];`.
    Return {
        /// Returned value; `None` for bare `return;`.
        value: Option<Expr>,
        /// Source span.
        span: Span,
    },
    /// `lock stmt` — a *single* statement, braces not required.
    Lock {
        /// Locked statement.
        body: Box<Stmt>,
        /// Source span.
        span: Span,
    },
    /// `try stmt catch stmt`.
    Try {
        /// Try body (single statement).
        body: Box<Stmt>,
        /// Catch body (single statement).
        catch: Box<Stmt>,
        /// Source span.
        span: Span,
    },
    /// `asm { ... }` — parse-only raw token capture (the asm grammar lands
    /// with M4; M1 records the token span for rejection/round-trip
    /// checks).
    Asm(AsmBlock),
    /// `no_warn a, b, ...;`.
    NoWarn {
        /// Suppressed names.
        names: Vec<Ident>,
        /// Source span.
        span: Span,
    },
    /// `label:` — labels are recorded flat, not nested; `goto` target
    /// resolution is M2 sema.
    Label {
        /// Label name.
        label: Ident,
        /// Source span.
        span: Span,
    },
    /// Variable declaration (one declarator; lists are flattened into
    /// sibling statements — structure-equivalent for a parse-only AST).
    VarDecl(Param),
    /// Function declaration/definition.
    FunDecl(FunDecl),
    /// Class/union declaration (with optional trailing var list).
    ClassDecl(Box<ClassDecl>),
    /// `extern`/`import`/`_extern`/`_import`/`_intern` binding
    /// declarations (function or variable form).
    Extern(ExternDecl),
}

/// An `extern`-family binding declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct ExternDecl {
    /// Binding keyword and its syntax-carried payload (the `_`-family
    /// system sym or the `_intern` opcode ride along).
    pub bind: Bind,
    /// The bound declarations (function via `(`, else variables).
    pub decls: Vec<ExternItem>,
    /// Source span.
    pub span: Span,
}

/// One declaration inside an `extern`-family statement.
#[derive(Debug, Clone, PartialEq)]
pub enum ExternItem {
    /// Function binding.
    Fun(FunDecl),
    /// Variable binding.
    Var(Param),
    /// `extern class Foo {...};` forward/extern class form (no var list
    /// follows).
    Class(Box<ClassDecl>),
}

/// A statement block.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    /// Statements inside the braces.
    pub stmts: Vec<Stmt>,
    /// Source span (inclusive of the braces).
    pub span: Span,
}

/// A `switch` statement.
#[derive(Debug, Clone, PartialEq)]
pub struct Switch {
    /// The switch value expression — present in both header forms.
    pub value: Expr,
    /// `true` for the unbound `switch [expr]` header (no range check);
    /// `false` for the bound `switch (expr)` header.
    pub nobound: bool,
    /// Items in source order.
    pub items: Vec<SwitchItem>,
    /// Source span.
    pub span: Span,
}

/// One item inside a `switch` body.
#[derive(Debug, Clone, PartialEq)]
pub enum SwitchItem {
    /// Unlabeled statement run (before the first label, or after an
    /// `end:` group closes back to the outer level).
    Code {
        /// Statements.
        stmts: Vec<Stmt>,
        /// Source span.
        span: Span,
    },
    /// `case value:` or `case lo...hi:` (the range form uses the `...`
    /// ellipsis spelling only — `..` is *not* accepted between case
    /// values).
    Case {
        /// Lower bound (or the single value).
        lo: Expr,
        /// Upper bound for the `...` range form.
        hi: Option<Expr>,
        /// Statements until the next label/`}`.
        stmts: Vec<Stmt>,
        /// Source span.
        span: Span,
    },
    /// `case:` — the null case: "next higher int case" / one plus the
    /// previous value; the counter semantics are M2.
    NullCase {
        /// Statements until the next label/`}`.
        stmts: Vec<Stmt>,
        /// Source span.
        span: Span,
    },
    /// `default:` (the `dft` spelling is not accepted).
    Default {
        /// Statements until the next label/`}`.
        stmts: Vec<Stmt>,
        /// Source span.
        span: Span,
    },
    /// `start:` front-porch group.
    Start {
        /// Statements in the group.
        stmts: Vec<Stmt>,
        /// Source span.
        span: Span,
    },
    /// `end:` closing a `start:` group.
    End {
        /// Source span.
        span: Span,
    },
}

/// A raw `asm { ... }` capture: the token stream between the braces
/// (brace-depth counted). M1 parses nothing inside; the asm grammar lands
/// with M4.
#[derive(Debug, Clone, PartialEq)]
pub struct AsmBlock {
    /// Captured tokens (excluding the braces).
    pub tokens: Vec<Token>,
    /// Source span (inclusive of the braces).
    pub span: Span,
}

/// An expression.
///
/// # Structural-depth invariant (M2 requirement)
///
/// Every parser-produced [`Expr`] tree has a **bounded structural depth**:
/// the parser enforces [`CompilerOptions::max_ast_depth`] at *construction*
/// time (over-deep nodes are never built), tracking depth incrementally in
/// O(1) per node — including for the iteratively parsed left-associative
/// binary and postfix levels, whose flat chains would otherwise build
/// O(N)-deep left-deep trees.
///
/// Consequence for downstream consumers (M2 sema, MIR lowering, anything
/// that walks, transforms, clones, compares, or formats the AST): every
/// recursively implemented consumer is stack-safe up to the configured
/// limit, and the limit is the *only* depth guarantee — consumers must not
/// assume unbounded structural depth (e.g. trees assembled programmatically
/// outside the parser), and any consumer that may see embedder-assembled
/// trees must bound or iterate its own recursion.
///
/// [`CompilerOptions::max_ast_depth`]: crate::dialect::CompilerOptions::max_ast_depth
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// Literal.
    Lit(ExprLit),
    /// Identifier / function reference.
    Ident(Ident),
    /// `$$` — instruction address in expressions, member offset in
    /// class definitions.
    Dollar {
        /// Source span.
        span: Span,
    },
    /// `defined(X)` / `defined X` — all consecutive `(` are consumed,
    /// then *exactly one* token (non-identifier subjects fold to FALSE
    /// without error); the parenthesis-free form additionally consumes
    /// (and discards) the token after the subject, and the parenthesized
    /// form uses conventional balanced parentheses — one `)` per `(`.
    /// Both lanes (expression and constant-expression) account tokens
    /// identically; the balanced-paren choice is a recorded project
    /// decision (recorded rationale: the project's research notes).
    Defined {
        /// Subject name; `None` when the subject token was not an
        /// identifier (folds to FALSE in M2).
        name: Option<Ident>,
        /// Source span.
        span: Span,
    },
    /// `sizeof X` / `sizeof(X)` / `sizeof X.y*` — the operand is a
    /// type/member *path*: identifier, optional `.member` chain,
    /// optional trailing `*`s; arbitrary expressions are not accepted.
    SizeOf {
        /// Operand path (rooted at an [`Expr::Ident`], extended with
        /// [`Expr::Member`] links).
        target: Box<Expr>,
        /// Trailing star count (pointer size).
        stars: u8,
        /// Source span.
        span: Span,
    },
    /// `offset(X.y.z)` — member path offset: identifier, then at least
    /// one `.member` link; M2 resolves the offset.
    Offset {
        /// Operand path (rooted at an [`Expr::Ident`]).
        target: Box<Expr>,
        /// Source span.
        span: Span,
    },
    /// Prefix unary operation.
    Unary {
        /// Operator.
        op: UnOp,
        /// Operand.
        expr: Box<Expr>,
        /// Source span.
        span: Span,
    },
    /// Binary operation (precedence per the language ladder — see the
    /// `parser` module docs).
    Binary {
        /// Operator.
        op: BinOp,
        /// Left operand.
        lhs: Box<Expr>,
        /// Right operand.
        rhs: Box<Expr>,
        /// Source span.
        span: Span,
    },
    /// Assignment (`=`, `+=`, … — right-associative; lval checking is M2).
    Assign {
        /// Assignment operator.
        op: AssignOp,
        /// Target.
        target: Box<Expr>,
        /// Value.
        value: Box<Expr>,
        /// Source span.
        span: Span,
    },
    /// Function call. `args` entries with `None` are empty slots
    /// (`Test(,3);` — default-argument call form).
    Call {
        /// Callee.
        callee: Box<Expr>,
        /// Arguments (possibly empty).
        args: Vec<Arg>,
        /// Source span.
        span: Span,
    },
    /// Implicit `Print`/`PutChars` call — a statement-led string or
    /// char-const head (`"fmt", a, b;`, `'\n';`). The head is the format
    /// (the first argument); the rest form a comma-separated list
    /// terminated by `;` (no parentheses). An **empty-string head** is
    /// the variable-format marker: it is consumed and the *next*
    /// expression is the format (`"" print_str,*q;` — note the absent
    /// comma between `""` and `print_str`), resolved here into
    /// [`Expr::ImplicitCall::fmt`] so the argument list is uniform.
    /// Whether the call becomes `Print` or `PutChars` is M2 sema.
    ImplicitCall {
        /// The format expression: the string/char literal, or (for the
        /// empty-string marker) the variable format that followed it.
        fmt: Box<Expr>,
        /// Comma-separated arguments after the format (empty for a bare
        /// `"str";` / `'\n';`).
        args: Vec<Arg>,
        /// Source span.
        span: Span,
    },
    /// Brace-enclosed aggregate initializer (`= { a, b, { c } }`). M1
    /// parses the structure only — each item is an expression or a nested
    /// list; type-driven element layout, string-into-char-array init and
    /// IR emission are M2. Only appears in declaration initializer
    /// position, never as a standalone expression.
    InitList {
        /// Initializer items (expressions or nested [`Expr::InitList`]).
        items: Vec<Expr>,
        /// Source span.
        span: Span,
    },
    /// Array subscript `expr[expr]`.
    Index {
        /// Base.
        base: Box<Expr>,
        /// Index.
        index: Box<Expr>,
        /// Source span.
        span: Span,
    },
    /// Member access `expr.name` (`arrow`: `expr->name`).
    Member {
        /// Base.
        base: Box<Expr>,
        /// Member name.
        name: Ident,
        /// `true` for `->`.
        arrow: bool,
        /// Source span.
        span: Span,
    },
    /// Postfix `++`/`--`.
    PostIncDec {
        /// Operator.
        op: PostOp,
        /// Operand.
        expr: Box<Expr>,
        /// Source span.
        span: Span,
    },
    /// Postfix typecast `expr(T)` — the *only* cast form; the prefix
    /// `(Type)x` shape is rejected with
    /// [`crate::diag::DiagId::PrefixCast`], never parsed as a cast.
    Cast {
        /// Operand.
        expr: Box<Expr>,
        /// Target type.
        ty: Ty,
        /// Source span.
        span: Span,
    },
}

/// A literal value.
#[derive(Debug, Clone, PartialEq)]
pub enum ExprLit {
    /// Integer (I64, silent wrap at lex level).
    Int(i64),
    /// Float (F64).
    Float(f64),
    /// String literal content (escapes resolved at lex level).
    Str(Box<str>),
    /// Character constant (packed value).
    Char(i64),
}

/// One call argument.
#[derive(Debug, Clone, PartialEq)]
pub struct Arg {
    /// `None` is an empty slot (`,3` skips a defaulted parameter).
    pub expr: Option<Expr>,
    /// Source span.
    pub span: Span,
}

/// Prefix unary operators; `+` is accepted as a no-op.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnOp {
    /// `!`
    Not,
    /// Unary `+` (no-op).
    Plus,
    /// Unary `-`.
    Neg,
    /// `~`
    BCompl,
    /// `*` dereference.
    Deref,
    /// `&` address-of.
    Addr,
    /// Prefix `++`.
    PreInc,
    /// Prefix `--`.
    PreDec,
}

/// Binary operators (precedence in the `parser` module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinOp {
    /// `|`
    Or,
    /// `^`
    Xor,
    /// `&&`
    AndAnd,
    /// `^^`
    XorXor,
    /// `||`
    OrOr,
    /// `==`
    EquEqu,
    /// `!=`
    NotEqu,
    /// `<`
    Less,
    /// `>`
    Greater,
    /// `<=`
    LessEqu,
    /// `>=`
    GreaterEqu,
    /// `<<`
    Shl,
    /// `>>`
    Shr,
    /// `` ` `` power (right-associative, shares the tightest level with
    /// shifts).
    Pow,
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `%`
    Mod,
    /// `&`
    BitAnd,
}

/// Assignment operators (right-associative; the loosest level).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AssignOp {
    /// `=`
    Equ,
    /// `+=`
    Add,
    /// `-=`
    Sub,
    /// `*=`
    Mul,
    /// `/=`
    Div,
    /// `%=`
    Mod,
    /// `&=`
    BitAnd,
    /// `|=`
    Or,
    /// `^=`
    Xor,
    /// `<<=`
    Shl,
    /// `>>=`
    Shr,
}

/// Postfix increment/decrement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PostOp {
    /// `++`
    Inc,
    /// `--`
    Dec,
}
