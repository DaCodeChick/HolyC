// SPDX-License-Identifier: AGPL-3.0-only
//! The diagnostic registry: every diagnostic this compiler can emit, defined
//! once.
//!
//! [`DiagId`] is a typed enumeration of diagnostic conditions. It is the
//! single source of truth for a diagnostic's stable code, governance class,
//! severity, message, and the language condition that triggers it — emitters
//! reference a variant, so there are no hand-maintained numeric constants that
//! can drift out of sync (see `AGENTS.md`, Design principles).
//!
//! # Messages are ours
//!
//! Diagnostic text is original and informative. It deliberately does **not**
//! reproduce any reference compiler's wording, punctuation, or trailing
//! whitespace; conformance asserts diagnostic *identity, condition, severity,
//! and span*, never message text. Historical reference wording and source
//! citations live in the research corpus, not here.
//!
//! # Restrictions vs. limitations
//!
//! Each rejection is one of:
//!
//! - a **language restriction** — HolyC genuinely lacks the construct (no
//!   ternary, no `continue`, no function-like `#define`); or
//! - an **implementation limitation** — a feature this compiler has not
//!   implemented yet (marked as such on the variant).
//!
//! A reference-implementation limitation is never adopted as a language rule
//! without an explicit decision; the variants below record which is which.
//!
//! # Retired codes
//!
//! A retired diagnostic's code is **reserved**, never reassigned or reused:
//!
//! - `HC-D009` (`OffsetNeedsMember`) — retired as a duplicate of the emitted
//!   `OffsetNeedsDotMember` (`HC-D062`) condition; code 9 stays unused.
//! - `HC-D016` (`ExpectSystemLabel`) — retired as a duplicate of the emitted
//!   `ExpectedSystemSymbol` (`HC-D057`) condition; code 16 stays unused.
//! - Language code 33 — moved to the Compiler class as `HC-C033`
//!   (`StaticUnionUnsupported`); the Language number stays unused.
//! - `HC-C011` (`DuplicateMember`) — allocated briefly during the M3
//!   session, then reclassified to the Language class as `HC-D070` (the
//!   duplicate-member restriction is a language rule, not an
//!   implementation limitation); the Compiler number stays unused.
//! - Language codes 67/68 (return-value warnings) — retired as invented
//!   conditions: the language defines no return-value diagnostic for a
//!   function that completes without returning, or returns a value from
//!   a no-value function. The numbers stay unused.
//!
//! The registry tests pin the reserved numbers so density cannot silently
//! absorb them.

use crate::diag::{DiagnosticClass, Severity};

/// A typed diagnostic identity.
///
/// Each variant is one diagnostic condition. The discriminant is an internal
/// ordinal; the externally visible code is [`DiagId::code`] combined with
/// [`DiagId::class`] (rendered [`DiagId::formatted`], e.g. `HC-D021`). Codes
/// are stable: once assigned, a variant's code never changes meaning.
///
/// [`DiagnosticClass`]: crate::diag::DiagnosticClass
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u16)]
#[non_exhaustive]
pub enum DiagId {
    // ---- D-class: lexical ----
    /// Identifier exceeds the maximum length.
    IdentTooLong,
    /// Character constant exceeds the supported size.
    CharConstTooLong,

