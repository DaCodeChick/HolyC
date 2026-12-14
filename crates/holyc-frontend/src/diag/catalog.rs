// SPDX-License-Identifier: AGPL-3.0-only
//! Seed catalog of D-class (language/reference) diagnostics.
//!
//! Source of truth: `research/holyc/conformance/06-errors.md`, which groups
//! the conformance-relevant subset of the reference compiler's 82 unique
//! `LexExcept` messages (TempleOS tree @ `c26482b`; the same 82 conditions
//! exist 1:1 in ZealOS per ZC-DIFF-08). Message strings below are preserved
//! **verbatim**, including trailing `"at "` fragments — the reference
//! appends line/column context after the message, and golden conformance
//! tests match these prefixes exactly.
//!
//! # Seed status
//!
//! M0 seeded the 41 messages grouped in the conformance corpus
//! (`research/holyc/conformance/06-errors.md` §§2–6). M1 extended the catalog
//! with the further lexical/syntactic conditions extracted directly from the
//! reference trees (IDs 42–59, plus 61–63 for the `#assert`, `sizeof`/`offset`
//! parser sites), bringing the catalogued total to 62 of the 82
//! reference messages; the remainder are semantic/backend/assembler conditions
//! that enumerate at M2+ with the same citation discipline. One **project-
//! decision** entry (ID 60, marked `[P]`) has no reference counterpart by
//! design (`docs/01-architecture.md` §7.1: function-macro `#define` is
//! rejected). The reference-internal faults (corpus §7: `"Compiler
//! Optimization Error at "`, `"Compiler Parse Error at "`) are deliberately
//! **not** catalogued: they mark reference-implementation faults, not
//! user-facing conformance targets.
//!
//! # M1 transcription audit
//!
//! Every message was re-extracted byte-exactly from `TempleOS/Compiler/*.HC`
//! (`c26482b`). Four M0 seed entries had lost their trailing space
//! (IDs 18, 36, 39, 41) and three cited `PrsStmt.HC` where the site is
//! `Asm.HC` — corrected here (research corpus left untouched per the
//! no-corpus-edits rule; see `research/notes/m1-implementation.md`).
//!
//! # Dialect wording (ZC-DIFF-08)
//!
//! ZealC expands abbreviations (`fun`→`function`, `fwd`→`forward`, …) and
//! rewords exactly one substantive string (postfix typecasting). Where the
//! ZealOS wording is *verified* it is recorded in [`CatalogEntry::message_zealc`];
//! where it is not yet verified from the ZealOS tree the field is `None`
//! (meaning "assumed identical — verify at dialect-template seeding") rather
//! than a guess.

use crate::diag::diagnostic::DiagnosticId;

/// One catalogued reference condition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntry {
    /// Stable project-assigned ID (see [`DiagnosticId`]).
    pub id: DiagnosticId,
    /// Verbatim HolyC-dialect reference message, including any trailing
    /// `"at "` fragment (location context is appended at render time).
    pub message: &'static str,
    /// Verified ZealOS-dialect wording, or `None` when assumed identical to
    /// the HolyC wording (verify when seeding dialect templates, M2).
    pub message_zealc: Option<&'static str>,
    /// The condition that raises the message (human description).
    pub condition: &'static str,
    /// Reference source citation(s) in the TempleOS tree @ `c26482b`.
    pub source: &'static str,
}

