// SPDX-License-Identifier: AGPL-3.0-only
//! Spanned AST for the HolyC front-end (M1: parse-only).
//!
//! The node set mirrors the reference parser's structure
//! (`Compiler/PrsStmt.HC`, `Compiler/PrsVar.HC`, `Compiler/PrsExp.HC`):
//!
//! - Everything funnels through [`Stmt`] — including declarations — because
//!   the reference dispatches top-level *and* in-function statements through
//!   the single `PrsStmt()` entry (`Compiler/PrsStmt.HC`:904). Top-level
//!   statements outside functions are collected and executed on start-up in
//!   order (there is no `main()`; `Doc/Glossary.DD`).
//! - Function-vs-variable disambiguation is the reference's: after the type
//!   and name, `(` means function ([`Stmt::FunDecl`]), anything else is a
//!   variable declarator ([`Stmt::VarDecl`], `PrsGlblVarLst`,
//!   `Compiler/PrsStmt.HC`:209–290).
//! - Semantic resolution (symbol tables, class layouts, lval checks) is
//!   **not** represented — M1 is parse-only; M2 adds the symbol table and
//!   the checks that consult it.
//!
//! Quirks deliberately representable here (documented in
//! `research/notes/m1-implementation.md`):
//!
//! - Null `case:` labels ([`SwitchItem::NullCase`]) and `...` case ranges
//!   ([`SwitchItem::Case`], `TK_ELLIPSIS` only — the reference does *not*
//!   accept `..` between case values, `Compiler/PrsStmt.HC`:698–716).
//! - `start:`/`end:` sub-switch groups ([`SwitchItem::Start`]/[`SwitchItem::End`]).
//! - Unbound `switch [expr]` ([`Switch::nobound`]).
//! - Non-trailing default args and empty argument slots
//!   ([`Param::init`], [`Arg::expr`] is `None`, `Test(,3);`).
//! - Variadic `...` parameters ([`FunSig::variadic`]).
//! - Class-member `$$=` offsets ([`ClassMember::Offset`]).
//! - Postfix typecasts ([`Expr::Cast`]) — prefix `(Type)x` is rejected by
//!   the parser with `"Use TempleOS postfix typecasting at "` (catalog ID
//!   10), never parsed as a cast.
//! - Implicit `Print`/`PutChars` calls from statement-led string/char-const
//!   literals: captured as [`Expr::ImplicitCall`] (format + comma args);
//!   the `Print` vs `PutChars` choice is M2 sema (reference
//!   `PrsFunCall(cc,NULL,...)`, `Compiler/PrsStmt.HC`:1201–1203).

use crate::diag::Span;
use crate::lexer::Token;

/// One parsed compilation unit: the collected top-level statements
/// (executed in order on start-up; `Doc/Glossary.DD`).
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

/// Where a declaration came from (reference `PRS0_*` binding modes;
/// `Compiler/PrsStmt.HC`:996–1065).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BindKind {
    /// Plain declaration (no `extern`-family keyword).
    Plain,
    /// `extern` — bind to existing sym (JIT) / forward reference.
    Extern,
    /// `import` — bind at `Load()` time.
    Import,
    /// `_extern` — bind to a *differently named* existing sym (C↔asm).
    UnderscoreExtern,
    /// `_import` — differently named, imported at `Load()`.
    UnderscoreImport,
    /// `_intern` — bind to a built-in opcode (first: the opcode value).
    Intern,
}

/// One array dimension (`[n]` or bare `[]`; `CArrayDim`,
/// `Compiler/PrsVar.HC` `PrsArrayDims`).
#[derive(Debug, Clone, PartialEq)]
pub struct ArrayDim {
    /// Element count expression; `None` is the unspecified `[]` form.
    pub count: Option<Expr>,
    /// Source span of the `[...]`.
    pub span: Span,
}

/// Register placement of a local var (`reg`/`noreg`, `Doc/HolyC.DD`:
/// "`reg` or `noreg` can be placed before a function local var name").
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RegSpec {
    /// `true` for `noreg`; `Option::None` means no keyword.
    pub kind: Option<RegKeyword>,
    /// Optional register name after `reg` (e.g. `reg R15`).
    pub reg: Option<Ident>,
}

/// The `reg`/`noreg` keyword.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegKeyword {
    /// `reg` (optionally naming a register).
    Reg,
    /// `noreg`.
    NoReg,
}

/// A type expression: base type with pointer stars and array dims.
#[derive(Debug, Clone, PartialEq)]
pub struct Ty {
    /// Pointer-star count (reference `PTR_STARS_NUM` limit: HolyC 4,
    /// ZealC 3 — checked in `PrsType`, `Compiler/PrsVar.HC`:305–312).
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
    /// Function-pointer type `(*)(params)` with its own star count
    /// (`PrsType`, `Compiler/PrsVar.HC`:322–334).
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
    /// `...` variadic terminator (`PrsDotDotDot`, `Compiler/PrsVar.HC`:
    /// 381–410 synthesizes `argc`/`argv[]` members; M2 materializes them).
    pub variadic: bool,
    /// Source span (from `(` to `)`).
    pub span: Span,
}