    // ---- D-class: expression / statement / declaration conditions ----
    /// Assignment left-hand side is not assignable.
    NotAssignable,
    /// `&` applied to a non-addressable expression.
    NotAddressable,
    /// Indexing applied to a scalar.
    NotIndexable,
    /// `sizeof`/`offset` operand is not a class type.
    NotAClass,
    /// Unknown class member.
    UnknownMember,
    /// `sizeof` applied to something without a defined size.
    SizeUndefined,
    // Language code 9 (`OffsetNeedsMember`) is retired — it duplicated the
    // emitted `OffsetNeedsDotMember` (`HC-D062`) condition; the number
    // stays reserved and unused.
    /// C-style prefix cast used instead of the postfix form.
    PrefixCast,
    /// `&` applied to an extern function.
    AddrOfExternFun,
    /// Forward-reference violation.
    IllegalForwardRef,
    /// Variadic-family call missing its format header.
    MissingFormatHeader,
    /// A reserved or unfinished construct was used.
    FeatureNotImplemented,
    /// More than one base class on a class declaration.
    MultipleBaseClasses,
    /// `import` is not needed in this compile mode.
    ImportNotNeeded,
    /// Data-heap global initialization in AOT mode.
    GlobalDataHeapAot,
    /// Switch case range is invalid.
    SwitchRangeInvalid,
    /// Duplicate case value in a switch.
    DuplicateCase,
    /// `start:` group without a matching `end:`.
    MissingSwitchEnd,
    /// `try` without `catch`.
    MissingCatch,
    /// Kernel try-helper (`SysTry`/`SysUntry`) misuse.
    MissingSysTryHeader,
    /// `break` outside a loop or switch.
    BreakNotAllowed,
    /// `return` with a value outside a function.
    ReturnValueOutsideFun,
    /// Duplicate label.
    DuplicateLabel,
    /// Label at global scope.
    LabelAtGlobalScope,
    /// `goto` to an undefined label.
    UndefinedLabel,
    /// A global-only statement appears inside a function.
    NotAllowedInFun,
    /// Array-typed function parameter.
    ArrayParameter,
    /// Invalid (non-constant) array dimension.
    InvalidArraySize,
    /// Pointer depth exceeds the dialect limit.
    PointerTooDeep,
    /// `static union` declaration (implementation limitation).
    StaticUnionUnsupported,
    /// Missing or unknown type name.
    ExpectedType,
    /// Duplicate global definition.
    Redefinition,

    // ---- D-class: assembler directives ----
    /// `ORG` inside a function asm block.
    OrgInFunAsm,
    /// Second `ORG` directive.
    MultipleOrg,
    /// `ORG` not first in its block.
    OrgNotFirst,
    /// `ALIGN` inside a function asm block.
    AlignInFunAsm,
    /// `ALIGN` that is not a power of two.
    AlignNotPowerOfTwo,
    /// `ALIGN` exceeding the compile-mode limit.
    AlignTooLarge,

    // ---- D-class: syntax / punctuation ----
    /// Unterminated `(`.
    MissingRParen,
    /// Missing `,` in a list.
    ExpectedComma,
    /// Statement not terminated by `;`.
    MissingSemi,
    /// Missing `:` on case/default/label.
    ExpectedColon,
    /// Missing `(`.
    ExpectedLParen,
    /// An identifier was required but absent.
    ExpectedIdentifier,
    /// Unterminated `[`.
    MissingRBrack,
    /// Missing `{`.
    ExpectedLBrace,
    /// Unterminated `{`.
    MissingRBrace,
    /// Function-pointer declarator missing `)`.
    ExpectedRParen,
    /// No expression where one is required.
    MissingExpression,
    /// `do` without its `while`.
    MissingWhile,
    /// Member-offset setter missing `=`.
    ExpectedEquals,
    /// Switch subject missing `(` or `[`.
    ExpectedSwitchHeader,
    /// Function-pointer declarator missing `*`.
    ExpectedStar,
    /// `_extern`/`_import` target is not a system symbol.
    ExpectedSystemSymbol,
    /// Undefined identifier in statement position.
    UndefinedIdentifier,
    /// Bare asm opcode outside an asm block.
    AsmOpcodeOutsideBlock,
    /// Function-like `#define` (a language restriction: HolyC has none).
    FunctionMacroDefine,
    /// `#assert` expression not true.
    AssertFailed,
    /// `offset(X)` operand missing a `.member` link.
    OffsetNeedsDotMember,
    /// `sizeof`/`offset` operand does not start with a type/class name.
    SizeOfOperandNotType,
    /// `sizeof`/`offset` member path missing the member name.
    SizeOfMemberMissing,
    /// Call argument count does not match the declaration.
    CallArgumentCount,
    /// Local variable declared but never referenced (suppressible with
    /// `no_warn`).
    UnusedLocalVariable,
    /// Definition of a symbol declared `import`.
    DefineImportedSymbol,