/// The seeded catalog, ordered by corpus section (lexical, expression,
/// statement, declaration, assembler-directive).
///
/// IDs are assigned in this order and never reused or renumbered.
pub static CATALOG: &[CatalogEntry] = &[
    // ---- §2 Lexical errors (corpus 06-errors.md §2) ----
    CatalogEntry {
        id: DiagnosticId(1),
        message: "Ident limited to STR_LEN chars at ",
        message_zealc: None,
        condition: "identifier longer than STR_LEN characters",
        source: "Compiler/Lex.HC:476",
    },
    CatalogEntry {
        id: DiagnosticId(2),
        message: "Char const limited to 8 chars at ",
        message_zealc: None,
        condition: "character constant longer than 8 characters",
        source: "Compiler/Lex.HC:682",
    },
    // ---- §3 Expression errors (corpus §3) ----
    CatalogEntry {
        id: DiagnosticId(3),
        message: "Invalid lval at ",
        message_zealc: None,
        condition: "assignment to a non-lvalue",
        source: "Compiler/PrsExp.HC:206,812",
    },
    CatalogEntry {
        id: DiagnosticId(4),
        message: "Must be address, not value ",
        message_zealc: None,
        condition: "`&` applied to a non-addressable expression",
        source: "Compiler/PrsExp.HC:991",
    },
    CatalogEntry {
        id: DiagnosticId(5),
        message: "Not array or ptr ",
        message_zealc: None,
        condition: "array operation applied to a scalar",
        source: "Compiler/PrsExp.HC:1061,1065",
    },
    CatalogEntry {
        id: DiagnosticId(6),
        message: "Invalid class at ",
        message_zealc: None,
        condition: "sizeof/offset on a non-class or nonexistent type",
        source: "Compiler/PrsExp.HC:310,320,332,359,365",
    },
    CatalogEntry {
        id: DiagnosticId(7),
        message: "Invalid member at ",
        message_zealc: None,
        condition: "unknown class member",
        source: "Compiler/PrsExp.HC:336,374,998",
    },
    CatalogEntry {
        id: DiagnosticId(8),
        message: "Size not defined at ",
        message_zealc: None,
        condition: "sizeof of a function without debug info",
        source: "Compiler/PrsExp.HC:323",
    },
    CatalogEntry {
        id: DiagnosticId(9),
        message: "Expecting '.' at ",
        message_zealc: None,
        condition: "offset() without a member",
        source: "Compiler/PrsExp.HC:370",
    },
    CatalogEntry {
        id: DiagnosticId(10),
        message: "Use TempleOS postfix typecasting at ",
        // Verified substantive reword (ZC-DIFF-08): "Use ZealOS postfix
        // typecasting at " (research/zealc/02-language-differences.md,
        // ParseStatement/PrsExp counterpart).
        message_zealc: Some("Use ZealOS postfix typecasting at "),
        condition: "C-prefix cast `(Type)` form used instead of postfix typecast",
        source: "Compiler/PrsExp.HC:731",
    },
    CatalogEntry {
        id: DiagnosticId(11),
        message: "Can't take addr of extern fun",
        message_zealc: None,
        condition: "`&` applied to an extern function",
        source: "Compiler/PrsExp.HC:636",
    },
    CatalogEntry {
        id: DiagnosticId(12),
        message: "Illegal fwd ref at ",
        // ZC-DIFF-08 records the abbreviation expansion `fwd`→`forward` for
        // ZealC messages, but the exact ZealOS string for this condition is
        // not yet verified line-level; left None pending M2 verification.
        message_zealc: None,
        condition: "forward reference violation",
        source: "Compiler/PrsExp.HC:839",
    },
    CatalogEntry {
        id: DiagnosticId(13),
        message: "Missing header for Print() and PutChars() at ",
        message_zealc: None,
        condition: "variadic-family call missing the required header form",
        source: "Compiler/PrsExp.HC:397,404",
    },
    CatalogEntry {
        id: DiagnosticId(14),
        message: "Feature not implemented ",
        message_zealc: None,
        condition: "reserved or unfinished construct",
        source: "Compiler/PrsExp.HC:879; Compiler/PrsStmt.HC:348",
    },
    // ---- §4 Statement errors (corpus §4) ----
    CatalogEntry {
        id: DiagnosticId(15),
        message: "Only one base class allowed at this time at ",
        message_zealc: None,
        condition: "second base class on a class declaration",
        source: "Compiler/PrsStmt.HC:49",
    },
    CatalogEntry {
        id: DiagnosticId(16),
        message: "Expecting label with underscore at ",
        message_zealc: None,
        condition: "`_extern`/`_import` misused",
        source: "Compiler/PrsStmt.HC:252,267",
    },
    CatalogEntry {
        id: DiagnosticId(17),
        message: "import not needed at ",
        message_zealc: None,
        condition: "`import` used in JIT mode",
        source: "Compiler/PrsStmt.HC:270,315",
    },
    CatalogEntry {
        id: DiagnosticId(18),
        // Trailing space verified at the reference site (M1 audit; the M0
        // seed had dropped it).
        message: "Can't init glbl var on data heap in AOT module ",
        message_zealc: None,
        condition: "data-heap global initialization in AOT mode",
        source: "Compiler/PrsStmt.HC:338",
    },
    CatalogEntry {
        id: DiagnosticId(19),
        message: "switch range error at ",
        message_zealc: None,
        condition: "case span > 0xFFFF or lo > hi",
        source: "Compiler/PrsStmt.HC:771",
    },
    CatalogEntry {
        id: DiagnosticId(20),
        message: "Duplicate case at ",
        message_zealc: None,
        condition: "repeated case value in a switch",
        source: "Compiler/PrsStmt.HC:780",
    },
    CatalogEntry {
        id: DiagnosticId(21),
        message: "Missing 'end' at ",
        message_zealc: None,
        condition: "switch `start:` group without `end:`",
        source: "Compiler/PrsStmt.HC:757",
    },
    CatalogEntry {
        id: DiagnosticId(22),
        message: "Missing 'catch' at",
        message_zealc: None,
        condition: "try block without catch",
        source: "Compiler/PrsStmt.HC:895",
    },
    CatalogEntry {
        id: DiagnosticId(23),
        message: "Missing header for SysTry() and SysUntry() at ",
        message_zealc: None,
        condition: "kernel try-helper misuse",
        source: "Compiler/PrsStmt.HC:850",
    },
    CatalogEntry {
        id: DiagnosticId(24),
        message: "'break' not allowed\n",
        message_zealc: None,
        condition: "`break` outside a loop or switch",
        source: "Compiler/PrsStmt.HC:1136",
    },
    CatalogEntry {
        id: DiagnosticId(25),
        message: "Not in fun.  Can't return a val ",
        // Note: the double space after "fun." is verbatim from the reference.
        message_zealc: None,
        condition: "return-with-value at file scope",
        source: "Compiler/PrsStmt.HC:1091",
    },
    CatalogEntry {
        id: DiagnosticId(26),
        message: "Duplicate goto label at ",
        message_zealc: None,
        condition: "duplicate label",
        source: "Compiler/PrsStmt.HC:1190",
    },
    CatalogEntry {
        id: DiagnosticId(27),
        message: "No global labels at ",
        message_zealc: None,
        condition: "global label inside function asm",
        source: "Compiler/PrsStmt.HC:1198",
    },
    CatalogEntry {
        id: DiagnosticId(28),
        message: "Undefined goto label at ",
        message_zealc: None,
        condition: "goto to a missing label",
        source: "Compiler/PrsLib.HC:225",
    },
    CatalogEntry {
        id: DiagnosticId(29),
        message: "Not allowed in fun",
        message_zealc: None,
        condition: "global-only statement inside a function",
        source: "Compiler/PrsStmt.HC:994",
    },
    // ---- §5 Declaration errors (corpus §5) ----
    CatalogEntry {
        id: DiagnosticId(30),
        message: "No arrays in fun args at ",
        message_zealc: None,
        condition: "array-typed function parameter",
        source: "Compiler/PrsVar.HC:257",
    },
    CatalogEntry {
        id: DiagnosticId(31),
        message: "Invalid array size at ",
        message_zealc: None,
        condition: "non-constant or invalid array dimension",
        source: "Compiler/PrsVar.HC:263",
    },
    CatalogEntry {
        id: DiagnosticId(32),
        message: "Too many *'s at ",
        // Spelling verified identical in ZealOS (ZC-DIFF-08 example pair);
        // only the pointer-depth *limit* changed (ZC-DIFF-01), which is a
        // dialect constant, not message wording.
        message_zealc: Some("Too many *'s at "),
        condition: "pointer depth limit exceeded",
        source: "Compiler/PrsVar.HC:307,328",
    },
    CatalogEntry {
        id: DiagnosticId(33),
        message: "Static unions are not implemented ",
        message_zealc: None,
        condition: "`static union` declaration",
        source: "Compiler/PrsVar.HC:541",
    },
    CatalogEntry {
        id: DiagnosticId(34),
        message: "Expecting type at ",
        message_zealc: None,
        condition: "unknown or missing type name (includes F32)",
        source: "Compiler/PrsVar.HC:477,484; Compiler/PrsStmt.HC:1008+",
    },
    CatalogEntry {
        id: DiagnosticId(35),
        message: "Redefinition at ",
        message_zealc: None,
        condition: "duplicate global definition",
        source: "Compiler/PrsVar.HC (redefinition region)",
    },
    // ---- §6 Assembler-directive errors (corpus §6) ----
    CatalogEntry {
        id: DiagnosticId(36),
        // M1 audit: trailing space restored; the reference site is Asm.HC
        // (the corpus's PrsStmt.HC citation was a transcription slip).
        message: "ORG not allowed in fun asm blk ",
        message_zealc: None,
        condition: "ORG directive in function asm block",
        source: "Compiler/Asm.HC:950",
    },
    CatalogEntry {
        id: DiagnosticId(37),
        message: "Just one org allowed ",
        message_zealc: None,
        condition: "second ORG directive",
        source: "Compiler/PrsStmt.HC:952",
    },
    CatalogEntry {
        id: DiagnosticId(38),
        message: "ORG must be at beginning ",
        message_zealc: None,
        condition: "ORG directive not first in block",
        source: "Compiler/PrsStmt.HC:954",
    },
    CatalogEntry {
        id: DiagnosticId(39),
        // M1 audit: trailing space restored; site is Asm.HC (see ID 36).
        message: "ALIGN not allowed in fun asm blk ",
        message_zealc: None,
        condition: "ALIGN directive in function asm block",
        source: "Compiler/Asm.HC:959",
    },
    CatalogEntry {
        id: DiagnosticId(40),
        message: "ALIGN must be power of two at ",
        message_zealc: None,
        condition: "non-power-of-two ALIGN",
        source: "Compiler/PrsStmt.HC:963",
    },
    CatalogEntry {
        id: DiagnosticId(41),
        // M1 audit: trailing space restored; site is Asm.HC (see ID 36).
        message: "In JIT mode, max ALIGN is 8 ",
        message_zealc: None,
        condition: "ALIGN > 8 in JIT mode",
        source: "Compiler/Asm.HC:965",
    },
    // ---- M1 extension: lexical/syntactic conditions (extracted from the
    // reference trees at M1; emission sites land with the milestone that
    // owns the check — cited lines are the reference raise sites). ----
    CatalogEntry {
        id: DiagnosticId(42),
        message: "Missing ')' at ",
        message_zealc: None,
        condition: "unterminated parenthesized expression / call / control header",
        source: "Compiler/PrsExp.HC:744; Compiler/PrsStmt.HC:469,497,521,557,615; Compiler/PrsVar.HC:352",
    },
    CatalogEntry {
        id: DiagnosticId(43),
        message: "Expecting ',' at ",
        message_zealc: None,
        condition: "missing comma in argument/statement lists",
        source: "Compiler/PrsExp.HC:445,451,502,519; Compiler/PrsStmt.HC:801",
    },
    CatalogEntry {
        id: DiagnosticId(44),
        message: "Missing ';' at",
        message_zealc: None,
        condition: "statement not terminated by ';' (incl. do..while without trailing ';', bit-field `:` forms)",
        source: "Compiler/PrsStmt.HC:451,525,546,1213; Compiler/PrsVar.HC:442,714",
    },
    CatalogEntry {
        id: DiagnosticId(45),
        message: "Expecting ':' at ",
        message_zealc: None,
        condition: "missing ':' on case/default/label/start/end",
        source: "Compiler/PrsStmt.HC:631,715,717,729,761",
    },
    CatalogEntry {
        id: DiagnosticId(46),
        message: "Expecting '(' at ",
        message_zealc: None,
        condition: "control keyword or function-pointer type without '('",
        source: "Compiler/PrsStmt.HC:464,490,516,535; Compiler/PrsVar.HC:354",
    },
    CatalogEntry {
        id: DiagnosticId(47),
        message: "Expecting identifier at ",
        message_zealc: None,
        condition: "identifier required (class name, goto label, declarator)",
        source: "Compiler/PrsStmt.HC:5,1123; Compiler/PrsVar.HC:346",
    },
    CatalogEntry {
        id: DiagnosticId(48),
        message: "Missing ']' at ",
        message_zealc: None,
        condition: "unterminated array dimension or subscript",
        source: "Compiler/PrsExp.HC:1077,1093; Compiler/PrsStmt.HC:611; Compiler/PrsVar.HC:280",
    },
    CatalogEntry {
        id: DiagnosticId(49),
        message: "Expecting '{' at ",
        message_zealc: None,
        condition: "block/aggregate initializer or switch body without '{'",
        source: "Compiler/PrsStmt.HC:618; Compiler/PrsVar.HC:16",
    },
    CatalogEntry {
        id: DiagnosticId(50),
        message: "Missing '}' at ",
        message_zealc: None,
        condition: "unterminated block/aggregate initializer/switch body/#exe block",
        source: "Compiler/PrsStmt.HC:750,824; Compiler/PrsVar.HC:29",
    },
    CatalogEntry {
        id: DiagnosticId(51),
        message: "Expecting ')' at ",
        message_zealc: None,
        condition: "function-pointer declarator missing ')'",
        source: "Compiler/CMisc.HC:102,122",
    },
    CatalogEntry {
        id: DiagnosticId(52),
        message: "Missing expression at ",
        message_zealc: None,
        condition: "expression position holding no expression start token",
        source: "Compiler/PrsExp.HC:957",
    },
    CatalogEntry {
        id: DiagnosticId(53),
        message: "Missing 'while' at",
        message_zealc: None,
        condition: "do..while without its 'while' clause",
        source: "Compiler/PrsStmt.HC:514",
    },
    CatalogEntry {
        id: DiagnosticId(54),
        message: "Expecting '=' at ",
        message_zealc: None,
        condition: "class `$$` offset setter without '='",
        source: "Compiler/PrsVar.HC:432",
    },
    CatalogEntry {
        id: DiagnosticId(55),
        message: "Expecting '(' or '[' at ",
        message_zealc: Some("Expecting '(' or '[' at "),
        condition: "switch subject without '(' (bounded) or '[' (unbound)",
        source: "Compiler/PrsStmt.HC:592",
    },
    CatalogEntry {
        id: DiagnosticId(56),
        message: "Expecting '*' at ",
        message_zealc: None,
        condition: "function-pointer declarator '(*' missing the '*'",
        source: "Compiler/PrsVar.HC:323",
    },
    CatalogEntry {
        id: DiagnosticId(57),
        message: "Expecting system sym at ",
        message_zealc: None,
        condition: "`_extern`/`_import` target is not a system symbol",
        source: "Compiler/PrsStmt.HC:1001,1015",
    },
    CatalogEntry {
        id: DiagnosticId(58),
        message: "Undefined identifier at ",
        message_zealc: None,
        condition: "statement-initial identifier that is not a known symbol and not followed by ':' (label path)",
        source: "Compiler/PrsStmt.HC:1196",
    },
    CatalogEntry {
        id: DiagnosticId(59),
        message: "Use Asm Blk at ",
        message_zealc: None,
        condition: "bare asm opcode keyword outside an asm block",
        source: "Compiler/PrsStmt.HC:1175",
    },
    // ---- Project decisions (no reference counterpart) ----
    CatalogEntry {
        id: DiagnosticId(60),
        // [P] Project decision, docs/01-architecture.md §7.1: HolyC `#define`
        // has no function-macro form; the reference stores `NAME(args)`
        // silently as a string body, but the owner-reviewed architecture
        // rejects the form with a dedicated diagnostic (roadmap M1 rejection
        // gate). Marked [P]: this is the one catalogued condition with no
        // reference message.
        message: "#define function macros are not supported ",
        message_zealc: Some("#define function macros are not supported "),
        condition: "`#define name(args) ...` function-macro form",
        source: "project decision [P] (docs/01 §7.1); reference stores the body silently (Compiler/Lex.HC:741-806)",
    },
    CatalogEntry {
        id: DiagnosticId(61),
        // Warning (reference `LexWarn`): emitted when the `#assert`
        // expression evaluates false *or* fails to compile (the reference
        // treats a failed `LexExpression` as 0, `Compiler/Lex.HC`:1029).
        message: "Assert Failed ",
        message_zealc: None,
        condition: "`#assert` expression not true (or not compilable)",
        source: "Compiler/Lex.HC:1029",
    },
    CatalogEntry {
        id: DiagnosticId(62),
        message: "Expecting '.' at ",
        message_zealc: None,
        condition: "`offset(X)` operand path without at least one `.member` link",
        source: "Compiler/PrsExp.HC:370",
    },
    CatalogEntry {
        id: DiagnosticId(63),
        // The same message is raised at several `PrsExp.HC` sites; the
        // citation is the `PrsSizeOf` leading-identifier check (the M1
        // parser's syntactic surface). Symbol-type validation at the other
        // sites (310/320/332/359, plus `PrsUnaryModifier`'s
        // `.`/`->`/cast checks) lands with M2 sema.
        message: "Invalid class at ",
        message_zealc: None,
        condition: "`sizeof`/`offset` operand does not start with an identifier",
        source: "Compiler/PrsExp.HC:310 (also :320,:332,:359; PrsUnaryModifier)",
    },
    CatalogEntry {
        id: DiagnosticId(64),
        // Raised at `PrsSizeOf`'s member link; the symbol-existence
        // checks at the other sites (374 `PrsOffsetOf`, 998
        // `PrsUnaryModifier`) land with M2 sema.
        message: "Invalid member at ",
        message_zealc: None,
        condition: "`sizeof`/`offset` member path without an identifier after `.`",
        source: "Compiler/PrsExp.HC:336 (also :374,:998)",
    },
];

/// Looks up a catalog entry by ID.
#[must_use]
pub fn lookup(id: DiagnosticId) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.id == id)
}