/// One declarator: parameter, class member, or variable.
///
/// A single type covers all three list contexts because the reference
/// parses them with one routine (`PrsVarLst`, `Compiler/PrsVar.HC`:413):
/// parameters forbid array dims (ID 31), variables and members carry
/// them, and the `=expr` tail serves both as a parameter default
/// (`Doc/HolyC.DD`: "Default args don't have to be on the end") and a
/// variable initializer.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    /// Declared type (includes stars).
    pub ty: Ty,
    /// Name; `None` is the reference's `_anon_` slot (empty
    /// default-arg position or anonymous member).
    pub name: Option<Ident>,
    /// Array dimensions (empty for parameters — ID 31 — and scalars).
    pub dims: Vec<ArrayDim>,
    /// `=expr` tail: initializer for variables/members, default argument
    /// for parameters.
    pub init: Option<Expr>,
    /// Register placement.
    pub reg: RegSpec,
    /// `static` local-variable flag (`PRS1B_STATIC_LOCAL_VAR`,
    /// `Compiler/PrsVar.HC`:503–507); false for parameters, members and
    /// non-static variables.
    pub static_: bool,
    /// Source span.
    pub span: Span,
}

/// Function declaration flags (reference `FSF_*`,
/// `Compiler/PrsStmt.HC`:1067–1088, `Doc/HolyC.DD` function flags).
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
    /// Binding mode (`extern`/`import`/… family; `Plain` for definitions).
    pub bind: BindKind,
    /// System-sym target for `_extern`/`_import` (the *different* name).
    pub target: Option<Ident>,
    /// `_intern` opcode value.
    pub opcode: Option<Expr>,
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
/// (`U0 (*derive)(CMathODE *o,...)`, `Kernel/KernelA.HH`:281) — there is
/// no separate member-function declaration in the reference grammar, so a
/// function member is [`ClassMember::Var`] whose [`Param::ty`] base is
/// [`TyBase::FunPtr`].
#[derive(Debug, Clone, PartialEq)]
pub enum ClassMember {
    /// Variable member (or fun-pointer member — see above).
    Var(Param),
    /// `$$=expr;` explicit member offset (`Compiler/PrsVar.HC`:430–448).
    Offset(Expr),
    /// Anonymous nested union member (`Compiler/PrsVar.HC`:530–533 — the
    /// union shares the enclosing class's offset base).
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

/// A class or union declaration (`PrsClass`, dispatched from
/// `Compiler/PrsStmt.HC`:1143–1156).
#[derive(Debug, Clone, PartialEq)]
pub struct ClassDecl {
    /// `class` or `union`.
    pub kind: ClassKind,
    /// Class name.
    pub name: Ident,
    /// Members in declaration order.
    pub members: Vec<ClassMember>,
    /// Variables of this class declared right after the body
    /// (`class Foo {...} a, b;` — the reference continues into
    /// `PrsGlblVarLst`, `Compiler/PrsStmt.HC`:1148–1153).
    pub tail_vars: Vec<Param>,
    /// Source span.
    pub span: Span,
}

/// A statement or declaration — the single funnel, mirroring the
/// reference's `PrsStmt` dispatch (`Compiler/PrsStmt.HC`:904–1230).
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    /// `{ stmts }` (trailing `,` continues the statement list, the
    /// reference's block loop).
    Block(Block),
    /// Expression statement.
    Expr {
        /// The expression.
        expr: Expr,
        /// Source span.
        span: Span,
    },
    /// `if (expr) stmt [else stmt]` — no `else if` sugar exists
    /// (`Doc/HolyC.DD`).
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
    /// `do stmt while (expr);` — trailing `;` required
    /// (`Compiler/PrsStmt.HC`:526).
    DoWhile {
        /// Body (single statement).
        body: Box<Stmt>,
        /// Condition.
        cond: Expr,
        /// Source span.
        span: Span,
    },
    /// `for (init; cond; update) stmt` — init/update are *statements*
    /// (`PrsFor`, `Compiler/PrsStmt.HC`:529–577); `cond` is an expression
    /// that may be empty (`for (;;)`).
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
    /// `lock stmt` — a *single* statement, braces not required
    /// (`Compiler/PrsStmt.HC`:965–968).
    Lock {
        /// Locked statement.
        body: Box<Stmt>,
        /// Source span.
        span: Span,
    },
    /// `try stmt catch stmt` (`PrsTryBlk`).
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
    /// `label:` or `label: stmt` (unknown-identifier label path,
    /// `Compiler/PrsStmt.HC`:1190–1210; a following `:` is required for
    /// the label reading — otherwise `"Undefined identifier at "`). The
    /// reference records the label and continues the statement loop
    /// (flat, not nested), so [`Self::Label::stmt`] is always `None` at
    /// M1; the field is reserved for M2 desugaring of `goto` targets.
    Label {
        /// Label name.
        label: Ident,
        /// Labeled statement; `None` when the label stands alone.
        stmt: Option<Box<Stmt>>,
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
    /// Binding keyword.
    pub kind: BindKind,
    /// System sym for `_extern`/`_import` (must start with `_`;
    /// `Compiler/PrsStmt.HC`:1001/1015).
    pub target: Option<Ident>,
    /// `_intern` opcode expression.
    pub opcode: Option<Expr>,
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
    /// `extern class Foo {...};` forward/extern class form
    /// (`Compiler/PrsStmt.HC`:1030–1035 — no var list follows).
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
    /// The switch value: `Some` for `switch (expr)`, `None` for the
    /// unbound `switch [expr]` form (`Compiler/PrsStmt.HC`:584–591).
    pub value: Expr,
    /// `true` for the unbound `switch [expr]` form (no range check).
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
    /// `case value:` or `case lo...hi:` (the range form uses `TK_ELLIPSIS`
    /// only — `..` is *not* accepted between case values,
    /// `Compiler/PrsStmt.HC`:698–716).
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
    /// previous value (`Demo/NullCase.HC`); the counter semantics are M2.
    NullCase {
        /// Statements until the next label/`}`.
        stmts: Vec<Stmt>,
        /// Source span.
        span: Span,
    },
    /// `default:` (keyword spelling `default`; `dft` is not accepted —
    /// ZealC-audit U5).
    Default {
        /// Statements until the next label/`}`.
        stmts: Vec<Stmt>,
        /// Source span.
        span: Span,
    },
    /// `start:` front-porch group (`Demo/SubSwitch.HC`).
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
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// Literal.
    Lit(ExprLit),
    /// Identifier / function reference.
    Ident(Ident),
    /// `$$` — instruction address in expressions, member offset in class
    /// definitions (`Compiler/PrsExp.HC`:705–720).
    Dollar {
        /// Source span.
        span: Span,
    },
    /// `defined(X)` / `defined X` — the reference consumes all consecutive
    /// `(`, then *exactly one* token (non-identifier subjects fold to
    /// FALSE without error), then one `)` per `(`
    /// (`Compiler/PrsExp.HC`:936–955).
    Defined {
        /// Subject name; `None` when the subject token was not an
        /// identifier (folds to FALSE in M2).
        name: Option<Ident>,
        /// Source span.
        span: Span,
    },
    /// `sizeof X` / `sizeof(X)` / `sizeof X.y*` — the operand is a
    /// type/member *path* (`PrsSizeOf`, `Compiler/PrsExp.HC`:303–350:
    /// identifier, optional `.member` chain, optional trailing `*`s);
    /// arbitrary expressions are not accepted.
    SizeOf {
        /// Operand path (rooted at an [`Expr::Ident`], extended with
        /// [`Expr::Member`] links).
        target: Box<Expr>,
        /// Trailing star count (pointer size).
        stars: u8,
        /// Source span.
        span: Span,
    },
    /// `offset(X.y.z)` — member path offset (`PrsOffsetOf`,
    /// `Compiler/PrsExp.HC`:353–380: identifier, then at least one
    /// `.member` link; M2 resolves the offset).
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
    /// Binary operation (precedence per the reference table,
    /// `Compiler/CInit.HC`:287–312).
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
    /// char-const head (`"fmt", a, b;`, `'\n';`). The reference parses a
    /// statement-led `TK_STR`/`TK_CHAR_CONST` through
    /// `PrsFunCall(cc, NULL, …)` (`Compiler/PrsStmt.HC`:1201–1203;
    /// `Compiler/PrsExp.HC`:393–411): the head is the format (the first
    /// argument), the rest form a comma-separated list terminated by `;`
    /// (`needs_right_paren=FALSE`, the `is_print` variadic loop at
    /// `PrsExp.HC`:492–510). An **empty-string head** is the variable-format
    /// marker (`if (!*cc->cur_str) Lex(cc);`, `PrsExp.HC`:404–406): it is
    /// consumed and the *next* expression is the format (`"" print_str,*q;`
    /// — note the absent comma between `""` and `print_str`). M1 resolves
    /// that marker into `ImplicitCall::fmt` so the argument list is
    /// uniform; whether the call becomes `Print` or `PutChars` is M2 sema.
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
    /// IR emission are M2 (the reference's `PrsVarInit2`,
    /// `Compiler/PrsVar.HC`:123–205). Only appears in declaration
    /// initializer position, never as a standalone expression.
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
    /// Postfix typecast `expr(T)` — the *only* cast form
    /// (`Doc/HolyC.DD`: "Type casting is postfix"; the prefix form raises
    /// catalog ID 10, `"Use TempleOS postfix typecasting at "`,
    /// `Compiler/PrsExp.HC`:728–731).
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

/// Prefix unary operators (`Compiler/PrsExp.HC`:593–660; `+` is accepted
/// as a no-op at `Compiler/PrsExp.HC`:745).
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

/// Binary operators (`Compiler/CInit.HC` `binary_ops`; precedence in
/// `parser::expr`).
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
    /// `` ` `` power (right-associative, shares PREC_EXP with shifts).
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

/// Assignment operators (right-associative, PREC_ASSIGN).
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