    // ---- T-class: target/capability ----
    /// A `$$` address value patched at function granularity because
    /// site-precise patching is unavailable for the construct.
    DollarAddressConstrained,
    /// `lock{}` applies no LOCK prefixes on this target; the body's
    /// semantics are unchanged (HC-STM-16, F18).
    LockCapabilityGated,

    // ---- C-class: compiler-original ----
    /// An `#include` target could not be opened.
    IncludeOpen,
    /// `#include` nesting exceeded the configured limit.
    IncludeDepthExceeded,
    /// `#define` expansion chain exceeded the configured limit.
    DefineDepthExceeded,
    /// `#exe` is not supported by this compiler.
    ExeUnsupported,
    /// `offset()` in a constant expression is not supported.
    ConstOffsetUnsupported,
    /// Recursive-construct nesting exceeded the compiler's implementation
    /// limit (stack-overflow guard).
    NestingTooDeep,
    /// The structural depth of a constructed expression tree exceeded the
    /// compiler's implementation limit (destruction/recursion guard for the
    /// AST — distinct from [`DiagId::NestingTooDeep`], which bounds the
    /// parser's *recursion* depth; see [`CompilerOptions::max_ast_depth`]).
    ///
    /// [`CompilerOptions::max_ast_depth`]: crate::dialect::CompilerOptions::max_ast_depth
    AstDepthExceeded,
    /// Class layout size computation overflowed the representable range
    /// (implementation limitation).
    ClassLayoutOverflow,
    /// A class type contains a value of itself, so its packed layout is
    /// not finite (implementation limitation).
    RecursiveClassLayout,
    /// A constant-expression position cannot be resolved at compile
    /// time (M3 lowering: the three-way const-eval outcome — an
    /// unresolved or erroneous constant is diagnosed, never fabricated).
    UnresolvedConstant,
    /// A class member re-declares a member name already present in the
    /// class or its base (`HC-D070`): a language rule — the reference
    /// compiler raises the same condition. The `pad` and `reserved`
    /// identifiers are exempt: repeated declarations of either are the
    /// layout-control idiom, and both names remain ordinary identifiers.
    DuplicateMember,
    /// A brace-list initializer on a local (automatic-storage) variable
    /// (`HC-D071`): a language rule — brace-list initialization is a
    /// static-storage form (globals, statics, class members); the
    /// reference compiler's local-declaration lane parses the
    /// initializer as a single expression, and `{` is not an expression
    /// token in either reference parser.
    LocalInitList,
    /// An initializer list whose item count does not match the declared
    /// aggregate (`HC-D072`): a language rule — the reference compiler
    /// consumes exactly the declared element count and rejects any
    /// remainder, so a mismatch is an error rather than a silently
    /// truncated or zero-filled initialization.
    InitializerCountMismatch,
    /// A `goto` targeting a label defined inside a *deeper* protected
    /// region than the `goto` site (`HC-D073`): jumping into a region
    /// whose handler is not installed on the path would desynchronize
    /// the handler stack from the region analysis (the target's exit
    /// edges would untry handlers that were never installed there), so
    /// the jump is rejected. Jumping *out* (or level) is sound: the
    /// lowering untries the regions the `goto` exits.
    GotoIntoProtectedRegion,
    /// An expression's semantic resolution is missing during MIR
    /// lowering — an internal invariant violation, reported as a
    /// controlled failure (implementation limitation).
    LoweringUnresolved,
    /// A call to a user-declared variadic external function: the
    /// platform C variadic ABI is not materialized, so the call is
    /// explicitly rejected rather than passed the hidden host shape
    /// (implementation limitation; owner ruling).
    VariadicExternAbi,
    /// A variadic call supplies more arguments than the hidden argv
    /// vector can hold (implementation limitation).
    VariadicArgOverflow,
    /// An indirect call whose callee type does not resolve to a
    /// function-pointer signature: the ABI cannot be derived, so the
    /// call is rejected rather than guessed (implementation
    /// limitation).
    IndirectCallSignature,
}

// One table defines each diagnostic's stable code, class, severity, message,
// and triggering condition. The enum variants and every accessor below are
// generated from it, so the registry cannot drift out of sync.
macro_rules! diagnostics {
    ($( $variant:ident => code $code:expr, class $class:ident, severity $sev:ident,
        message $msg:literal, condition $cond:literal ; )*) => {
        impl DiagId {
            /// Every diagnostic in the registry, in declaration order.
            pub const ALL: &'static [DiagId] = &[ $( Self::$variant, )* ];

            /// The stable, class-local numeric code. Combined with
            /// [`DiagId::class`] it forms the externally visible identifier.
            #[must_use]
            pub const fn code(self) -> u16 {
                match self { $( Self::$variant => $code, )* }
            }

            /// The governance class of this diagnostic.
            #[must_use]
            pub const fn class(self) -> DiagnosticClass {
                match self { $( Self::$variant => DiagnosticClass::$class, )* }
            }

            /// Whether this diagnostic stops the build or annotates it.
            #[must_use]
            pub const fn severity(self) -> Severity {
                match self { $( Self::$variant => Severity::$sev, )* }
            }

            /// The original, informative diagnostic message. `{}` placeholders
            /// are filled left-to-right from the diagnostic's arguments (surplus
            /// placeholders stay literal); the location is appended by the
            /// renderer, never baked into the message.
            #[must_use]
            pub const fn message(self) -> &'static str {
                match self { $( Self::$variant => $msg, )* }
            }

            /// The language condition that triggers this diagnostic.
            #[must_use]
            pub const fn condition(self) -> &'static str {
                match self { $( Self::$variant => $cond, )* }
            }

            /// The stable externally visible code, e.g. `HC-D021` or `HC-C001`.
            #[must_use]
            pub fn formatted(self) -> String {
                format!("HC-{}{:03}", self.class().tag(), self.code())
            }
        }
    };
}

diagnostics! {
    // ---- D-class: lexical (HC-D001…) ----
    IdentTooLong => code 1, class Language, severity Error,
        message "identifier is too long",
        condition "identifier exceeds the maximum length";
    CharConstTooLong => code 2, class Language, severity Error,
        message "character constant is too long",
        condition "character constant exceeds the supported size";
    NotAssignable => code 3, class Language, severity Error,
        message "expression is not assignable",
        condition "assignment left-hand side is not an lvalue";
    NotAddressable => code 4, class Language, severity Error,
        message "operand of '&' is not addressable",
        condition "'&' applied to a non-addressable expression";
    NotIndexable => code 5, class Language, severity Error,
        message "operand of '[]' is not an array or pointer",
        condition "indexing applied to a scalar";
    NotAClass => code 6, class Language, severity Error,
        message "expected a class type",
        condition "a class context (sizeof/offset operand, base class, or member access) received a non-class operand";
    UnknownMember => code 7, class Language, severity Error,
        message "class has no such member",
        condition "unknown class member";
    SizeUndefined => code 8, class Language, severity Error,
        message "sizeof does not apply here: the size is not defined",
        condition "sizeof of something without a defined size";
    // Language code 9 (`OffsetNeedsMember`) is retired — it duplicated the
    // emitted `OffsetNeedsDotMember` (code 62) condition; the number stays
    // reserved and unused.
    PrefixCast => code 10, class Language, severity Error,
        message "use a postfix cast: write `value (Type)` rather than `(Type)value`",
        condition "C-style prefix cast used instead of the postfix form";
    AddrOfExternFun => code 11, class Language, severity Error,
        message "cannot take the address of an extern function",
        condition "'&' applied to an extern function";
    IllegalForwardRef => code 12, class Language, severity Error,
        message "invalid forward reference",
        condition "forward-reference violation";
    MissingFormatHeader => code 13, class Language, severity Error,
        message "call is missing its format-string header",
        condition "variadic-family call without the required header";
    FeatureNotImplemented => code 14, class Language, severity Error,
        message "this language feature is not implemented",
        condition "reserved or unfinished construct";
    MultipleBaseClasses => code 15, class Language, severity Error,
        message "a class can have at most one base class",
        condition "more than one base class on a class declaration";
    // Language code 16 (`ExpectSystemLabel`) is retired — it duplicated the
    // emitted `ExpectedSystemSymbol` (code 57) condition; the number stays
    // reserved and unused.
    ImportNotNeeded => code 17, class Language, severity Error,
        message "import is not needed in this compile mode",
        condition "import used in JIT mode";
    GlobalDataHeapAot => code 18, class Language, severity Error,
        message "a data-heap global cannot be initialized in AOT mode",
        condition "data-heap global initialization in AOT mode";
    SwitchRangeInvalid => code 19, class Language, severity Error,
        message "switch case range is invalid",
        condition "case span too large or lower bound above upper bound";
    DuplicateCase => code 20, class Language, severity Error,
        message "duplicate case value in switch",
        condition "repeated case value";
    MissingSwitchEnd => code 21, class Language, severity Error,
        message "switch 'start:' group is missing its 'end:'",
        condition "start: group without a matching end:";
    MissingCatch => code 22, class Language, severity Error,
        message "try block is missing its catch block",
        condition "try without catch";
    MissingSysTryHeader => code 23, class Language, severity Error,
        message "SysTry()/SysUntry() require the standard header form",
        condition "kernel try-helper misuse";
    BreakNotAllowed => code 24, class Language, severity Error,
        message "'break' is only valid inside a loop or switch",
        condition "break outside a loop or switch";
    ReturnValueOutsideFun => code 25, class Language, severity Error,
        message "cannot return a value outside a function",
        condition "return with a value at file scope";
    DuplicateLabel => code 26, class Language, severity Error,
        message "duplicate label",
        condition "duplicate goto label";
    LabelAtGlobalScope => code 27, class Language, severity Error,
        message "label is not allowed at global scope",
        condition "label declared outside a function body";
    UndefinedLabel => code 28, class Language, severity Error,
        message "goto target label is undefined",
        condition "goto to a missing label";
    NotAllowedInFun => code 29, class Language, severity Error,
        message "this declaration is not allowed inside a function",
        condition "global-only statement inside a function";
    ArrayParameter => code 30, class Language, severity Error,
        message "a parameter cannot be an array",
        condition "array-typed function parameter";
    InvalidArraySize => code 31, class Language, severity Error,
        message "array dimension must be a compile-time constant",
        condition "non-constant or invalid array dimension";
    PointerTooDeep => code 32, class Language, severity Error,
        message "pointer has too many levels",
        condition "pointer depth exceeds the dialect limit";
    ExpectedType => code 34, class Language, severity Error,
        message "expected a type name",
        condition "missing or unknown type name";
    Redefinition => code 35, class Language, severity Error,
        message "symbol is already defined",
        condition "duplicate global definition";
    OrgInFunAsm => code 36, class Language, severity Error,
        message "ORG is not allowed in a function asm block",
        condition "ORG directive in a function asm block";
    MultipleOrg => code 37, class Language, severity Error,
        message "only one ORG directive is allowed",
        condition "second ORG directive";
    OrgNotFirst => code 38, class Language, severity Error,
        message "ORG must be the first directive in its block",
        condition "ORG directive not first in its block";
    AlignInFunAsm => code 39, class Language, severity Error,
        message "ALIGN is not allowed in a function asm block",
        condition "ALIGN directive in a function asm block";
    AlignNotPowerOfTwo => code 40, class Language, severity Error,
        message "ALIGN must be a power of two",
        condition "ALIGN that is not a power of two";
    AlignTooLarge => code 41, class Language, severity Error,
        message "ALIGN is too large for this compile mode",
        condition "ALIGN exceeding the compile-mode limit";
    MissingRParen => code 42, class Language, severity Error,
        message "missing ')'",
        condition "unterminated parenthesized expression, call, or control header";
    ExpectedComma => code 43, class Language, severity Error,
        message "expected ','",
        condition "missing comma in an argument or statement list";
    MissingSemi => code 44, class Language, severity Error,
        message "missing ';'",
        condition "statement not terminated by ';'";
    ExpectedColon => code 45, class Language, severity Error,
        message "expected ':'",
        condition "missing ':' on case/default/label/start/end";
    ExpectedLParen => code 46, class Language, severity Error,
        message "expected '('",
        condition "control keyword or function-pointer type without '('";
    ExpectedIdentifier => code 47, class Language, severity Error,
        message "expected an identifier",
        condition "identifier required but absent";
    MissingRBrack => code 48, class Language, severity Error,
        message "missing ']'",
        condition "unterminated array dimension or subscript";
    ExpectedLBrace => code 49, class Language, severity Error,
        message "expected '{'",
        condition "block, aggregate initializer, or switch body without '{'";
    MissingRBrace => code 50, class Language, severity Error,
        message "missing '}'",
        condition "unterminated block, aggregate initializer, or switch body";
    ExpectedRParen => code 51, class Language, severity Error,
        message "expected ')' in function-pointer declarator",
        condition "function-pointer declarator missing ')'";
    MissingExpression => code 52, class Language, severity Error,
        message "expected an expression",
        condition "expression position holding no expression";
    MissingWhile => code 53, class Language, severity Error,
        message "do requires a matching while",
        condition "do..while without its while clause";
    ExpectedEquals => code 54, class Language, severity Error,
        message "expected '=' after a member offset",
        condition "class member-offset setter without '='";
    ExpectedSwitchHeader => code 55, class Language, severity Error,
        message "switch expects '(' or '['",
        condition "switch subject without '(' or '['";
    ExpectedStar => code 56, class Language, severity Error,
        message "function-pointer declarator expects '*'",
        condition "function-pointer declarator '(*' missing the '*'";
    ExpectedSystemSymbol => code 57, class Language, severity Error,
        message "_extern/_import requires a system symbol",
        condition "_extern/_import target is not a system symbol";
    UndefinedIdentifier => code 58, class Language, severity Error,
        message "undefined identifier",
        condition "identifier does not resolve to a known symbol (constant-expression subject, no_warn target)";
    AsmOpcodeOutsideBlock => code 59, class Language, severity Error,
        message "asm opcodes must appear inside an asm block",
        condition "bare asm opcode keyword outside an asm block";
    FunctionMacroDefine => code 60, class Language, severity Error,
        message "function-like #define macros are not supported",
        condition "function-like #define form (a language restriction: HolyC has none)";
    AssertFailed => code 61, class Language, severity Warning,
        message "assertion failed",
        condition "#assert expression not true";
    OffsetNeedsDotMember => code 62, class Language, severity Error,
        message "offset() requires a '.member' access",
        condition "offset() operand path without a '.member' link";
    SizeOfOperandNotType => code 63, class Language, severity Error,
        message "sizeof/offset expects a type or class name",
        condition "sizeof/offset operand does not start with an identifier";
    SizeOfMemberMissing => code 64, class Language, severity Error,
        message "expected a member name after '.'",
        condition "sizeof/offset member path without an identifier after '.'";
    CallArgumentCount => code 65, class Language, severity Error,
        message "call argument count does not match the declaration",
        condition "call supplies too few arguments for the required parameters or more arguments than the declaration accepts";
    UnusedLocalVariable => code 66, class Language, severity Warning,
        message "unused local variable",
        condition "local variable is declared but never referenced (suppressible with no_warn)";
    DefineImportedSymbol => code 69, class Language, severity Error,
        message "cannot define a symbol that was declared import",
        condition "a symbol declared import is later defined in this unit";
    DuplicateMember => code 70, class Language, severity Error,
        message "duplicate class member {}",
        condition "a class member re-declares a member name already present in the class or its base — a language rule (the reference compiler raises it); the `pad` and `reserved` identifiers are exempt (repeated declarations are the layout-control idiom — both names stay ordinary identifiers)";
    LocalInitList => code 71, class Language, severity Error,
        message "a brace-list initializer is a static-storage form; a local variable's initializer is a single expression",
        condition "brace-list initializer on an automatic-storage (non-static) local variable — a language rule (brace lists are the global/static/class-member form; the reference parsers accept a single expression there)";
    InitializerCountMismatch => code 72, class Language, severity Error,
        message "initializer list supplies {} item(s); the declared aggregate holds {}",
        condition "an initializer list's item count differs from the declared aggregate's element count (too many or too few — a language rule: the reference compiler consumes exactly the declared count)";
    GotoIntoProtectedRegion => code 73, class Language, severity Error,
        message "goto cannot jump into a protected region",
        condition "a goto targeting a label defined inside a try body the goto site is not protected by (handler-stack synchronization rule: the target's exit edges would untry handlers the jump never installed)";

    // ---- C-class: compiler-original (HC-C001…) ----
    IncludeOpen => code 1, class Compiler, severity Error,
        message "cannot open include file",
        condition "#include target could not be read";
    IncludeDepthExceeded => code 2, class Compiler, severity Error,
        message "maximum include depth exceeded",
        condition "#include nesting exceeded the configured limit";
    DefineDepthExceeded => code 3, class Compiler, severity Error,
        message "maximum #define expansion depth exceeded",
        condition "#define expansion chain exceeded the configured limit";
    ExeUnsupported => code 4, class Compiler, severity Error,
        message "#exe is not supported by this compiler",
        condition "#exe encountered (implementation limitation)";
    ConstOffsetUnsupported => code 5, class Compiler, severity Error,
        message "offset() in a constant expression is not supported",
        condition "offset() inside a constant expression (implementation limitation)";
    NestingTooDeep => code 6, class Compiler, severity Error,
        message "nesting too deep in {} (limit {})",
        condition "recursive construct nesting exceeded the compiler implementation limit";
    AstDepthExceeded => code 7, class Compiler, severity Error,
        message "expression structure too deep in {} (limit {})",
        condition "expression tree structural depth exceeded the compiler implementation limit";
    ClassLayoutOverflow => code 8, class Compiler, severity Error,
        message "class layout size computation overflowed",
        condition "class or array size computation exceeded the representable range (implementation limitation)";
    RecursiveClassLayout => code 9, class Compiler, severity Error,
        message "class type contains itself; its layout is not finite",
        condition "recursive class member layout (implementation limitation)";
    UnresolvedConstant => code 10, class Compiler, severity Error,
        message "constant expression could not be resolved",
        condition "a constant-expression position cannot be resolved at compile time (M3 const-eval)";
    // Code 11 is retired: it carried `DuplicateMember` briefly during
    // the M3 session before the condition was correctly classified as a
    // language rule (it is now `HC-D070`). The Compiler number stays
    // unused — never reassigned, never reused.
    // Code 33 keeps its number from the original catalogue placement;
    // the condition was never emitted, so no `HC-D033` code ever became
    // externally visible. Static unions are a language construct this
    // compiler does not implement yet — an implementation limitation,
    // not a language restriction.
    StaticUnionUnsupported => code 33, class Compiler, severity Error,
        message "static unions are not supported by this compiler",
        condition "static inline union variable declaration (implementation limitation)";
    LoweringUnresolved => code 12, class Compiler, severity Error,
        message "expression could not be resolved during lowering",
        condition "an expression's semantic resolution or a lowering internal invariant is missing — a controlled failure (the build fails on this diagnostic; the placeholder value never reaches a successful build)";
    VariadicExternAbi => code 13, class Compiler, severity Error,
        message "using the variadic external function {} is not supported",
        condition "a call to, or the address materialization of, a user-declared variadic external function — the platform C variadic ABI is not materialized (owner ruling: genuine C variadics are explicitly rejected, never passed the hidden argc/argv shape); taking the address and calling through a pointer is the same use and is rejected at the address site; the embedder host services use the documented host convention";
    VariadicArgOverflow => code 14, class Compiler, severity Error,
        message "too many arguments for a variadic call (limit {})",
        condition "the supplied argument count exceeds the hidden argv vector capacity (implementation limitation — the vector is a fixed-size frame slot)";
    IndirectCallSignature => code 15, class Compiler, severity Error,
        message "indirect call target has no resolvable signature",
        condition "an indirect call whose callee type does not resolve to a function-pointer signature — the ABI cannot be derived, so the call is rejected rather than guessed (implementation limitation)";

    // ---- T-class: target/capability (HC-T001…) ----
    DollarAddressConstrained => code 1, class Target, severity Warning,
        message "'$$' address patch is function-granular on this target",
        condition "'$$' used as a value where the patch-point mechanism resolves to the enclosing function's address rather than the exact use-site offset (capability-constrained; never silent)";
    LockCapabilityGated => code 2, class Target, severity Warning,
        message "`lock{}` applies no LOCK prefixes on this target; semantics unchanged",
        condition "a `lock{}` block was compiled on a target without the LOCK-prefix capability (HC-STM-16/F18); the body is compiled with its ordinary semantics — the prefix class is x86-specific and this backend never emits it, and a generic mutex is never substituted";
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every D-class code is unique within its class and dense from 1.
    #[test]
    fn language_codes_are_dense_and_unique() {
        let language: Vec<DiagId> = DiagId::ALL
            .iter()
            .copied()
            .filter(|v| v.class() == DiagnosticClass::Language)
            .collect();
        let mut codes: Vec<u16> = language.iter().map(|v| v.code()).collect();
        codes.sort_unstable();
        let n = codes.len();
        codes.dedup();
        assert_eq!(codes.len(), n, "duplicate Language code");
        // Dense from 1, except deliberately reserved numbers:
        // - code 9 (`OffsetNeedsMember`) is **retired**: it duplicated the
        //   condition of `OffsetNeedsDotMember` (code 62, the emitted one).
        // - code 16 (`ExpectSystemLabel`) is **retired**: it duplicated the
        //   condition of `ExpectedSystemSymbol` (code 57, the emitted one).
        //   Retired codes keep their number — never reassigned, never reused.
        // - code 33 moved to the Compiler class (`StaticUnionUnsupported` —
        //   an implementation limitation, not a language restriction); its
        //   number stays unused in the Language class.
        const RESERVED_LANGUAGE_CODES: &[u16] = &[9, 16, 33, 67, 68];
        let max = *codes.last().expect("non-empty Language class");
        let expected: Vec<u16> = (1..=max)
            .filter(|c| !RESERVED_LANGUAGE_CODES.contains(c))
            .collect();
        assert_eq!(codes, expected, "Language codes are not dense");
        assert!(
            max >= 64,
            "expected Language codes up to at least 64, got {max}"
        );
    }

    /// Codes are unique within each class (D and C overlap numerically but
    /// never within a class).
    #[test]
    fn codes_unique_within_class() {
        for class in [DiagnosticClass::Language, DiagnosticClass::Compiler] {
            let variants: Vec<DiagId> = DiagId::ALL
                .iter()
                .copied()
                .filter(|v| v.class() == class)
                .collect();
            let mut codes: Vec<u16> = variants.iter().map(|v| v.code()).collect();
            let n = codes.len();
            codes.sort_unstable();
            codes.dedup();
            assert_eq!(codes.len(), n, "duplicate {class:?} code");
        }
    }

    /// Messages are non-empty and carry no trailing whitespace (the renderer
    /// appends location; messages never encode historical spacing).
    #[test]
    fn messages_are_clean() {
        for v in DiagId::ALL {
            let m = v.message();
            assert!(!m.is_empty(), "{v:?} has no message");
            assert_eq!(m, m.trim_end(), "{v:?} message has trailing whitespace");
            assert!(!v.condition().is_empty(), "{v:?} has no condition");
        }
    }

    /// Formatted codes have the stable `HC-<class><3-digit>` shape.
    #[test]
    fn formatted_codes() {
        assert_eq!(DiagId::MissingSwitchEnd.formatted(), "HC-D021");
        assert_eq!(DiagId::IdentTooLong.formatted(), "HC-D001");
        assert_eq!(DiagId::IncludeOpen.formatted(), "HC-C001");
        // The duplicate-member restriction is a language rule (HC-D070);
        // the brief HC-C011 allocation is retired and never reused.
        assert_eq!(DiagId::DuplicateMember.formatted(), "HC-D070");
        assert_eq!(DiagId::DuplicateMember.class(), DiagnosticClass::Language);
    }
}
