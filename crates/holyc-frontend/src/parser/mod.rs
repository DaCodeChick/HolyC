// SPDX-License-Identifier: AGPL-3.0-only
//! Recursive-descent parser for HolyC (M1: parse-only).
//!
//! Structure mirrors the reference parser (`Compiler/PrsStmt.HC`,
//! `Compiler/PrsVar.HC`, `Compiler/PrsExp.HC`):
//!
//! - [`Parser::parse_unit`] is the `PrsStmt` funnel: every top-level item
//!   (statement or declaration) goes through the same dispatch as
//!   in-function statements, just as the reference funnels everything
//!   through `PrsStmt()` (`Compiler/PrsStmt.HC`:904). Top-level statements
//!   outside functions run on start-up in order (no `main()`).
//! - Declarations: the reference decides function-vs-variable *after* the
//!   type and name — `(` means function, anything else is a variable
//!   declarator (`PrsGlblVarLst`, `Compiler/PrsStmt.HC`:209–290). Type
//!   syntax follows `PrsType` (`Compiler/PrsVar.HC`:285–380): base type,
//!   `*` stars (limit `DialectSpec::ptr_stars_num`, catalog ID 33),
//!   optional inline `class`/`union` retype, function-pointer form
//!   `(*name)(params)`, then array dims. Class members are comma- *or*
//!   semicolon-separated (`Compiler/PrsVar.HC`:698–712); class function
//!   members use the fun-pointer form (`Kernel/KernelA.HH`:281).
//! - Expressions use the reference's precedence *levels*
//!   (`Compiler/CInit.HC` `binary_ops` + the shunting-yard `PREC_*`
//!   table): **lower PREC value binds tighter**, so the order (loosest →
//!   tightest) is `=`-family (right-assoc) < `||` < `^^` < `&&` < `==`/`!=`
//!   < `<`/`>`/`<=`/`>=` < `+`/`-` < `|` < `^` < `&` < `*`/`/`/`%` <
//!   `<<`/`>>`/`` ` `` — i.e. bitwise `|` binds *tighter* than `+` and
//!   shifts bind *tighter* than `*`, both diverging from C. `` ` `` is
//!   right-associative; `<<`/`>>` are left. Prefix `+` is a no-op
//!   (`Compiler/PrsExp.HC`:745).
//! - `sizeof`/`offset`/`defined` transcribe the reference's
//!   consecutive-paren quirk: all leading `(` are consumed, the operand is
//!   parsed, then one `)` per `(` is required (`Compiler/PrsExp.HC`:909–
//!   955). `defined`'s subject is *exactly one token* — a non-identifier
//!   subject folds to FALSE without error.
//! - Errors: the first D-class error is recorded and `failed` is set; all
//!   parse levels unwind immediately — mirroring the reference's
//!   `throw('Compiler')` unwinding to the unit-level catch
//!   (`Compiler/CMain.HC`). [`Parser::parse_unit`] still returns the
//!   partial unit; callers check [`Parser::failed`] and
//!   `Lexer::diagnostics`.
//!
//! # M1 divergences (recorded in `research/notes/m1-implementation.md`)
//!
//! - **Cast-vs-call is syntactic**: the reference decides `f(x)` call vs
//!   `x(T)` cast from the *callee's symbol type* (`CCF_FUN_EXP`,
//!   `Compiler/PrsExp.HC`:1010–1020) and rejects `x(f)` with
//!   `"Invalid class at "`. M1 has no symbol table, so postfix `(` is a
//!   cast only when its content is a built-in intrinsic type name
//!   (optionally with stars); everything else parses as a call. M2
//!   re-derives casts from resolved symbols. Prefix `(T)x` is rejected
//!   with catalog ID 10 (`Compiler/PrsExp.HC`:731).
//! - **Type-name resolution**: only the 17 intrinsic names
//!   ([`crate::lexer::builtin_type_size`]) are recognized as types in
//!   expressions (`sizeof`, casts). `I64`/`U64`/`I32`/`U32`/`I16`/`U16`
//!   are kernel-defined `union`s (`Kernel/KernelA.HH`:67–105) and class
//!   names need the M2 symbol table; at *statement* level any
//!   identifier followed by another identifier / `*` / `(*` is read as a
//!   declaration (the reference's dispatch requires
//!   `HTT_CLASS|HTT_INTERNAL_TYPE` on token #1, which M1 approximates
//!   syntactically — two adjacent identifiers cannot occur in any valid
//!   expression).
//! - **Deferred checks** (need M2 symbols/layout): switch range
//!   `switch range error at ` (ID 20) and `Duplicate case at ` (ID 21) —
//!   case values are parsed as full expressions, not folded;
//!   `Expecting system sym at ` (ID 57) sys-sym validation for
//!   `_extern`/`_import` targets (M1 checks identifier presence only);
//!   `Expecting label with underscore at ` (ID 16); `"Undefined
//!   identifier at "` (ID 58) — M1 accepts unknown expression identifiers
//!   (the reference errors for identifiers absent from its symbol table,
//!   `Compiler/PrsStmt.HC`:1207); lval checks; `"Must be address, not
//!   value "`/`"Invalid member at "` for `.`/`->` operands; class-member
//!   metadata (the `while (TK_IDENT)` loop after class members,
//!   `Compiler/PrsVar.HC`:660–676) is parsed and dropped; `reg <name>`
//!   register names are recorded but not validated against `ST_U64_REGS`
//!   (`Compiler/CInit.HC`:222).
//! - `Label::stmt` is always `None` (the reference keeps labels flat);
//!   `break` context tracking covers for/while/do/switch nesting only.

pub mod ast;

use std::collections::VecDeque;

use crate::diag::{Diagnostic, DiagnosticClass, DiagnosticId, FileId, Position, Severity, Span};
use crate::lexer::{
    BUILTIN_TYPE_SIZES, Keyword, Lexer, Punct, Token, TokenKind, builtin_type_size,
    keyword_from_name,
};
use ast::*;

/// D-class (language/reference) diagnostic IDs raised by the parser.
///
/// IDs match the catalog in `diag/catalog.rs`; messages are looked up at render
/// time, so only the ID is carried here.
pub mod p_diag {
    use crate::diag::DiagnosticId;

    /// ID 10: `"Use TempleOS postfix typecasting at "` — prefix `(T)x`
    /// cast form (`Compiler/PrsExp.HC`:731).
    pub const PREFIX_CAST: DiagnosticId = DiagnosticId(10);
    /// ID 15: `"Only one base class allowed at this time at "` — second
    /// base class after `,` (`Compiler/PrsStmt.HC`:53).
    pub const ONE_BASE_CLASS: DiagnosticId = DiagnosticId(15);
    /// ID 21: `"Missing 'end' at "` — unterminated `start:` group at `}`
    /// (`Compiler/PrsStmt.HC`:757).
    pub const MISSING_END: DiagnosticId = DiagnosticId(21);
    /// ID 22: `"Missing 'catch' at"` — `try` without `catch`
    /// (`Compiler/PrsStmt.HC`:895).
    pub const MISSING_CATCH: DiagnosticId = DiagnosticId(22);
    /// ID 24: `"'break' not allowed\n"` — `break` outside a loop/switch
    /// (`Compiler/PrsStmt.HC`:1136).
    pub const BREAK_NOT_ALLOWED: DiagnosticId = DiagnosticId(24);
    /// ID 25: `"Not in fun.  Can't return a val "` — `return` outside a
    /// function (`Compiler/PrsStmt.HC`:1091).
    pub const RETURN_NOT_IN_FUN: DiagnosticId = DiagnosticId(25);
    /// ID 27: `"No global labels at "` — label outside a function
    /// (`Compiler/PrsStmt.HC`:1198).
    pub const NO_GLOBAL_LABELS: DiagnosticId = DiagnosticId(27);
    /// ID 29: `"Not allowed in fun"` — `extern`-family declaration inside
    /// a function (`Compiler/PrsStmt.HC`:994).
    pub const NOT_ALLOWED_IN_FUN: DiagnosticId = DiagnosticId(29);
    /// ID 30: `"No arrays in fun args at "` — array dims on a parameter
    /// (`Compiler/PrsVar.HC`:257).
    pub const NO_ARRAYS_IN_ARGS: DiagnosticId = DiagnosticId(30);
    /// ID 32: `"Too many *'s at "` — star count over
    /// `DialectSpec::ptr_stars_num` (`Compiler/PrsVar.HC`:307,328).
    pub const TOO_MANY_STARS: DiagnosticId = DiagnosticId(32);
    /// ID 34: `"Expecting type at "` — declarator without a type
    /// (`Compiler/PrsVar.HC`:477,484; `Compiler/PrsStmt.HC`:1008+).
    pub const EXPECT_TYPE: DiagnosticId = DiagnosticId(34);
    /// ID 42: `"Missing ')' at "` — the reference's closing-paren message
    /// (`Compiler/PrsStmt.HC`:469 and many).
    pub const MISSING_RPAREN: DiagnosticId = DiagnosticId(42);
    /// ID 43: `"Expecting ',' at "` (`Compiler/PrsStmt.HC`:817).
    pub const EXPECT_COMMA: DiagnosticId = DiagnosticId(43);
    /// ID 44: `"Missing ';' at"` — no trailing space in the reference
    /// (`Compiler/PrsStmt.HC`:451 and many).
    pub const MISSING_SEMI: DiagnosticId = DiagnosticId(44);
    /// ID 45: `"Expecting ':' at "` (`Compiler/PrsStmt.HC`:649).
    pub const EXPECT_COLON: DiagnosticId = DiagnosticId(45);
    /// ID 46: `"Expecting '(' at "` (`Compiler/PrsStmt.HC`:463).
    pub const EXPECT_LPAREN: DiagnosticId = DiagnosticId(46);
    /// ID 47: `"Expecting identifier at "` (`Compiler/PrsVar.HC`:348).
    pub const EXPECT_IDENT: DiagnosticId = DiagnosticId(47);
    /// ID 48: `"Missing ']' at "` (array dims / subscripts).
    pub const MISSING_RBRACK: DiagnosticId = DiagnosticId(48);
    /// ID 49: `"Expecting '{' at "` (`Compiler/PrsStmt.HC`:592).
    pub const EXPECT_LBRACE: DiagnosticId = DiagnosticId(49);
    /// ID 50: `"Missing '}' at "` (`Compiler/PrsStmt.HC`:779).
    pub const MISSING_RBRACE: DiagnosticId = DiagnosticId(50);
    /// ID 51: `"Expecting ')' at "` (`Compiler/PrsVar.HC`:356).
    pub const EXPECT_RPAREN: DiagnosticId = DiagnosticId(51);
    /// ID 52: `"Missing expression at "` (expression primary failure;
    /// `Compiler/PrsExp.HC`:958).
    pub const MISSING_EXPRESSION: DiagnosticId = DiagnosticId(52);
    /// ID 53: `"Missing 'while' at"` — `do` without `while`
    /// (`Compiler/PrsStmt.HC`:517).
    pub const MISSING_WHILE: DiagnosticId = DiagnosticId(53);
    /// ID 54: `"Expecting '=' at "` (`Compiler/PrsVar.HC`:432).
    pub const EXPECT_EQ: DiagnosticId = DiagnosticId(54);
    /// ID 55: `"Expecting '(' or '[' at "` — switch header
    /// (`Compiler/PrsStmt.HC`:590).
    pub const EXPECT_LPAREN_OR_LBRACK: DiagnosticId = DiagnosticId(55);
    /// ID 56: `"Expecting '*' at "` — fun-ptr `(` without `*`
    /// (`Compiler/PrsVar.HC`:323).
    pub const EXPECT_STAR: DiagnosticId = DiagnosticId(56);
    /// ID 57: `"Expecting system sym at "` — `_extern`/`_import` target
    /// missing (`Compiler/PrsStmt.HC`:1000/1015). M1 checks identifier
    /// presence only; sys-sym validation is M2.
    pub const EXPECT_SYS_SYM: DiagnosticId = DiagnosticId(57);
    /// ID 58: `"Undefined identifier at "` (`Compiler/PrsStmt.HC`:1207).
    /// Deferred to M2 sema; reserved for the catalog mapping.
    #[allow(dead_code)]
    pub const UNDEFINED_IDENT: DiagnosticId = DiagnosticId(58);
    /// ID 59: `"Use Asm Blk at "` — bare asm opcode keyword outside an asm
    /// block (`Compiler/PrsStmt.HC`:1175). M1 does not carry the opcode
    /// table, so this condition cannot fire yet; reserved for M2.
    #[allow(dead_code)]
    pub const USE_ASM_BLK: DiagnosticId = DiagnosticId(59);
    /// ID 62: `"Expecting '.' at "` — `offset(X)` path without a member
    /// link (`Compiler/PrsExp.HC`:370).
    pub const EXPECT_DOT: DiagnosticId = DiagnosticId(62);
    /// ID 63: `"Invalid class at "` — `sizeof`/`offset` operand or class
    /// base is not an identifier (`Compiler/PrsExp.HC`:310,
    /// `Compiler/PrsStmt.HC`:51).
    pub const INVALID_CLASS: DiagnosticId = DiagnosticId(63);
    /// ID 64: `"Invalid member at "` — `sizeof` member path without an
    /// identifier after `.` (`Compiler/PrsExp.HC`:336).
    pub const INVALID_MEMBER: DiagnosticId = DiagnosticId(64);
}

/// x86-64 register names accepted after `reg` (`ST_U64_REGS`,
/// `Compiler/CInit.HC`:222–223). M1 records the name without further
/// validation.
static REG_NAMES: [&str; 16] = [
    "RAX", "RCX", "RDX", "RBX", "RSP", "RBP", "RSI", "RDI", "R8", "R9", "R10", "R11", "R12", "R13",
    "R14", "R15",
];

/// Statement-dispatch result carrying accumulated declaration flags
/// (`public`/`static`/… — the reference accumulates `fsp_flags` across
/// loop iterations, `Compiler/PrsStmt.HC`:1067–1088).
#[derive(Debug, Clone, Copy, Default)]
struct FlagAcc {
    /// `public`.
    public: bool,
    /// `static`.
    static_: bool,
    /// `interrupt` (implies `noargpop`, `Compiler/PrsStmt.HC`:1073–1075).
    interrupt: bool,
    /// `haserrcode`.
    haserrcode: bool,
    /// `argpop`.
    argpop: bool,
    /// `noargpop`.
    noargpop: bool,
}

impl FlagAcc {
    /// Collapses into the AST flag struct.
    const fn fun_flags(self) -> FunFlags {
        FunFlags {
            public: self.public,
            static_: self.static_,
            interrupt: self.interrupt,
            haserrcode: self.haserrcode,
            argpop: self.argpop,
            noargpop: self.noargpop || self.interrupt,
            asm: false,
        }
    }
}

/// Declaration outcome: a function, a variable list, or a class.
#[derive(Debug, Clone)]
enum DeclOut {
    /// Function declaration/definition.
    Fun(Box<FunDecl>),
    /// Variable declarators (flattened into sibling statements).
    Vars(Vec<Param>),
    /// Class declaration (with optional trailing var list).
    Class(Box<ClassDecl>),
}

/// Declarator-list context (reference `PRS1B_*` modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListMode {
    /// Global variables (`PrsGlblVarLst`).
    Globals,
    /// Function locals (`PrsVarLst` `PRS1B_LOCAL_VAR`/`PRS1B_STATIC_LOCAL_VAR`).
    Locals,
    /// Function parameters (`PRS1B_FUN_ARG`).
    Params,
    /// Class members (`PRS1B_CLASS`).
    ClassMembers,
}

/// The recursive-descent parser.
///
/// One parser drives one [`Lexer`]; the lexer handles directives, defines
/// and include frames, the parser handles grammar. A small replay buffer
/// over the lexer's one-slot lookahead provides the two/three-token
/// decisions the reference makes with symbol-table knowledge (declaration
/// heuristics, cast-vs-call).
pub struct Parser<'a> {
    /// The token source.
    lx: &'a mut Lexer,
    /// Parser-level pushback (front = next token) over the lexer.
    replay: VecDeque<Token>,
    /// `cc->htc.fun != NULL` — inside a function body.
    in_fun: bool,
    /// First error recorded; all parse levels unwind while set.
    failed: bool,
    /// Enclosing loop/switch count for `break` (presence check only;
    /// HolyC has no `continue`).
    loop_depth: usize,
    /// `FSF_ASM` set by a top-level `asm {}` statement; applies to the
    /// next function declaration (`Compiler/PrsStmt.HC`:960).
    pending_asm: bool,
    /// Most recently consumed token (span bookkeeping).
    last: Token,
    /// Class/union names declared so far in this unit. M1's stand-in for
    /// the reference's `HTT_CLASS|HTT_INTERNAL_TYPE` symbol lookup when
    /// disambiguating `Ident * ...` (pointer declaration vs.
    /// multiplication); see [`Parser::is_type_name`].
    declared_types: Vec<Box<str>>,
}

impl<'a> Parser<'a> {
    /// Creates a parser over `lx` (the lexer must already have a source
    /// pushed; directives/defines are consumed transparently by the
    /// lexer).
    pub fn new(lx: &'a mut Lexer) -> Self {
        Self {
            lx,
            replay: VecDeque::new(),
            in_fun: false,
            failed: false,
            loop_depth: 0,
            pending_asm: false,
            last: Self::eof_token(),
            declared_types: Vec::new(),
        }
    }

    /// Synthetic EOF token for the `last` field's initial value.
    fn eof_token() -> Token {
        Token {
            kind: TokenKind::Eof,
            span: Span {
                file: FileId(0),
                start: Position { line: 1, col: 1 },
                end: Position { line: 1, col: 1 },
            },
            text: None,
            int: 0,
            float: 0.0,
        }
    }

    /// Whether an error has been recorded (parsing aborted).
    #[must_use]
    pub const fn failed(&self) -> bool {
        self.failed
    }

    /// Parses the whole unit: top-level statements in source order until
    /// EOF or the first error. Returns the (possibly partial) unit; check
    /// [`Parser::failed`] and `Lexer::diagnostics` for errors.
    pub fn parse_unit(&mut self) -> Unit {
        let mut stmts = Vec::new();
        while !self.failed {
            if self.at_eof() {
                break;
            }
            match self.parse_stmts() {
                Some(mut v) => stmts.append(&mut v),
                None => break,
            }
        }
        Unit { stmts }
    }

    // ------------------------------------------------------------------
    // Token helpers (replay buffer over the lexer's one-slot lookahead)
    // ------------------------------------------------------------------

    /// Peeks the next unconsumed token without consuming.
    fn peek(&mut self) -> Token {
        if let Some(t) = self.replay.front() {
            return t.clone();
        }
        self.lx.peek_token().clone()
    }

    /// Consumes and returns the next token.
    fn tok(&mut self) -> Token {
        let t = if let Some(t) = self.replay.pop_front() {
            t
        } else {
            self.lx.next_token()
        };
        self.last = t.clone();
        t
    }

    /// Pushes a previously consumed token back (multi-token decisions).
    fn push_back(&mut self, t: Token) {
        self.replay.push_front(t);
    }

    /// Two-token lookahead: peeks the next two tokens without consuming
    /// (the lexer's one-slot cache is bridged by the replay buffer).
    fn peek2(&mut self) -> (Token, Token) {
        let t1 = self.tok();
        let t2 = self.tok();
        self.push_back(t2.clone());
        self.push_back(t1.clone());
        (t1, t2)
    }

    /// Three-token lookahead without consuming.
    fn peek3(&mut self) -> (Token, Token, Token) {
        let t1 = self.tok();
        let t2 = self.tok();
        let t3 = self.tok();
        self.push_back(t3.clone());
        self.push_back(t2.clone());
        self.push_back(t1.clone());
        (t1, t2, t3)
    }

    /// Whether the stream is exhausted (replay-aware).
    fn at_eof(&mut self) -> bool {
        self.peek().kind == TokenKind::Eof
    }

    /// Current-position point span for diagnostics.
    fn point(&mut self) -> Span {
        let s = self.peek().span;
        Span {
            file: s.file,
            start: s.start,
            end: s.start,
        }
    }

    /// Records a D-class error at the current position and sets `failed`.
    fn err(&mut self, id: DiagnosticId) {
        if self.failed {
            return;
        }
        let span = self.point();
        self.lx.push_diagnostic(Diagnostic::new(
            DiagnosticClass::Language,
            id,
            Severity::Error,
            Some(span),
            Vec::new(),
        ));
        self.failed = true;
    }

    /// Current token is the given punctuation (not yet consumed).
    fn at_p(&mut self, p: Punct) -> bool {
        matches!(self.peek().kind, TokenKind::Punct(q) if q == p)
    }

    /// Consumes the token if it is the given punctuation.
    fn eat_p(&mut self, p: Punct) -> bool {
        if self.at_p(p) {
            let _ = self.tok();
            true
        } else {
            false
        }
    }

    /// Consumes the token or records `id`.
    fn expect_p(&mut self, p: Punct, id: DiagnosticId) -> Option<()> {
        if self.eat_p(p) {
            Some(())
        } else {
            self.err(id);
            None
        }
    }

    /// The next token's keyword, if it is an identifier spelling a
    /// language keyword.
    fn peek_kw(&mut self) -> Option<Keyword> {
        let t = self.peek();
        if t.kind != TokenKind::Ident {
            return None;
        }
        keyword_from_name(t.ident_name()).map(|(k, _)| k)
    }

    /// Consumes the current token as an identifier, erroring (ID 47) when
    /// it is not one.
    fn ident_tok(&mut self) -> Option<Token> {
        let t = self.tok();
        if t.kind != TokenKind::Ident {
            self.err(p_diag::EXPECT_IDENT);
            return None;
        }
        Some(t)
    }

    /// Builds an [`Ident`] from an identifier token.
    fn ident_from(t: &Token) -> Ident {
        Ident {
            name: t.ident_name().into(),
            span: t.span,
        }
    }

    /// Consumes `;` or records ID 44 (`Missing ';' at`).
    fn require_semi(&mut self) -> Option<()> {
        if self.eat_p(Punct::Semicolon) {
            Some(())
        } else {
            self.err(p_diag::MISSING_SEMI);
            None
        }
    }

    /// Star limit for the current dialect (HolyC 4, ZealC 3).
    fn ptr_stars_num(&self) -> u8 {
        self.lx.opts().dialect_spec.ptr_stars_num
    }

    /// Span from a start token through the most recently consumed token.
    fn span_from(&self, start: &Token) -> Span {
        Span {
            file: start.span.file,
            start: start.span.start,
            end: self.last.span.end,
        }
    }

    // ------------------------------------------------------------------
    // Statement funnel (PrsStmt, Compiler/PrsStmt.HC:904–1230)
    // ------------------------------------------------------------------

    /// Parses statements until EOF/error. One call may produce several
    /// statements (declaration lists, the reference's `while (TRUE)`
    /// loop). `None` on error.
    fn parse_stmts(&mut self) -> Option<Vec<Stmt>> {
        let mut out = Vec::new();
        let mut flags = FlagAcc::default();
        loop {
            if self.failed {
                return None;
            }
            // Leading `;` and stray `,` are skipped (`PrsStmt`:907–918;
            // HolyC has no comma operator, so `,` between statements is
            // legal filler).
            if self.eat_p(Punct::Semicolon) || self.eat_p(Punct::Comma) {
                continue;
            }
            if self.at_eof() {
                break;
            }
            // Flag keywords accumulate; the reference re-dispatches with
            // the accumulated `fsp_flags` (`PrsStmt`:1067–1090).
            if let Some(k) = self.peek_kw().filter(|k| Self::is_flag_keyword(*k)) {
                self.apply_flag(k, &mut flags);
                continue;
            }
            let t = self.peek();
            match self.parse_one(t, flags)? {
                One(s) => out.push(*s),
                Many(mut v) => out.append(&mut v),
            }
            // `sm_done`: the reference's statement loop exits after one
            // logical statement unless a `,` continues it (handled by the
            // leading-skip above on the next call).
            break;
        }
        Some(out)
    }

    /// Whether the keyword is one of the declaration-flag keywords
    /// (`PrsStmt`:1067–1088).
    const fn is_flag_keyword(k: Keyword) -> bool {
        matches!(
            k,
            Keyword::Public
                | Keyword::Static
                | Keyword::Interrupt
                | Keyword::HasErrCode
                | Keyword::ArgPop
                | Keyword::NoArgPop
        )
    }

    /// Consumes one flag keyword and records it (`interrupt` implies
    /// `noargpop`, `PrsStmt`:1073–1075).
    fn apply_flag(&mut self, k: Keyword, flags: &mut FlagAcc) {
        match k {
            Keyword::Public => flags.public = true,
            Keyword::Static => flags.static_ = true,
            Keyword::Interrupt => flags.interrupt = true,
            Keyword::HasErrCode => flags.haserrcode = true,
            Keyword::ArgPop => flags.argpop = true,
            Keyword::NoArgPop => flags.noargpop = true,
            _ => {}
        }
        let _ = self.tok();
    }

    /// Dispatches one statement given its first (already peeked) token.
    fn parse_one(&mut self, t: Token, flags: FlagAcc) -> Option<StmtOrVec> {
        // `{` block (`PrsStmt`:919–928).
        if matches!(t.kind, TokenKind::Punct(Punct::LBrace)) {
            return self.parse_block().map(|b| One(Box::new(Stmt::Block(b))));
        }
        if t.kind == TokenKind::Ident {
            if let Some((kw, _)) = keyword_from_name(t.ident_name()) {
                return match kw {
                    Keyword::If => self.parse_if().map(|s| One(Box::new(s))),
                    Keyword::While => self.parse_while().map(|s| One(Box::new(s))),
                    Keyword::Do => self.parse_do_while().map(|s| One(Box::new(s))),
                    Keyword::For => self.parse_for().map(|s| One(Box::new(s))),
                    Keyword::Switch => self.parse_switch().map(|s| One(Box::new(s))),
                    Keyword::Break => self.parse_break().map(|s| One(Box::new(s))),
                    Keyword::Goto => self.parse_goto().map(|s| One(Box::new(s))),
                    Keyword::Return => self.parse_return().map(|s| One(Box::new(s))),
                    Keyword::Lock => self.parse_lock().map(|s| One(Box::new(s))),
                    Keyword::Try => self.parse_try().map(|s| One(Box::new(s))),
                    Keyword::Asm => self.parse_asm().map(|s| One(Box::new(s))),
                    Keyword::NoWarn => self.parse_no_warn().map(|s| One(Box::new(s))),
                    Keyword::Class | Keyword::Union => match self.parse_class()? {
                        DeclOut::Class(cd) => Some(Many(vec![Stmt::ClassDecl(cd)])),
                        _ => None,
                    },
                    Keyword::Extern => self
                        .parse_extern(BindKind::Extern, flags)
                        .map(|s| One(Box::new(s))),
                    Keyword::Import => self
                        .parse_extern(BindKind::Import, flags)
                        .map(|s| One(Box::new(s))),
                    Keyword::UnderscoreExtern => self
                        .parse_extern(BindKind::UnderscoreExtern, flags)
                        .map(|s| One(Box::new(s))),
                    Keyword::UnderscoreImport => self
                        .parse_extern(BindKind::UnderscoreImport, flags)
                        .map(|s| One(Box::new(s))),
                    Keyword::UnderscoreIntern => self.parse_intern(flags).map(|s| One(Box::new(s))),
                    // Expression keywords: the reference dispatches
                    // keywords before the declaration heuristic, so
                    // `sizeof ...;` is an expression statement.
                    Keyword::SizeOf | Keyword::Offset | Keyword::Defined => {
                        self.parse_expr_stmt().map(|s| One(Box::new(s)))
                    }
                    // Keywords not valid here are "just a symbol"
                    // (`sm_not_keyword_afterall`, `PrsStmt`:944): fall
                    // through to the identifier path.
                    _ => self.parse_ident_stmt(flags),
                };
            }
            return self.parse_ident_stmt(flags);
        }
        // String/char-const/literal/expression statement. The implicit
        // Print/PutChars call for bare strings is M2 sema
        // (`PrsFunCall(cc,NULL,...)`, `PrsStmt`:1202–1204); M1 parses the
        // literal as the expression.
        self.parse_expr_stmt().map(|s| One(Box::new(s)))
    }

    /// True when `t` names a builtin type or a class/union declared
    /// earlier in this unit — the M1 approximation of the reference's
    /// `HTT_CLASS|HTT_INTERNAL_TYPE` symbol check (`PrsStmt`:944).
    /// Types declared in *other* units (extern classes) are not visible
    /// at M1; `Foo *p;` for such a type parses as a multiplication
    /// expression (documented M1 limitation).
    fn is_type_name(&self, t: &Token) -> bool {
        // Builtin type names: the 17 intrinsic spellings of
        // `BUILTIN_TYPE_SIZES` plus the six plain kernel-union spellings
        // (`I16`/`U16`/`I32`/`U32`/`I64`/`U64` — `Kernel/KernelA.HH`:67–105,
        // types for declaration purposes but not `builtin_type_size`
        // intrinsics).
        const PLAIN_KERNEL_TYPES: &[&str] = &["I16", "U16", "I32", "U32", "I64", "U64"];
        let name = t.ident_name();
        BUILTIN_TYPE_SIZES.iter().any(|&(n, _)| n == name)
            || PLAIN_KERNEL_TYPES.contains(&name)
            || self.declared_types.iter().any(|n| &**n == name)
    }

    /// Rejects the type names the reference leaves permanently
    /// unimplemented: `RT_F32`/`RT_UF32` `//Not implemented` and
    /// `RT_UF64` `//Fictitious` (`Kernel/KernelA.HH`:1575–1578). They
    /// never enter the symbol table, so the reference raises "Expecting
    /// type at " (ID 35) for them in type position (HC-TYP-03). A
    /// unit-local `class F32 {...}` shadows the rejection — the name then
    /// exists in the hash table exactly as in the reference.
    fn reject_unimplemented_type(&mut self, t: &Token) -> bool {
        const NAMES: &[&str] = &["F32", "UF32", "UF64"];
        let name = t.ident_name();
        if NAMES.contains(&name) && !self.is_type_name(t) {
            self.err(p_diag::EXPECT_TYPE);
            return false;
        }
        true
    }

    /// Identifier-led statement: declaration (heuristic), label, or
    /// expression statement.
    fn parse_ident_stmt(&mut self, flags: FlagAcc) -> Option<StmtOrVec> {
        // Declaration heuristic: an identifier followed by another
        // identifier, `*`, or `(` `*` can only begin a declaration — no
        // valid expression has two adjacent identifiers (the reference
        // requires `HTT_CLASS|HTT_INTERNAL_TYPE` on token #1, which M1
        // approximates syntactically; see module docs).
        let (t1, t2) = self.peek2();
        // A keyword-led statement is never a declaration (the reference
        // dispatches keywords before the `HTT_CLASS|HTT_INTERNAL_TYPE`
        // declaration check, `PrsStmt`:944, 1150).
        let is_decl = t1.kind == TokenKind::Ident
            && keyword_from_name(t1.ident_name()).is_none()
            && match t2.kind {
                // Two adjacent identifiers never form an expression, so
                // this is always a declaration (`Foo bar;`).
                TokenKind::Ident => true,
                // `Ident * ...` is ambiguous: pointer declaration
                // (`Foo *p;`) vs. multiplication (`a*b;`). The reference
                // resolves it with the symbol table (`PrsStmt`:944 —
                // token #1 must carry `HTT_CLASS|HTT_INTERNAL_TYPE`);
                // M1 approximates with builtin type names plus classes
                // declared earlier in the same unit.
                TokenKind::Punct(Punct::Star) => self.is_type_name(&t1),
                TokenKind::Punct(Punct::LParen) => {
                    let (_, _, t3) = self.peek3();
                    matches!(t3.kind, TokenKind::Punct(Punct::Star)) && self.is_type_name(&t1)
                }
                _ => false,
            };
        if is_decl {
            return Some(Many(Self::decl_to_stmts(
                self.parse_decl(BindKind::Plain, flags)?,
            )));
        }
        // Label: `ident:` (`PrsStmt`:1190–1210). The reference creates the
        // goto label first and errors `"Undefined identifier at "` when
        // `:` is missing; M1 has no symbol table, so the label reading is
        // chosen by the colon alone and unknown-expression-identifier
        // errors are deferred to M2 sema.
        if matches!(t2.kind, TokenKind::Punct(Punct::Colon)) {
            let name_tok = self.tok();
            let _ = self.tok(); // ':'
            if !self.in_fun {
                self.err(p_diag::NO_GLOBAL_LABELS);
                return None;
            }
            return Some(One(Box::new(Stmt::Label {
                label: Self::ident_from(&name_tok),
                stmt: None,
                span: name_tok.span,
            })));
        }
        // Expression statement.
        self.parse_expr_stmt().map(|s| One(Box::new(s)))
    }

    /// Parses an expression statement (current position: expression
    /// start).
    fn parse_expr_stmt(&mut self) -> Option<Stmt> {
        let start = self.peek().span;
        // Statement-led string/char-const: an implicit `Print`/`PutChars`
        // call (`PrsStmt`:1201–1203 → `PrsFunCall(cc,NULL,…)`,
        // `PrsExp.HC`:393–411). The literal is the first argument (the
        // format string / char); any further comma-separated expressions
        // are the remaining arguments (no parentheses —
        // `needs_right_paren=FALSE`). The `Print` vs `PutChars` choice and
        // the empty-format/char variable form are M2 sema; M1 captures the
        // head and arguments syntactically.
        let expr = if matches!(self.peek().kind, TokenKind::Str | TokenKind::CharConst) {
            let head_start = self.peek().span;
            let mut fmt = self.parse_expr()?; // the string/char literal
            // Empty-string / empty-char variable-format marker
            // (`PrsExp.HC`:396–406 — `if (!*cc->cur_str) Lex(cc);` for
            // strings, `if (!cc->cur_i64) Lex(cc);` for chars): the empty
            // literal is consumed and the next expression is the format
            // variable (`"" print_str,*q;`, `'' CH_SPACE;` — note the
            // absent comma between the marker and the format).
            let is_marker = matches!(&fmt, Expr::Lit(ExprLit::Str(s)) if s.is_empty())
                || matches!(&fmt, Expr::Lit(ExprLit::Char(0)));
            if is_marker
                && !matches!(
                    self.peek().kind,
                    TokenKind::Punct(Punct::Semicolon | Punct::Comma)
                )
            {
                fmt = self.parse_expr()?;
            }
            let mut args = Vec::new();
            while self.eat_p(Punct::Comma) {
                let astart = self.last.span;
                let e = self.parse_expr()?;
                args.push(Arg {
                    expr: Some(e),
                    span: self.last_span_of(&astart),
                });
            }
            let end = self.last.span;
            Expr::ImplicitCall {
                fmt: Box::new(fmt),
                args,
                span: Span {
                    file: end.file,
                    start: head_start.start,
                    end: end.end,
                },
            }
        } else {
            self.parse_expr()?
        };
        let end = self.last.span;
        self.require_semi()?;
        Some(Stmt::Expr {
            expr,
            span: Span {
                file: end.file,
                start: start.start,
                end: end.end,
            },
        })
    }

    /// Parses a `{ ... }` block.
    fn parse_block(&mut self) -> Option<Block> {
        let open = self.tok(); // '{'
        let mut stmts = Vec::new();
        while !self.failed {
            if self.at_eof() {
                self.err(p_diag::MISSING_RBRACE);
                return None;
            }
            if self.at_p(Punct::RBrace) {
                break;
            }
            if let Some(mut v) = self.parse_stmts() {
                stmts.append(&mut v);
            }
        }
        let close = self.tok(); // '}'
        Some(Block {
            stmts,
            span: Span {
                file: open.span.file,
                start: open.span.start,
                end: close.span.end,
            },
        })
    }

    /// Exactly one statement for a control-flow body: the statement list
    /// wrapper collapses to its single element, or to a block when a
    /// declaration list produced several.
    fn parse_one_stmt(&mut self) -> Option<Stmt> {
        if self.at_eof() {
            self.err(p_diag::MISSING_EXPRESSION);
            return None;
        }
        let start = self.peek().span;
        match self.parse_stmts()? {
            v if v.len() == 1 => v.into_iter().next(),
            v => Some(Stmt::Block(Block {
                stmts: v,
                span: Span {
                    file: start.file,
                    start: start.start,
                    end: self.last.span.end,
                },
            })),
        }
    }

    // ------------------------------------------------------------------
    // Control flow and single statements
    // ------------------------------------------------------------------

    /// `if (expr) stmt [else stmt]` — no `else if` sugar exists
    /// (`PrsIf`, `Compiler/PrsStmt.HC`:459–486).
    fn parse_if(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'if'
        self.expect_p(Punct::LParen, p_diag::EXPECT_LPAREN)?;
        let cond = self.parse_expr()?;
        self.expect_p(Punct::RParen, p_diag::MISSING_RPAREN)?;
        let then = Box::new(self.parse_one_stmt()?);
        let mut els = None;
        if self.peek_kw() == Some(Keyword::Else) {
            self.tok();
            els = Some(Box::new(self.parse_one_stmt()?));
        }
        Some(Stmt::If {
            cond,
            then,
            els,
            span: self.span_from(&start),
        })
    }

    /// `while (expr) stmt` (`PrsWhile`, `Compiler/PrsStmt.HC`:488–506).
    fn parse_while(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'while'
        self.expect_p(Punct::LParen, p_diag::EXPECT_LPAREN)?;
        let cond = self.parse_expr()?;
        self.expect_p(Punct::RParen, p_diag::MISSING_RPAREN)?;
        self.loop_depth += 1;
        let body = Box::new(self.parse_one_stmt()?);
        self.loop_depth -= 1;
        Some(Stmt::While {
            cond,
            body,
            span: self.span_from(&start),
        })
    }

    /// `do stmt while (expr);` — trailing `;` required
    /// (`PrsDoWhile`, `Compiler/PrsStmt.HC`:508–528).
    fn parse_do_while(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'do'
        self.loop_depth += 1;
        let body = Box::new(self.parse_one_stmt()?);
        self.loop_depth -= 1;
        if self.peek_kw() != Some(Keyword::While) {
            self.err(p_diag::MISSING_WHILE);
            return None;
        }
        self.tok();
        self.expect_p(Punct::LParen, p_diag::EXPECT_LPAREN)?;
        let cond = self.parse_expr()?;
        self.expect_p(Punct::RParen, p_diag::MISSING_RPAREN)?;
        self.require_semi()?;
        Some(Stmt::DoWhile {
            body,
            cond,
            span: self.span_from(&start),
        })
    }

    /// `for (init; cond; update) stmt` — init/update are *statements*
    /// (`PrsFor`, `Compiler/PrsStmt.HC`:530–577); `cond` may be empty
    /// (`for (;;)`); update is parsed without a trailing `;`.
    fn parse_for(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'for'
        self.expect_p(Punct::LParen, p_diag::EXPECT_LPAREN)?;
        // Init: a statement consuming its `;` (empty when `;` follows).
        let init = if self.at_p(Punct::Semicolon) {
            self.tok();
            None
        } else {
            Some(Box::new(self.parse_one_stmt()?))
        };
        let cond = if self.at_p(Punct::Semicolon) {
            None
        } else {
            Some(self.parse_expr()?)
        };
        self.expect_p(Punct::Semicolon, p_diag::MISSING_SEMI)?;
        // Update: parsed only when not `)`; no trailing `;`
        // (`Compiler/PrsStmt.HC`:565–568).
        let update = if self.at_p(Punct::RParen) {
            None
        } else {
            Some(Box::new(self.parse_update_stmt()?))
        };
        self.expect_p(Punct::RParen, p_diag::MISSING_RPAREN)?;
        self.loop_depth += 1;
        let body = Box::new(self.parse_one_stmt()?);
        self.loop_depth -= 1;
        Some(Stmt::For {
            init,
            cond,
            update,
            body,
            span: self.span_from(&start),
        })
    }

    /// `break;` — context-checked (`PrsStmt`:1134–1138).
    fn parse_break(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'break'
        if self.loop_depth == 0 {
            self.err(p_diag::BREAK_NOT_ALLOWED);
            return None;
        }
        self.require_semi()?;
        Some(Stmt::Break { span: start.span })
    }

    /// `goto label;` (`PrsStmt`:1112–1122; label resolution is M2).
    fn parse_goto(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'goto'
        let name = self.ident_tok()?;
        self.require_semi()?;
        Some(Stmt::Goto {
            label: Self::ident_from(&name),
            span: start.span,
        })
    }

    /// `return [expr];` — outside a function this is an error
    /// (`PrsStmt`:1090–1093).
    fn parse_return(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'return'
        if !self.in_fun {
            self.err(p_diag::RETURN_NOT_IN_FUN);
            return None;
        }
        let value = if self.at_p(Punct::Semicolon) {
            None
        } else {
            Some(self.parse_expr()?)
        };
        self.require_semi()?;
        Some(Stmt::Return {
            value,
            span: start.span,
        })
    }

    /// `lock stmt` — a *single* statement, braces not required
    /// (`PrsStmt`:965–969).
    fn parse_lock(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'lock'
        let body = Box::new(self.parse_one_stmt()?);
        Some(Stmt::Lock {
            body,
            span: self.span_from(&start),
        })
    }

    /// `try stmt catch stmt` (`PrsTryBlk`, `Compiler/PrsStmt.HC`:843–
    /// 900; SysTry/SysUntry header checks are M2 sema).
    fn parse_try(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'try'
        let body = Box::new(self.parse_one_stmt()?);
        if self.peek_kw() != Some(Keyword::Catch) {
            self.err(p_diag::MISSING_CATCH);
            return None;
        }
        self.tok();
        let catch = Box::new(self.parse_one_stmt()?);
        Some(Stmt::Try {
            body,
            catch,
            span: self.span_from(&start),
        })
    }

    /// `asm { ... }` — parse-only raw token capture with brace-depth
    /// counting. Top level also sets `FSF_ASM` for the *next* function
    /// declaration (`PrsStmt`:946–961); inside a function the block is a
    /// plain asm statement.
    fn parse_asm(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'asm'
        self.expect_p(Punct::LBrace, p_diag::EXPECT_LBRACE)?;
        let mut tokens = Vec::new();
        let mut depth = 1usize;
        loop {
            if self.failed || self.at_eof() {
                self.err(p_diag::MISSING_RBRACE);
                return None;
            }
            let t = self.tok();
            match t.kind {
                // Inner `{`/`}` are captured content (only the outer pair
                // is the delimiter): `asm { ... { ... } ... }` keeps the
                // nested braces for the M4 asm emitter.
                TokenKind::Punct(Punct::LBrace) => {
                    depth += 1;
                    tokens.push(t);
                }
                TokenKind::Punct(Punct::RBrace) => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    tokens.push(t);
                }
                TokenKind::Eof => {
                    self.err(p_diag::MISSING_RBRACE);
                    return None;
                }
                _ => tokens.push(t),
            }
        }
        if !self.in_fun {
            self.pending_asm = true;
        }
        Some(Stmt::Asm(AsmBlock {
            tokens,
            span: self.span_from(&start),
        }))
    }

    /// `no_warn a, b, ...;` (`PrsNoWarn`, `Compiler/PrsStmt.HC`:791–830;
    /// local-var existence is M2 sema).
    fn parse_no_warn(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'no_warn'
        let mut names = Vec::new();
        loop {
            let t = self.peek();
            if t.kind != TokenKind::Ident {
                self.err(p_diag::EXPECT_COMMA);
                return None;
            }
            let name = self.tok();
            names.push(Self::ident_from(&name));
            if self.eat_p(Punct::Comma) {
                continue;
            }
            break;
        }
        self.require_semi()?;
        Some(Stmt::NoWarn {
            names,
            span: start.span,
        })
    }

    /// `for` update clause: an expression statement with the `;` optional
    /// (the reference's update `PrsStmt` runs without `CMPF_PRS_SEMICOLON`,
    /// `Compiler/PrsStmt.HC`:565–568).
    fn parse_update_stmt(&mut self) -> Option<Stmt> {
        let start = self.peek().span;
        let expr = self.parse_expr()?;
        let end = self.last.span;
        self.eat_p(Punct::Semicolon); // tolerated, not required
        Some(Stmt::Expr {
            expr,
            span: Span {
                file: end.file,
                start: start.start,
                end: end.end,
            },
        })
    }

    // ------------------------------------------------------------------
    // switch
    // ------------------------------------------------------------------

    /// `switch (expr) { ... }` or unbound `switch [expr] { ... }`
    /// (`PrsSwitch`, `Compiler/PrsStmt.HC`:578–790). Case-value range and
    /// duplicate-case checks need constant folding + the case table — M2.
    fn parse_switch(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'switch'
        // Header: `(` bound / `[` unbound / error.
        let (nobound, close_punct) = if self.eat_p(Punct::LParen) {
            (false, Punct::RParen)
        } else if self.eat_p(Punct::LBrack) {
            (true, Punct::RBrack)
        } else {
            self.err(p_diag::EXPECT_LPAREN_OR_LBRACK);
            return None;
        };
        let value = self.parse_expr()?;
        self.expect_p(close_punct, p_diag::MISSING_RBRACK)?;
        self.expect_p(Punct::LBrace, p_diag::EXPECT_LBRACE)?;
        // The switch body is a `break`-target scope: the reference rejects
        // `break` only "outside a loop or switch" (`Compiler/PrsStmt.HC`:1136),
        // so `break` in a case body (corpus T8/T9/T23) must parse. Which
        // construct a `break` exits is M2's resolution. Error paths unwind via
        // the `failed` latch (parsing stops at the first D-class error), so the
        // matching decrement is only taken on the success path.
        self.loop_depth += 1;
        let mut items: Vec<SwitchItem> = Vec::new();
        let mut start_depth = 0usize;
        loop {
            if self.failed {
                return None;
            }
            if self.at_eof() {
                self.err(p_diag::MISSING_RBRACE);
                return None;
            }
            if self.at_p(Punct::RBrace) {
                if start_depth > 0 {
                    self.err(p_diag::MISSING_END);
                    return None;
                }
                self.tok(); // '}'
                break;
            }
            match self.peek_kw() {
                Some(Keyword::Case) => {
                    self.tok(); // 'case'
                    if self.at_p(Punct::Colon) {
                        // Null case: `case:` — "next higher int case"
                        // (`Demo/NullCase.HC`; counter semantics M2,
                        // `Compiler/PrsStmt.HC`:681–686).
                        self.tok(); // ':'
                        let (stmts, span) = self.collect_switch_body()?;
                        items.push(SwitchItem::NullCase { stmts, span });
                        continue;
                    }
                    let lo = self.parse_expr()?;
                    let hi = if self.eat_p(Punct::Ellipsis) {
                        Some(self.parse_expr()?)
                    } else {
                        None
                    };
                    self.expect_p(Punct::Colon, p_diag::EXPECT_COLON)?;
                    let (stmts, span) = self.collect_switch_body()?;
                    items.push(SwitchItem::Case {
                        lo,
                        hi,
                        stmts,
                        span,
                    });
                }
                Some(Keyword::Default) => {
                    self.tok(); // 'default' (`dft` is not accepted)
                    self.expect_p(Punct::Colon, p_diag::EXPECT_COLON)?;
                    let (stmts, span) = self.collect_switch_body()?;
                    items.push(SwitchItem::Default { stmts, span });
                }
                Some(Keyword::Start) => {
                    self.tok(); // 'start'
                    self.expect_p(Punct::Colon, p_diag::EXPECT_COLON)?;
                    start_depth += 1;
                    let (stmts, span) = self.collect_switch_body()?;
                    items.push(SwitchItem::Start { stmts, span });
                }
                Some(Keyword::End) => {
                    let end_kw = self.tok(); // 'end'
                    self.expect_p(Punct::Colon, p_diag::EXPECT_COLON)?;
                    if start_depth == 0 {
                        self.err(p_diag::MISSING_END);
                        return None;
                    }
                    start_depth -= 1;
                    items.push(SwitchItem::End { span: end_kw.span });
                }
                _ => {
                    let (stmts, span) = self.collect_switch_body()?;
                    items.push(SwitchItem::Code { stmts, span });
                }
            }
        }
        self.loop_depth -= 1;
        Some(Stmt::Switch(Switch {
            value,
            nobound,
            items,
            span: Span {
                file: start.span.file,
                start: start.span.start,
                end: self.last.span.end,
            },
        }))
    }

    /// Collects statements until the next switch label keyword or `}`.
    /// Returns the statements and their span.
    fn collect_switch_body(&mut self) -> Option<(Vec<Stmt>, Span)> {
        let start = self.peek().span;
        let mut stmts = Vec::new();
        loop {
            if self.failed {
                return None;
            }
            if self.at_eof() {
                self.err(p_diag::MISSING_RBRACE);
                return None;
            }
            if self.at_p(Punct::RBrace) {
                break;
            }
            if matches!(
                self.peek_kw(),
                Some(Keyword::Case | Keyword::Default | Keyword::Start | Keyword::End)
            ) {
                break;
            }
            if let Some(mut v) = self.parse_stmts() {
                stmts.append(&mut v);
            }
        }
        Some((
            stmts,
            Span {
                file: start.file,
                start: start.start,
                end: self.last.span.end,
            },
        ))
    }

    // ------------------------------------------------------------------
    // Declarations
    // ------------------------------------------------------------------

    /// Parses a declaration group starting at the type-name identifier
    /// (current position). Handles functions (`(` after name), variable
    /// lists, function-pointer declarators and inline `class`/`union`
    /// retypes (`PrsType`, `Compiler/PrsVar.HC`:285–380; `PrsGlblVarLst`,
    /// `Compiler/PrsStmt.HC`:209–290).
    fn parse_decl(&mut self, bind: BindKind, flags: FlagAcc) -> Option<DeclOut> {
        // In-function declarations use the locals list semantics (`}`
        // terminates without `;`, `Compiler/PrsVar.HC`:700–711).
        let list_mode = if self.in_fun {
            ListMode::Locals
        } else {
            ListMode::Globals
        };
        // First iteration: the dispatching type-name token.
        let type_tok = self.tok();
        if !self.reject_unimplemented_type(&type_tok) {
            return None;
        }
        let mut base = Self::ident_from(&type_tok);
        let mut out: Vec<Param> = Vec::new();
        let base_span = type_tok.span;
        loop {
            // `reg`/`noreg` prefix (`PrsVar.HC`:476–490).
            let reg = self.parse_reg_prefix()?;
            // Per-declarator stars (`PrsType`:299–306 — stars repeat each
            // list iteration: `I64 *a, *b;`).
            let mut stars = 0u8;
            while self.eat_p(Punct::Star) {
                stars += 1;
                if stars > self.ptr_stars_num() {
                    self.err(p_diag::TOO_MANY_STARS);
                    return None;
                }
            }
            // Inline class/union retype (`PrsType`:313–320 — the class
            // replaces the base; M1 drops the inline class declaration
            // itself, recorded divergence).
            if matches!(self.peek_kw(), Some(Keyword::Union) | Some(Keyword::Class)) {
                if let DeclOut::Class(cd) = self.parse_class()? {
                    base = cd.name.clone();
                }
                continue;
            }
            // Function-pointer declarator: `(*name)(params)`.
            if self.at_p(Punct::LParen) {
                self.tok(); // '('
                if !self.eat_p(Punct::Star) {
                    self.err(p_diag::EXPECT_STAR);
                    return None;
                }
                let mut fstars = 1u8;
                while self.eat_p(Punct::Star) {
                    fstars += 1;
                    if fstars > self.ptr_stars_num() {
                        self.err(p_diag::TOO_MANY_STARS);
                        return None;
                    }
                }
                let name = match self.peek().kind {
                    TokenKind::Ident => Some(Self::ident_from(&self.tok())),
                    TokenKind::Punct(
                        Punct::Comma | Punct::Semicolon | Punct::RParen | Punct::RBrace,
                    ) => None, // `_anon_` slot
                    _ => {
                        self.err(p_diag::EXPECT_IDENT);
                        return None;
                    }
                };
                self.expect_p(Punct::RParen, p_diag::MISSING_RPAREN)?;
                self.expect_p(Punct::LParen, p_diag::EXPECT_LPAREN)?;
                let (params, variadic, psig) = self.parse_param_list()?;
                let ty = Ty {
                    stars: 0,
                    base: TyBase::FunPtr(Box::new(FunSig {
                        stars: fstars - 1,
                        ret: Box::new(Ty {
                            stars: 0,
                            base: TyBase::Named(base.clone()),
                            span: base_span,
                        }),
                        params,
                        variadic,
                        span: psig,
                    })),
                    span: base_span,
                };
                let dims = self.parse_dims(list_mode)?;
                let init = if self.eat_p(Punct::Equ) {
                    Some(self.parse_init()?)
                } else {
                    None
                };
                out.push(Param {
                    ty,
                    name,
                    dims,
                    init,
                    reg,
                    static_: flags.static_,
                    span: base_span,
                });
                if !self.list_separator(list_mode)? {
                    break;
                }
                continue;
            }
            // Name (required for global variables).
            let name = match self.peek().kind {
                TokenKind::Ident => Some(Self::ident_from(&self.tok())),
                _ => {
                    self.err(p_diag::EXPECT_IDENT);
                    return None;
                }
            };
            // Function declaration: `(` after name+type.
            if self.at_p(Punct::LParen) {
                self.tok(); // '(' (PrsDotParams consumes it)
                let (params, variadic, _psig) = self.parse_param_list()?;
                let ret = Ty {
                    stars,
                    base: TyBase::Named(base.clone()),
                    span: base_span,
                };
                // Body: `{` block, `;` declaration-only, or a single
                // statement (the reference's post-params `PrsStmt` accepts
                // any statement; non-block bodies are wrapped).
                let body = if self.eat_p(Punct::Semicolon) {
                    None
                } else {
                    let saved_fun = self.in_fun;
                    let saved_depth = self.loop_depth;
                    self.in_fun = true;
                    self.loop_depth = 0;
                    let r = self.parse_one_stmt();
                    self.in_fun = saved_fun;
                    self.loop_depth = saved_depth;
                    match r? {
                        Stmt::Block(b) => Some(b),
                        other => Some(Block {
                            stmts: vec![other],
                            span: self.last_span_of(&base_span),
                        }),
                    }
                };
                return Some(DeclOut::Fun(Box::new(FunDecl {
                    flags: {
                        let mut f = flags.fun_flags();
                        if self.pending_asm {
                            f.asm = true;
                            self.pending_asm = false;
                        }
                        f
                    },
                    bind,
                    target: None,
                    opcode: None,
                    ret,
                    name,
                    params,
                    variadic,
                    body,
                    span: self.last_span_of(&base_span),
                })));
            }
            // Variable declarator.
            let dims = self.parse_dims(list_mode)?;
            let init = if self.eat_p(Punct::Equ) {
                Some(self.parse_init()?)
            } else {
                None
            };
            out.push(Param {
                ty: Ty {
                    stars,
                    base: TyBase::Named(base.clone()),
                    span: base_span,
                },
                name,
                dims,
                init,
                reg,
                static_: flags.static_,
                span: base_span,
            });
            if !self.list_separator(list_mode)? {
                break;
            }
        }
        Some(DeclOut::Vars(out))
    }

    /// Span ending at the most recently consumed token, starting from
    /// `start`.
    fn last_span_of(&self, start: &Span) -> Span {
        Span {
            file: start.file,
            start: start.start,
            end: self.last.span.end,
        }
    }

    /// List separator handling. Returns `true` to continue the list,
    /// `false` when the list ended (terminator consumed). Errors (ID 44)
    /// on anything else.
    fn list_separator(&mut self, mode: ListMode) -> Option<bool> {
        if self.eat_p(Punct::Comma) {
            return Some(true);
        }
        match mode {
            ListMode::Globals => {
                if self.eat_p(Punct::Semicolon) {
                    return Some(false);
                }
                self.err(p_diag::MISSING_SEMI);
                None
            }
            ListMode::Locals => {
                if self.eat_p(Punct::Semicolon) {
                    return Some(false);
                }
                if self.at_p(Punct::RBrace) {
                    self.tok(); // consumed (`PrsVar.HC`:700–703)
                    return Some(false);
                }
                self.err(p_diag::MISSING_SEMI);
                None
            }
            ListMode::Params | ListMode::ClassMembers => {
                if self.eat_p(Punct::Semicolon) {
                    // `;` continues the list (`PrsVar.HC`:704–711).
                    return Some(true);
                }
                if self.at_p(Punct::RBrace) || self.at_p(Punct::RParen) {
                    self.tok();
                    return Some(false);
                }
                self.err(p_diag::MISSING_SEMI);
                None
            }
        }
    }

    /// Array dimensions: `[expr]` / `[]` repeated (`PrsArrayDims`).
    /// Parameters reject dims with ID 31 (`PrsVar.HC`:257).
    fn parse_dims(&mut self, mode: ListMode) -> Option<Vec<ArrayDim>> {
        let mut dims = Vec::new();
        while self.at_p(Punct::LBrack) {
            if mode == ListMode::Params {
                self.err(p_diag::NO_ARRAYS_IN_ARGS);
                return None;
            }
            let open = self.tok(); // '['
            let count = if self.at_p(Punct::RBrack) {
                None
            } else {
                Some(self.parse_expr()?)
            };
            self.expect_p(Punct::RBrack, p_diag::MISSING_RBRACK)?;
            dims.push(ArrayDim {
                count,
                span: self.last_span_of(&open.span),
            });
        }
        Some(dims)
    }

    /// `reg`/`noreg` prefix (repeats; `reg <name>` records a register
    /// name from `ST_U64_REGS`, `Compiler/CInit.HC`:222–223 — M1 records
    /// without validating).
    fn parse_reg_prefix(&mut self) -> Option<RegSpec> {
        let mut spec = RegSpec::default();
        loop {
            match self.peek_kw() {
                Some(Keyword::Reg) => {
                    self.tok();
                    spec.kind = Some(RegKeyword::Reg);
                    // Consume a register name only when it is one of the
                    // 15 `ST_U64_REGS` names (the reference's DefineMatch
                    // gate, `Compiler/PrsVar.HC`:483–490).
                    let t = self.peek();
                    if t.kind == TokenKind::Ident && REG_NAMES.contains(&t.ident_name()) {
                        let r = self.tok();
                        spec.reg = Some(Self::ident_from(&r));
                    }
                }
                Some(Keyword::NoReg) => {
                    self.tok();
                    spec.kind = Some(RegKeyword::NoReg);
                }
                _ => break,
            }
        }
        Some(spec)
    }

    /// Parses `( params )` including both parens; returns the parameter
    /// list, the variadic flag, and the signature span.
    fn parse_param_list(&mut self) -> Option<(Vec<Param>, bool, Span)> {
        let open = self.last.clone(); // '(' just consumed by caller
        let mut params = Vec::new();
        let mut variadic = false;
        loop {
            if self.failed {
                return None;
            }
            if self.at_eof() {
                self.err(p_diag::EXPECT_RPAREN);
                return None;
            }
            if self.eat_p(Punct::RParen) {
                break;
            }
            while self.eat_p(Punct::Semicolon) {
                continue; // `;` skipped inside the list
            }
            if self.at_p(Punct::Ellipsis) {
                self.tok();
                variadic = true;
                self.eat_p(Punct::RParen); // optional close (PrsDotDotDot)
                break;
            }
            let reg = self.parse_reg_prefix()?;
            let p = self.parse_param_one(reg)?;
            params.push(p);
            if self.eat_p(Punct::Comma) {
                continue;
            }
            if self.at_p(Punct::RParen) || self.at_p(Punct::RBrace) {
                continue; // next iteration consumes the closer
            }
            self.err(p_diag::MISSING_SEMI);
            return None;
        }
        Some((params, variadic, self.last_span_of(&open.span)))
    }

    /// One parameter: type, stars, optional fun-pointer form, optional
    /// name (`_anon_`), default argument.
    fn parse_param_one(&mut self, reg: RegSpec) -> Option<Param> {
        let t = self.peek();
        if t.kind != TokenKind::Ident {
            self.err(p_diag::EXPECT_TYPE);
            return None;
        }
        let type_tok = self.tok();
        if !self.reject_unimplemented_type(&type_tok) {
            return None;
        }
        let base = Self::ident_from(&type_tok);
        let base_span = type_tok.span;
        let mut stars = 0u8;
        while self.eat_p(Punct::Star) {
            stars += 1;
            if stars > self.ptr_stars_num() {
                self.err(p_diag::TOO_MANY_STARS);
                return None;
            }
        }
        // Function-pointer parameter: `Type (*name)(params)`.
        if self.at_p(Punct::LParen) {
            self.tok(); // '('
            if !self.eat_p(Punct::Star) {
                self.err(p_diag::EXPECT_STAR);
                return None;
            }
            let mut fstars = 1u8;
            while self.eat_p(Punct::Star) {
                fstars += 1;
                if fstars > self.ptr_stars_num() {
                    self.err(p_diag::TOO_MANY_STARS);
                    return None;
                }
            }
            let name = match self.peek().kind {
                TokenKind::Ident => Some(Self::ident_from(&self.tok())),
                TokenKind::Punct(
                    Punct::Comma | Punct::Semicolon | Punct::RParen | Punct::RBrace,
                ) => None,
                _ => {
                    self.err(p_diag::EXPECT_IDENT);
                    return None;
                }
            };
            self.expect_p(Punct::RParen, p_diag::MISSING_RPAREN)?;
            self.expect_p(Punct::LParen, p_diag::EXPECT_LPAREN)?;
            let (params, variadic, psig) = self.parse_param_list()?;
            let init = self.parse_default_arg()?;
            return Some(Param {
                ty: Ty {
                    stars: 0,
                    base: TyBase::FunPtr(Box::new(FunSig {
                        stars: fstars - 1,
                        ret: Box::new(Ty {
                            stars,
                            base: TyBase::Named(base),
                            span: base_span,
                        }),
                        params,
                        variadic,
                        span: psig,
                    })),
                    span: base_span,
                },
                name,
                dims: Vec::new(),
                init,
                reg,
                static_: false,
                span: base_span,
            });
        }
        let name = match self.peek().kind {
            TokenKind::Ident => Some(Self::ident_from(&self.tok())),
            TokenKind::Punct(Punct::Comma | Punct::Semicolon | Punct::RParen | Punct::RBrace) => {
                None
            } // `_anon_` slot (`PrsVar.HC`:340–347)
            _ => {
                self.err(p_diag::EXPECT_IDENT);
                return None;
            }
        };
        // Arrays are rejected in fun args ("No arrays allowed in fun args
        // ", ID 31 — `PrsVar.HC`:257 via `parse_dims` ListMode::Params).
        let dims = self.parse_dims(ListMode::Params)?;
        let init = self.parse_default_arg()?;
        Some(Param {
            ty: Ty {
                stars,
                base: TyBase::Named(base),
                span: base_span,
            },
            name,
            dims,
            init,
            reg,
            static_: false,
            span: base_span,
        })
    }

    /// `= default` for a parameter: `lastclass` keyword or expression
    /// (`PrsVar.HC`:630–655; constant folding is M2).
    fn parse_default_arg(&mut self) -> Option<Option<Expr>> {
        if !self.eat_p(Punct::Equ) {
            return Some(None);
        }
        if self.peek_kw() == Some(Keyword::LastClass) {
            let t = self.tok();
            return Some(Some(Expr::Ident(Self::ident_from(&t))));
        }
        Some(Some(self.parse_expr()?))
    }

    /// A declaration initializer: `= expr` or `= { item, … }` (aggregate).
    /// The brace form parses recursively — each item is an expression or a
    /// nested list (trailing commas and the empty `{}` are accepted, as in
    /// the reference's `while (cc->token!='}')` loop,
    /// `Compiler/PrsVar.HC`:154–197). Type-driven layout and IR emission
    /// are M2; M1 captures the structure as [`Expr::InitList`]. The `=` is
    /// *not* consumed (callers gate on it).
    fn parse_init(&mut self) -> Option<Expr> {
        if !self.at_p(Punct::LBrace) {
            return self.parse_expr();
        }
        let open = self.tok(); // '{'
        let mut items = Vec::new();
        loop {
            if self.failed {
                return None;
            }
            if self.at_eof() {
                self.err(p_diag::MISSING_RBRACE);
                return None;
            }
            if self.at_p(Punct::RBrace) {
                self.tok(); // '}'
                break;
            }
            items.push(self.parse_init()?);
            if self.eat_p(Punct::Comma) {
                continue;
            }
            self.expect_p(Punct::RBrace, p_diag::MISSING_RBRACE)?;
            break;
        }
        let end = self.last.span;
        Some(Expr::InitList {
            items,
            span: Span {
                file: end.file,
                start: open.span.start,
                end: end.end,
            },
        })
    }

    // ------------------------------------------------------------------
    // class / union, extern family, _intern
    // ------------------------------------------------------------------

    /// `class|union Name [: Base] { members } [vars];`
    /// (`PrsClass`, `Compiler/PrsStmt.HC`:1–61; member list via
    /// `PrsVarLst` `PRS1B_CLASS`). No braces around the member list are
    /// required by the reference beyond the conventional `{`/`}` (the
    /// list entry skips one `(`/`{` and terminates at `}`);
    /// `Compiler/PrsVar.HC`:455–459.
    fn parse_class(&mut self) -> Option<DeclOut> {
        let start = self.tok(); // 'class' | 'union'
        let kind = match keyword_from_name(start.ident_name()).map(|(k, _)| k) {
            Some(Keyword::Union) => ClassKind::Union,
            _ => ClassKind::Class,
        };
        let name_tok = self.ident_tok()?; // ID 47 (`PrsClass`:3–4)
        let name = Self::ident_from(&name_tok);
        // The class name becomes visible to the declaration heuristic for
        // the rest of the unit (single-pass order sensitivity matches the
        // reference's JIT symbol table).
        if !self.declared_types.iter().any(|n| **n == *name.name) {
            self.declared_types.push(name.name.clone());
        }
        // Optional single base class (`PrsClass`:48–55).
        if self.eat_p(Punct::Colon) {
            let b = self.peek();
            if b.kind != TokenKind::Ident {
                self.err(p_diag::INVALID_CLASS);
                return None;
            }
            let _ = self.tok();
            if self.at_p(Punct::Comma) {
                self.err(p_diag::ONE_BASE_CLASS);
                return None;
            }
        }
        // Member list: the list entry skips one `(`/`{` and runs to `}`
        // (`PrsVar.HC`:455–459, 700–703).
        if self.at_p(Punct::LBrace) || self.at_p(Punct::LParen) {
            self.tok();
        }
        let members = self.parse_class_members()?;
        // Trailing var list of the class type (`PrsStmt`:1148–1152);
        // otherwise `;` (`sm_semicolon`).
        let mut tail_vars = Vec::new();
        if !self.at_p(Punct::Semicolon) && self.peek().kind == TokenKind::Ident {
            tail_vars = self.parse_class_tail_vars(&name)?;
        } else if !self.eat_p(Punct::Semicolon) {
            self.err(p_diag::MISSING_SEMI);
            return None;
        }
        Some(DeclOut::Class(Box::new(ClassDecl {
            kind,
            name,
            members,
            tail_vars,
            span: self.last_span_of(&start.span),
        })))
    }

    /// Trailing variables after a class body (`class Foo {...} a, b;`):
    /// the reference continues into `PrsGlblVarLst` with the class type
    /// (`Compiler/PrsStmt.HC`:1149–1152).
    fn parse_class_tail_vars(&mut self, class_name: &Ident) -> Option<Vec<Param>> {
        let mut out = Vec::new();
        loop {
            let mut stars = 0u8;
            while self.eat_p(Punct::Star) {
                stars += 1;
                if stars > self.ptr_stars_num() {
                    self.err(p_diag::TOO_MANY_STARS);
                    return None;
                }
            }
            let name = match self.peek().kind {
                TokenKind::Ident => Some(Self::ident_from(&self.tok())),
                _ => {
                    self.err(p_diag::EXPECT_IDENT);
                    return None;
                }
            };
            let dims = self.parse_dims(ListMode::Globals)?;
            let init = if self.eat_p(Punct::Equ) {
                Some(self.parse_init()?)
            } else {
                None
            };
            out.push(Param {
                ty: Ty {
                    stars,
                    base: TyBase::Named(class_name.clone()),
                    span: class_name.span,
                },
                name,
                dims,
                init,
                reg: RegSpec::default(),
                static_: false,
                span: class_name.span,
            });
            if !self.list_separator(ListMode::Globals)? {
                break;
            }
        }
        Some(out)
    }

    /// Class/union member list (`PrsVarLst` `PRS1B_CLASS`,
    /// `Compiler/PrsVar.HC`:452–716): `;`-skipping, `$$=expr;` offsets,
    /// anonymous nested unions, declarators with member metadata, `,`/`;`
    /// separated, terminated by `}` (consumed).
    fn parse_class_members(&mut self) -> Option<Vec<ClassMember>> {
        let mut members = Vec::new();
        loop {
            if self.failed {
                return None;
            }
            // `;` entries are skipped at the list top (`PrsVar.HC`:429–430).
            while self.eat_p(Punct::Semicolon) {}
            // `$$=expr;` explicit member offset (`PrsVar.HC`:431–445).
            while self.eat_p(Punct::Dollar) {
                self.expect_p(Punct::Equ, p_diag::EXPECT_EQ)?;
                let e = self.parse_expr()?;
                self.require_semi()?;
                members.push(ClassMember::Offset(e));
            }
            // The list ends at the delimiter that opened it
            // (`PrsVar.HC`:446–449 — both `)` and `}` terminate).
            if self.at_p(Punct::RBrace) || self.at_p(Punct::RParen) {
                self.tok();
                break;
            }
            // `reg`/`noreg` member register specs (`PrsVar.HC`:451–466).
            let reg = self.parse_reg_prefix()?;
            // Anonymous nested union (`PrsVar.HC`:479–484).
            if self.peek_kw() == Some(Keyword::Union) {
                self.tok(); // 'union'
                if self.at_p(Punct::LBrace) || self.at_p(Punct::LParen) {
                    self.tok();
                }
                let inner = self.parse_class_members()?;
                members.push(ClassMember::Union(inner));
                continue;
            }
            // Declarator with the class's shared type per member: the
            // type is read once per comma group (`I64 a, b, *c;` —
            // `PrsVar.HC` member lists keep the type across `,`). EOF
            // reaches the type check and raises "Expecting type at "
            // (ID 35), matching the reference's TK_IDENT gate.
            let t = self.peek();
            if t.kind != TokenKind::Ident {
                self.err(p_diag::EXPECT_TYPE);
                return None;
            }
            let type_tok = self.tok();
            if !self.reject_unimplemented_type(&type_tok) {
                return None;
            }
            let base = Self::ident_from(&type_tok);
            let base_span = type_tok.span;
            loop {
                let mut stars = 0u8;
                while self.eat_p(Punct::Star) {
                    stars += 1;
                    if stars > self.ptr_stars_num() {
                        self.err(p_diag::TOO_MANY_STARS);
                        return None;
                    }
                }
                let param = if self.at_p(Punct::LParen) {
                    // Fun-pointer member: `U0 (*derive)(...)` — the class's
                    // method form (`Kernel/KernelA.HH`:281).
                    self.tok(); // '('
                    if !self.eat_p(Punct::Star) {
                        self.err(p_diag::EXPECT_STAR);
                        return None;
                    }
                    let mut fstars = 1u8;
                    while self.eat_p(Punct::Star) {
                        fstars += 1;
                        if fstars > self.ptr_stars_num() {
                            self.err(p_diag::TOO_MANY_STARS);
                            return None;
                        }
                    }
                    let name = match self.peek().kind {
                        TokenKind::Ident => Some(Self::ident_from(&self.tok())),
                        TokenKind::Punct(
                            Punct::Comma | Punct::Semicolon | Punct::RParen | Punct::RBrace,
                        ) => None,
                        _ => {
                            self.err(p_diag::EXPECT_IDENT);
                            return None;
                        }
                    };
                    self.expect_p(Punct::RParen, p_diag::MISSING_RPAREN)?;
                    self.expect_p(Punct::LParen, p_diag::EXPECT_LPAREN)?;
                    let (params, variadic, psig) = self.parse_param_list()?;
                    Param {
                        ty: Ty {
                            stars: 0,
                            base: TyBase::FunPtr(Box::new(FunSig {
                                stars: fstars - 1,
                                ret: Box::new(Ty {
                                    stars,
                                    base: TyBase::Named(base.clone()),
                                    span: base_span,
                                }),
                                params,
                                variadic,
                                span: psig,
                            })),
                            span: base_span,
                        },
                        name,
                        dims: Vec::new(),
                        init: None,
                        reg: reg.clone(),
                        static_: false,
                        span: base_span,
                    }
                } else {
                    let name = match self.peek().kind {
                        TokenKind::Ident => Some(Self::ident_from(&self.tok())),
                        TokenKind::Punct(
                            Punct::Comma | Punct::Semicolon | Punct::RParen | Punct::RBrace,
                        ) => None,
                        _ => {
                            self.err(p_diag::EXPECT_IDENT);
                            return None;
                        }
                    };
                    let dims = self.parse_dims(ListMode::ClassMembers)?;
                    Param {
                        ty: Ty {
                            stars,
                            base: TyBase::Named(base.clone()),
                            span: base_span,
                        },
                        name,
                        dims,
                        init: None,
                        reg: reg.clone(),
                        static_: false,
                        span: base_span,
                    }
                };
                members.push(ClassMember::Var(param));
                // Member metadata: `while (TK_IDENT) { name [string|expr] }`
                // (`PrsVar.HC`:660–676) — parsed and dropped (M2 records).
                while self.peek().kind == TokenKind::Ident {
                    let _ = self.tok();
                    if self.peek().kind == TokenKind::Str {
                        let _ = self.tok();
                    } else {
                        let _ = self.parse_expr()?;
                    }
                }
                // `,` continues the declarator list with the same type.
                if self.eat_p(Punct::Comma) {
                    continue;
                }
                break;
            }
            // Separator: `;` continues the member list, `}`/`)` terminate.
            if self.eat_p(Punct::Semicolon) {
                continue;
            }
            if self.at_p(Punct::RBrace) || self.at_p(Punct::RParen) {
                continue; // next iteration consumes the closer
            }
            self.err(p_diag::MISSING_SEMI);
            return None;
        }
        Some(members)
    }

    /// `extern`/`import`/`_extern`/`_import`/`_intern` binding
    /// declarations (`PrsStmt`:993–1064). Sys-sym validation for the
    /// `_`-family targets is M2 (M1 checks identifier presence only);
    /// `import not needed at ` (ID 17) is an AOT-mode check — deferred.
    fn parse_extern(&mut self, kind: BindKind, flags: FlagAcc) -> Option<Stmt> {
        let start = self.tok(); // keyword
        if self.in_fun {
            self.err(p_diag::NOT_ALLOWED_IN_FUN);
            return None;
        }
        // `_extern`/`_import`: leading system-sym identifier.
        let target = match kind {
            BindKind::UnderscoreExtern | BindKind::UnderscoreImport => {
                let t = self.peek();
                if t.kind != TokenKind::Ident {
                    self.err(p_diag::EXPECT_SYS_SYM);
                    return None;
                }
                Some(Self::ident_from(&self.tok()))
            }
            _ => None,
        };
        // `_intern`: opcode expression first (`PrsStmt`:1057).
        let opcode = if kind == BindKind::Intern {
            Some(self.parse_expr()?)
        } else {
            None
        };
        let decls = self.parse_extern_items(kind, target.as_ref(), opcode, flags)?;
        Some(Stmt::Extern(ExternDecl {
            kind,
            target,
            opcode: None,
            decls,
            span: self.last_span_of(&start.span),
        }))
    }

    /// Parses the declaration tail of an `extern`-family statement.
    fn parse_extern_items(
        &mut self,
        kind: BindKind,
        target: Option<&Ident>,
        opcode: Option<Expr>,
        flags: FlagAcc,
    ) -> Option<Vec<ExternItem>> {
        // `extern class Foo {...};` forward form (`PrsStmt`:1030–1035).
        if matches!(self.peek_kw(), Some(Keyword::Class) | Some(Keyword::Union))
            && let DeclOut::Class(cd) = self.parse_class()?
        {
            return Some(vec![ExternItem::Class(cd)]);
        }
        // Type-name token, then the shared declaration machinery.
        let t = self.peek();
        if t.kind != TokenKind::Ident {
            self.err(p_diag::EXPECT_TYPE);
            return None;
        }
        match self.parse_decl(kind, flags)? {
            DeclOut::Fun(mut f) => {
                f.target = target.cloned();
                f.opcode = opcode;
                Some(vec![ExternItem::Fun(*f)])
            }
            DeclOut::Vars(v) => Some(v.into_iter().map(ExternItem::Var).collect::<Vec<_>>()),
            DeclOut::Class(cd) => Some(vec![ExternItem::Class(cd)]),
        }
    }

    /// `_intern opcode Type decls;` (`PrsStmt`:1056–1063).
    fn parse_intern(&mut self, flags: FlagAcc) -> Option<Stmt> {
        self.parse_extern(BindKind::Intern, flags)
    }

    /// Converts a parsed declaration into its statement list (variable
    /// lists flatten into sibling `Stmt::VarDecl`s).
    fn decl_to_stmts(out: DeclOut) -> Vec<Stmt> {
        match out {
            DeclOut::Fun(f) => vec![Stmt::FunDecl(*f)],
            DeclOut::Vars(v) => v.into_iter().map(Stmt::VarDecl).collect(),
            DeclOut::Class(c) => vec![Stmt::ClassDecl(c)],
        }
    }

    // ------------------------------------------------------------------
    // Expressions
    // ------------------------------------------------------------------
    //
    // Precedence levels follow the reference `PREC_*` table (lower value =
    // tighter); the ladder below runs loosest → tightest:
    //
    //   assign (right) < `||` < `^^` < `&&` < `==`/`!=` < comparisons <
    //   `+`/`-` < `|` < `^` < `&` < `*`/`/`/`%` < `<<`/`>>`/`` ` ``
    //   (`` ` `` right-assoc) < unary < postfix < primary.

    /// Entry point: parses a full expression.
    fn parse_expr(&mut self) -> Option<Expr> {
        self.parse_assign()
    }

    /// Span from `s0` through the most recently consumed token.
    fn expr_span(&self, s0: Span) -> Span {
        Span {
            file: s0.file,
            start: s0.start,
            end: self.last.span.end,
        }
    }

    /// Assignment (`=` family): right-associative, loosest of all
    /// (PREC_ASSIGN 0x3C).
    fn parse_assign(&mut self) -> Option<Expr> {
        let s0 = self.peek().span;
        let lhs = self.parse_or_or()?;
        let op = match self.peek().kind {
            TokenKind::Punct(p) => match Self::assign_op(p) {
                Some(op) => op,
                None => return Some(lhs),
            },
            _ => return Some(lhs),
        };
        let _ = self.tok();
        let value = self.parse_assign()?;
        Some(Expr::Assign {
            op,
            target: Box::new(lhs),
            value: Box::new(value),
            span: self.expr_span(s0),
        })
    }

    /// Maps an assignment punctuation token to its [`AssignOp`].
    const fn assign_op(p: Punct) -> Option<AssignOp> {
        Some(match p {
            Punct::Equ => AssignOp::Equ,
            Punct::AddEqu => AssignOp::Add,
            Punct::SubEqu => AssignOp::Sub,
            Punct::MulEqu => AssignOp::Mul,
            Punct::DivEqu => AssignOp::Div,
            Punct::ModEqu => AssignOp::Mod,
            Punct::AndEqu => AssignOp::BitAnd,
            Punct::OrEqu => AssignOp::Or,
            Punct::XorEqu => AssignOp::Xor,
            Punct::ShlEqu => AssignOp::Shl,
            Punct::ShrEqu => AssignOp::Shr,
            _ => return None,
        })
    }

    /// `||` (PREC_OR_OR).
    fn parse_or_or(&mut self) -> Option<Expr> {
        self.parse_binary_level(&[Punct::OrOr], BinOp::OrOr, Self::parse_xor_xor)
    }

    /// `^^` (PREC_XOR_XOR).
    fn parse_xor_xor(&mut self) -> Option<Expr> {
        self.parse_binary_level(&[Punct::XorXor], BinOp::XorXor, Self::parse_and_and)
    }

    /// `&&` (PREC_AND_AND).
    fn parse_and_and(&mut self) -> Option<Expr> {
        self.parse_binary_level(&[Punct::AndAnd], BinOp::AndAnd, Self::parse_cmp2)
    }

    /// `==`/`!=` (PREC_CMP2).
    fn parse_cmp2(&mut self) -> Option<Expr> {
        self.parse_binary_level(
            &[Punct::EquEqu, Punct::NotEqu],
            BinOp::EquEqu, // refined below by the operator
            Self::parse_cmp,
        )
    }

    /// `<`/`>`/`<=`/`>=` (PREC_CMP).
    fn parse_cmp(&mut self) -> Option<Expr> {
        self.parse_binary_level(
            &[
                Punct::Less,
                Punct::Greater,
                Punct::LessEqu,
                Punct::GreaterEqu,
            ],
            BinOp::Less, // refined below by the operator
            Self::parse_add,
        )
    }

    /// `+`/`-` (PREC_ADD).
    fn parse_add(&mut self) -> Option<Expr> {
        self.parse_binary_level(&[Punct::Plus, Punct::Minus], BinOp::Add, Self::parse_pipe)
    }

    /// `|` (PREC_OR — *tighter* than `+`, a HolyC divergence from C).
    fn parse_pipe(&mut self) -> Option<Expr> {
        self.parse_binary_level(&[Punct::Pipe], BinOp::Or, Self::parse_caret)
    }

    /// `^` (PREC_XOR).
    fn parse_caret(&mut self) -> Option<Expr> {
        self.parse_binary_level(&[Punct::Caret], BinOp::Xor, Self::parse_amp)
    }

    /// `&` (PREC_AND).
    fn parse_amp(&mut self) -> Option<Expr> {
        self.parse_binary_level(&[Punct::Amp], BinOp::BitAnd, Self::parse_mul)
    }

    /// `*`/`/`/`%` (PREC_MUL).
    fn parse_mul(&mut self) -> Option<Expr> {
        self.parse_binary_level(
            &[Punct::Star, Punct::Slash, Punct::Percent],
            BinOp::Mul, // refined below by the operator
            Self::parse_shift,
        )
    }

    /// `<<`/`>>`/`` ` `` (PREC_EXP — *tightest* binary level; `` ` `` is
    /// right-associative, shifts left).
    fn parse_shift(&mut self) -> Option<Expr> {
        let s0 = self.peek().span;
        let mut lhs = self.parse_unary()?;
        loop {
            if self.failed {
                return None;
            }
            let node = match self.peek().kind {
                TokenKind::Punct(Punct::Shl) => {
                    let _ = self.tok();
                    let rhs = self.parse_unary()?;
                    Expr::Binary {
                        op: BinOp::Shl,
                        lhs: Box::new(lhs),
                        rhs: Box::new(rhs),
                        span: self.expr_span(s0),
                    }
                }
                TokenKind::Punct(Punct::Shr) => {
                    let _ = self.tok();
                    let rhs = self.parse_unary()?;
                    Expr::Binary {
                        op: BinOp::Shr,
                        lhs: Box::new(lhs),
                        rhs: Box::new(rhs),
                        span: self.expr_span(s0),
                    }
                }
                TokenKind::Punct(Punct::Power) => {
                    let _ = self.tok();
                    // Right-associative: recurse.
                    let rhs = self.parse_shift()?;
                    Expr::Binary {
                        op: BinOp::Pow,
                        lhs: Box::new(lhs),
                        rhs: Box::new(rhs),
                        span: self.expr_span(s0),
                    }
                }
                _ => break,
            };
            lhs = node;
        }
        Some(lhs)
    }

    /// Generic left-associative binary level: parses `next` operands
    /// separated by any of `ops` (all producing `binop` — levels with
    /// distinct operators refine via [`Parser::refine_binary`]).
    fn parse_binary_level(
        &mut self,
        ops: &[Punct],
        binop: BinOp,
        next: fn(&mut Self) -> Option<Expr>,
    ) -> Option<Expr> {
        let s0 = self.peek().span;
        let mut lhs = next(self)?;
        loop {
            if self.failed {
                return None;
            }
            let p = match self.peek().kind {
                TokenKind::Punct(p) if ops.contains(&p) => p,
                _ => break,
            };
            let _ = self.tok();
            let rhs = next(self)?;
            lhs = Expr::Binary {
                op: Self::binop_for(p).unwrap_or(binop),
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span: self.expr_span(s0),
            };
        }
        Some(lhs)
    }

    /// Maps a binary punctuation token to its [`BinOp`].
    const fn binop_for(p: Punct) -> Option<BinOp> {
        Some(match p {
            Punct::OrOr => BinOp::OrOr,
            Punct::XorXor => BinOp::XorXor,
            Punct::AndAnd => BinOp::AndAnd,
            Punct::EquEqu => BinOp::EquEqu,
            Punct::NotEqu => BinOp::NotEqu,
            Punct::Less => BinOp::Less,
            Punct::Greater => BinOp::Greater,
            Punct::LessEqu => BinOp::LessEqu,
            Punct::GreaterEqu => BinOp::GreaterEqu,
            Punct::Shl => BinOp::Shl,
            Punct::Shr => BinOp::Shr,
            Punct::Power => BinOp::Pow,
            Punct::Plus => BinOp::Add,
            Punct::Minus => BinOp::Sub,
            Punct::Star => BinOp::Mul,
            Punct::Slash => BinOp::Div,
            Punct::Percent => BinOp::Mod,
            Punct::Pipe => BinOp::Or,
            Punct::Caret => BinOp::Xor,
            Punct::Amp => BinOp::BitAnd,
            _ => return None,
        })
    }

    /// Prefix unary operators (PREC_UNARY_PRE); `+` is a no-op
    /// (`Compiler/PrsExp.HC`:745).
    fn parse_unary(&mut self) -> Option<Expr> {
        let s0 = self.peek().span;
        let op = match self.peek().kind {
            TokenKind::Punct(Punct::Not) => UnOp::Not,
            TokenKind::Punct(Punct::Tilde) => UnOp::BCompl,
            TokenKind::Punct(Punct::Minus) => UnOp::Neg,
            TokenKind::Punct(Punct::Plus) => UnOp::Plus,
            TokenKind::Punct(Punct::Star) => UnOp::Deref,
            TokenKind::Punct(Punct::Amp) => UnOp::Addr,
            TokenKind::Punct(Punct::PlusPlus) => UnOp::PreInc,
            TokenKind::Punct(Punct::MinusMinus) => UnOp::PreDec,
            _ => return self.parse_postfix(),
        };
        let _ = self.tok();
        let e = self.parse_unary()?;
        Some(Expr::Unary {
            op,
            expr: Box::new(e),
            span: self.expr_span(s0),
        })
    }

    /// Postfix modifiers (PREC_UNARY_POST): calls, casts, subscripts,
    /// member access, `++`/`--`.
    fn parse_postfix(&mut self) -> Option<Expr> {
        let mut e = self.parse_primary()?;
        loop {
            if self.failed {
                return None;
            }
            let s0 = self.peek().span;
            match self.peek().kind {
                TokenKind::Punct(Punct::LParen) => {
                    // Cast vs call: syntactic in M1 (module docs).
                    if let Some(ty) = self.try_cast() {
                        e = Expr::Cast {
                            expr: Box::new(e),
                            ty,
                            span: self.expr_span(s0),
                        };
                    } else {
                        let args = self.parse_args()?;
                        e = Expr::Call {
                            callee: Box::new(e),
                            args,
                            span: self.expr_span(s0),
                        };
                    }
                }
                TokenKind::Punct(Punct::LBrack) => {
                    let _ = self.tok(); // '['
                    let index = self.parse_expr()?;
                    self.expect_p(Punct::RBrack, p_diag::MISSING_RBRACK)?;
                    e = Expr::Index {
                        base: Box::new(e),
                        index: Box::new(index),
                        span: self.expr_span(s0),
                    };
                }
                TokenKind::Punct(Punct::Dot) => {
                    let _ = self.tok(); // '.'
                    let name = self.ident_tok()?;
                    e = Expr::Member {
                        base: Box::new(e),
                        name: Self::ident_from(&name),
                        arrow: false,
                        span: self.expr_span(s0),
                    };
                }
                TokenKind::Punct(Punct::Arrow) => {
                    let _ = self.tok(); // '->'
                    let name = self.ident_tok()?;
                    e = Expr::Member {
                        base: Box::new(e),
                        name: Self::ident_from(&name),
                        arrow: true,
                        span: self.expr_span(s0),
                    };
                }
                TokenKind::Punct(Punct::PlusPlus) => {
                    let _ = self.tok();
                    e = Expr::PostIncDec {
                        op: PostOp::Inc,
                        expr: Box::new(e),
                        span: self.expr_span(s0),
                    };
                }
                TokenKind::Punct(Punct::MinusMinus) => {
                    let _ = self.tok();
                    e = Expr::PostIncDec {
                        op: PostOp::Dec,
                        expr: Box::new(e),
                        span: self.expr_span(s0),
                    };
                }
                _ => break,
            }
        }
        Some(e)
    }

    /// Postfix cast probe: the current token is `(`. When its content is
    /// a built-in intrinsic type name (optionally with stars) followed by
    /// `)`, consumes the cast and returns the type; otherwise rewinds
    /// completely and returns `None` (the caller parses a call). M1 is
    /// syntactic — the reference decides from the callee's symbol type
    /// (module docs).
    fn try_cast(&mut self) -> Option<Ty> {
        let mut consumed: Vec<Token> = Vec::new();
        consumed.push(self.tok()); // '('
        let t = self.tok();
        consumed.push(t.clone());
        let is_builtin = t.kind == TokenKind::Ident && builtin_type_size(t.ident_name()).is_some();
        if !is_builtin {
            Self::rewind(consumed, self);
            return None;
        }
        let name = Self::ident_from(&t);
        let mut stars = 0u8;
        while self.at_p(Punct::Star) {
            consumed.push(self.tok());
            stars += 1;
        }
        if self.at_p(Punct::RParen) {
            consumed.push(self.tok());
            let span = name.span;
            return Some(Ty {
                stars,
                base: TyBase::Named(name),
                span,
            });
        }
        Self::rewind(consumed, self);
        None
    }

    /// Pushes consumed tokens back in reverse order.
    fn rewind(mut consumed: Vec<Token>, lx: &mut Self) {
        while let Some(t) = consumed.pop() {
            lx.push_back(t);
        }
    }

    /// Call arguments: `(` [arg {`,` arg}] `)`. Empty slots (`None`)
    /// cover the default-argument call form `Test(,3);`.
    fn parse_args(&mut self) -> Option<Vec<Arg>> {
        let open = self.tok(); // '('
        let mut args = Vec::new();
        if self.eat_p(Punct::RParen) {
            return Some(args);
        }
        loop {
            if self.failed {
                return None;
            }
            let expr = if self.at_p(Punct::Comma) || self.at_p(Punct::RParen) {
                None // empty slot
            } else {
                Some(self.parse_expr()?)
            };
            args.push(Arg {
                expr,
                span: self.expr_span(open.span),
            });
            if self.eat_p(Punct::Comma) {
                continue;
            }
            self.expect_p(Punct::RParen, p_diag::MISSING_RPAREN)?;
            break;
        }
        Some(args)
    }

    /// Primary expressions: literals, identifiers, `$$`, parenthesized
    /// groups, and the `sizeof`/`offset`/`defined` keywords.
    fn parse_primary(&mut self) -> Option<Expr> {
        let s0 = self.peek().span;
        let t = self.peek();
        match t.kind {
            TokenKind::I64 => {
                let _ = self.tok();
                Some(Expr::Lit(ExprLit::Int(t.int)))
            }
            TokenKind::F64 => {
                let _ = self.tok();
                Some(Expr::Lit(ExprLit::Float(t.float)))
            }
            TokenKind::Str => {
                let _ = self.tok();
                let mut s: String = t.str_value().to_owned();
                // Adjacent string literals concatenate into one token
                // (`LexExtStr`, `Compiler/LexLib.HC`:248–273 —
                // `while (cc->token==TK_STR)` joins with `len1+len2-1`,
                // dropping the first string's NUL terminator; the token
                // values carry no terminator, so a plain append matches).
                // The lexer still emits each `"…"` as its own token (the
                // golden stream is unaffected); the join happens here where
                // the reference's expression parser calls `LexExtStr`.
                while self.peek().kind == TokenKind::Str {
                    let next = self.tok();
                    s.push_str(next.str_value());
                }
                Some(Expr::Lit(ExprLit::Str(s.into())))
            }
            TokenKind::CharConst => {
                let _ = self.tok();
                Some(Expr::Lit(ExprLit::Char(t.int)))
            }
            TokenKind::Punct(Punct::Dollar) => {
                let _ = self.tok();
                Some(Expr::Dollar { span: s0 })
            }
            TokenKind::Punct(Punct::LParen) => {
                // Prefix typecast rejection (`PrsExp.HC`:728–731): `(`
                // followed by a type identifier is the forbidden prefix
                // cast form. M1 recognizes built-in intrinsic names (the
                // reference checks `HTT_CLASS|HTT_INTERNAL_TYPE`).
                let (_, t2) = self.peek2();
                if t2.kind == TokenKind::Ident && builtin_type_size(t2.ident_name()).is_some() {
                    self.err(p_diag::PREFIX_CAST);
                    return None;
                }
                let _ = self.tok(); // '('
                let e = self.parse_expr()?;
                self.expect_p(Punct::RParen, p_diag::MISSING_RPAREN)?;
                Some(e)
            }
            TokenKind::Ident => {
                if let Some((kw, _)) = keyword_from_name(t.ident_name()) {
                    return match kw {
                        Keyword::SizeOf => self.parse_sizeof(s0),
                        Keyword::Offset => self.parse_offsetof(s0),
                        Keyword::Defined => self.parse_defined(s0),
                        _ => {
                            let _ = self.tok();
                            Some(Expr::Ident(Self::ident_from(&t)))
                        }
                    };
                }
                let _ = self.tok();
                Some(Expr::Ident(Self::ident_from(&t)))
            }
            _ => {
                self.err(p_diag::MISSING_EXPRESSION);
                None
            }
        }
    }

    /// `sizeof` operand: consecutive `(`, identifier, `.member` chain,
    /// `*` stars, then one `)` per `(` (`PrsSizeOf`,
    /// `Compiler/PrsExp.HC`:303–350, 909–921).
    fn parse_sizeof(&mut self, s0: Span) -> Option<Expr> {
        let _ = self.tok(); // 'sizeof'
        let mut j = 0u32;
        while self.eat_p(Punct::LParen) {
            j += 1;
        }
        let mut target = self.path_operand()?;
        // `.member` chain (`PrsSizeOf`:326–338).
        while self.eat_p(Punct::Dot) {
            let m = match self.peek().kind {
                TokenKind::Ident => self.tok(),
                _ => {
                    self.err(p_diag::INVALID_MEMBER);
                    return None;
                }
            };
            target = Expr::Member {
                base: Box::new(target),
                name: Self::ident_from(&m),
                arrow: false,
                span: self.expr_span(s0),
            };
        }
        let mut stars = 0u8;
        while self.eat_p(Punct::Star) {
            stars += 1;
        }
        for _ in 0..j {
            self.expect_p(Punct::RParen, p_diag::MISSING_RPAREN)?;
        }
        Some(Expr::SizeOf {
            target: Box::new(target),
            stars,
            span: self.expr_span(s0),
        })
    }

    /// `offset` operand: identifier, then at least one `.member` link
    /// (`PrsOffsetOf`, `Compiler/PrsExp.HC`:353–380, 923–935).
    fn parse_offsetof(&mut self, s0: Span) -> Option<Expr> {
        let _ = self.tok(); // 'offset'
        let mut j = 0u32;
        while self.eat_p(Punct::LParen) {
            j += 1;
        }
        let mut target = self.path_operand()?;
        if !self.eat_p(Punct::Dot) {
            self.err(p_diag::EXPECT_DOT);
            return None;
        }
        loop {
            let m = self.ident_tok()?;
            target = Expr::Member {
                base: Box::new(target),
                name: Self::ident_from(&m),
                arrow: false,
                span: self.expr_span(s0),
            };
            if !self.eat_p(Punct::Dot) {
                break;
            }
        }
        for _ in 0..j {
            self.expect_p(Punct::RParen, p_diag::MISSING_RPAREN)?;
        }
        Some(Expr::Offset {
            target: Box::new(target),
            span: self.expr_span(s0),
        })
    }

    /// Shared `sizeof`/`offset` path root: identifier or ID 63.
    fn path_operand(&mut self) -> Option<Expr> {
        let t = self.peek();
        if t.kind != TokenKind::Ident {
            self.err(p_diag::INVALID_CLASS);
            return None;
        }
        let _ = self.tok();
        Some(Expr::Ident(Self::ident_from(&t)))
    }

    /// `defined` subject: consecutive `(`, then *exactly one* token (a
    /// non-identifier folds to FALSE without error), then one `)` per
    /// `(` (`Compiler/PrsExp.HC`:936–955).
    fn parse_defined(&mut self, s0: Span) -> Option<Expr> {
        let _ = self.tok(); // 'defined'
        let mut j = 0u32;
        while self.eat_p(Punct::LParen) {
            j += 1;
        }
        let t = self.tok(); // exactly one token, consumed unconditionally
        let name = if t.kind == TokenKind::Ident {
            Some(Self::ident_from(&t))
        } else {
            None
        };
        for _ in 0..j {
            self.expect_p(Punct::RParen, p_diag::MISSING_RPAREN)?;
        }
        Some(Expr::Defined {
            name,
            span: self.expr_span(s0),
        })
    }
}

/// One parsed statement, or a declaration group (flattened lists).
enum StmtOrVec {
    /// Single statement.
    One(Box<Stmt>),
    /// Declaration group.
    Many(Vec<Stmt>),
}

use StmtOrVec::{Many, One};
#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialect::CompilerOptions;

    /// Parses `src` and asserts success; returns the unit.
    fn unit_of(src: &str) -> Unit {
        let mut lx = Lexer::new(CompilerOptions::default());
        lx.push_str_source("test.hc", src);
        let mut p = Parser::new(&mut lx);
        let u = p.parse_unit();
        assert!(
            !p.failed,
            "expected clean parse, got: {:?}",
            lx.diagnostics()
                .iter()
                .map(|d| (d.id, d.class))
                .collect::<Vec<_>>()
        );
        u
    }

    /// Parses `src`, asserts failure, returns the diagnostic IDs.
    fn errs_of(src: &str) -> Vec<DiagnosticId> {
        let mut lx = Lexer::new(CompilerOptions::default());
        lx.push_str_source("test.hc", src);
        let mut p = Parser::new(&mut lx);
        let _ = p.parse_unit();
        assert!(p.failed, "expected parse failure for: {src}");
        lx.diagnostics().iter().map(|d| d.id).collect()
    }

    /// The single statement of a one-statement unit.
    fn one(u: &Unit) -> &Stmt {
        assert_eq!(u.stmts.len(), 1, "expected one statement");
        &u.stmts[0]
    }

    fn int(v: i64) -> Expr {
        Expr::Lit(ExprLit::Int(v))
    }

    // ------------------------------------------------------------------
    // Expression precedence (the reference PREC_* table)
    // ------------------------------------------------------------------

    #[test]
    fn shifts_bind_tighter_than_add() {
        // `i=i<<4+ch-'0'` is `(i=(i<<4)+ch-'0')` — the reference quirk.
        let u = unit_of("i=i<<4+ch-'0';");
        let Stmt::Expr { expr, .. } = one(&u) else {
            panic!("expected expr stmt")
        };
        let Expr::Assign {
            op: AssignOp::Equ,
            target,
            value,
            ..
        } = expr
        else {
            panic!("expected assign")
        };
        assert!(
            matches!(target.as_ref(), Expr::Ident(id) if &*id.name == "i"),
            "target i"
        );
        let Expr::Binary {
            op: BinOp::Sub,
            lhs,
            rhs,
            ..
        } = &**value
        else {
            panic!("expected sub")
        };
        assert!(matches!(&**lhs, Expr::Binary { op: BinOp::Add, .. }));
        assert!(matches!(&**rhs, Expr::Lit(ExprLit::Char(48))));
        let Expr::Binary {
            op: BinOp::Add,
            lhs,
            ..
        } = &**lhs
        else {
            unreachable!()
        };
        assert!(matches!(&**lhs, Expr::Binary { op: BinOp::Shl, .. }));
    }

    #[test]
    fn pipe_binds_tighter_than_add() {
        // HolyC: `|` (0x20) is tighter than `+` (0x24) — diverges from C.
        let u = unit_of("a+b|c;");
        let Stmt::Expr { expr, .. } = one(&u) else {
            panic!()
        };
        let Expr::Binary {
            op: BinOp::Add,
            lhs,
            rhs,
            ..
        } = expr
        else {
            panic!("expected add at root")
        };
        assert!(
            matches!(lhs.as_ref(), Expr::Ident(id) if &*id.name == "a"),
            "lhs a"
        );
        assert!(matches!(&**rhs, Expr::Binary { op: BinOp::Or, .. }));
    }

    #[test]
    fn assignment_is_right_associative() {
        let u = unit_of("a=b=c;");
        let Stmt::Expr { expr, .. } = one(&u) else {
            panic!()
        };
        let Expr::Assign { target, value, .. } = expr else {
            panic!("expected assign")
        };
        assert!(
            matches!(target.as_ref(), Expr::Ident(id) if &*id.name == "a"),
            "target a"
        );
        assert!(matches!(&**value, Expr::Assign { .. }));
    }

    #[test]
    fn backtick_is_right_associative() {
        let u = unit_of("a`b`c;");
        let Stmt::Expr { expr, .. } = one(&u) else {
            panic!()
        };
        let Expr::Binary {
            op: BinOp::Pow,
            lhs,
            rhs,
            ..
        } = expr
        else {
            panic!("expected pow")
        };
        assert!(
            matches!(lhs.as_ref(), Expr::Ident(id) if &*id.name == "a"),
            "lhs a"
        );
        assert!(matches!(&**rhs, Expr::Binary { op: BinOp::Pow, .. }));
    }

    #[test]
    fn comparisons_are_left_associative() {
        // `13<=age<20` chains (no C-style chaining semantics — M2 may
        // warn, the reference parses it).
        let u = unit_of("13<=age<20;");
        let Stmt::Expr { expr, .. } = one(&u) else {
            panic!()
        };
        let Expr::Binary {
            op: BinOp::Less,
            lhs,
            ..
        } = expr
        else {
            panic!("expected less")
        };
        assert!(matches!(
            &**lhs,
            Expr::Binary {
                op: BinOp::LessEqu,
                ..
            }
        ));
    }

    // ------------------------------------------------------------------
    // Declarations
    // ------------------------------------------------------------------

    #[test]
    fn global_var_list() {
        let u = unit_of("I64 a, *b, c[4], d=5;");
        assert_eq!(u.stmts.len(), 4);
        let Stmt::VarDecl(a) = &u.stmts[0] else {
            panic!()
        };
        assert_eq!(&*a.name.as_ref().unwrap().name, "a");
        assert_eq!(a.ty.stars, 0);
        let Stmt::VarDecl(b) = &u.stmts[1] else {
            panic!()
        };
        assert_eq!(b.ty.stars, 1);
        let Stmt::VarDecl(c) = &u.stmts[2] else {
            panic!()
        };
        assert_eq!(c.dims.len(), 1);
        let Stmt::VarDecl(d) = &u.stmts[3] else {
            panic!()
        };
        assert_eq!(d.init, Some(int(5)));
    }

    #[test]
    fn function_with_params_and_body() {
        let u = unit_of("U0 Foo(I64 x, I64 y) { x=y; }");
        let Stmt::FunDecl(f) = one(&u) else { panic!() };
        assert_eq!(&*f.name.as_ref().unwrap().name, "Foo");
        assert_eq!(f.params.len(), 2);
        assert!(f.body.is_some());
        assert!(!f.variadic);
    }

    #[test]
    fn anon_and_default_params() {
        let u = unit_of("U0 F(I64, I64 b=1) { }");
        let Stmt::FunDecl(f) = one(&u) else { panic!() };
        assert!(f.params[0].name.is_none());
        assert!(f.params[1].init.is_some());
    }

    #[test]
    fn variadic_param() {
        let u = unit_of("U0 F(I64 x, ...) { }");
        let Stmt::FunDecl(f) = one(&u) else { panic!() };
        assert!(f.variadic);
    }

    #[test]
    fn function_pointer_var_and_param() {
        let u = unit_of("I64 (*fp)(I64 x);\nU0 G(I64 (*cb)(I64)) { }");
        let Stmt::VarDecl(v) = &u.stmts[0] else {
            panic!()
        };
        assert_eq!(&*v.name.as_ref().unwrap().name, "fp");
        assert!(matches!(&v.ty.base, TyBase::FunPtr(s) if s.params.len() == 1));
        let Stmt::FunDecl(f) = &u.stmts[1] else {
            panic!()
        };
        assert!(matches!(&f.params[0].ty.base, TyBase::FunPtr(_)));
    }

    #[test]
    fn class_with_offsets_union_method_and_tail() {
        let src = "class C { I64 a, b; $$=16; union { I64 x, y; }; \
                   U0 (*dist)(C *p); } c1, *c2;";
        let u = unit_of(src);
        let Stmt::ClassDecl(c) = one(&u) else {
            panic!()
        };
        assert_eq!(&*c.name.name, "C");
        // Members: `a`, `b` (Var), `$$=16` (Offset), the anonymous union,
        // and the fun-pointer "method" (a Var of fun-ptr type — the
        // reference has no member-function declaration form).
        assert_eq!(c.members.len(), 5);
        assert!(
            matches!(&c.members[0], ClassMember::Var(v) if &*v.name.as_ref().unwrap().name == "a")
        );
        assert!(
            matches!(&c.members[1], ClassMember::Var(v) if &*v.name.as_ref().unwrap().name == "b")
        );
        assert!(
            matches!(&c.members[2], ClassMember::Offset(e) if matches!(e, Expr::Lit(ExprLit::Int(16))))
        );
        assert!(matches!(&c.members[3], ClassMember::Union(m) if m.len() == 2));
        assert!(
            matches!(&c.members[4], ClassMember::Var(v) if &*v.name.as_ref().unwrap().name == "dist")
        );
        assert_eq!(c.tail_vars.len(), 2);
        assert_eq!(&*c.tail_vars[0].name.as_ref().unwrap().name, "c1");
        assert_eq!(c.tail_vars[1].ty.stars, 1);
    }

    #[test]
    fn extern_family() {
        let u = unit_of(
            "extern I64 Foo();\nimport I64 x;\n_extern _Sys I64 Bar();\n\
             _intern 42 I64 Baz();\nextern class Q { I64 a; };",
        );
        assert_eq!(u.stmts.len(), 5);
        let Stmt::Extern(e) = &u.stmts[0] else {
            panic!()
        };
        assert_eq!(e.kind, BindKind::Extern);
        assert!(matches!(&e.decls[0], ExternItem::Fun(_)));
        let Stmt::Extern(e) = &u.stmts[2] else {
            panic!()
        };
        assert_eq!(&*e.target.as_ref().unwrap().name, "_Sys");
        let Stmt::Extern(e) = &u.stmts[3] else {
            panic!()
        };
        assert!(matches!(&e.decls[0], ExternItem::Fun(_)));
        let Stmt::Extern(e) = &u.stmts[4] else {
            panic!()
        };
        assert!(matches!(&e.decls[0], ExternItem::Class(_)));
    }

    #[test]
    fn flags_and_static_local() {
        let u = unit_of("public U0 F() { static I64 x; x=1; }");
        let Stmt::FunDecl(f) = one(&u) else { panic!() };
        assert!(f.flags.public);
        let body = f.body.as_ref().unwrap();
        let Stmt::VarDecl(v) = &body.stmts[0] else {
            panic!()
        };
        assert!(v.static_);
    }

    #[test]
    fn reg_prefix_and_register_name() {
        let u = unit_of("U0 F(reg I64 a, noreg I64 b, reg R15 c) { }");
        let Stmt::FunDecl(f) = one(&u) else { panic!() };
        assert_eq!(f.params[0].reg.kind, Some(RegKeyword::Reg));
        assert_eq!(f.params[1].reg.kind, Some(RegKeyword::NoReg));
        assert_eq!(&*f.params[2].reg.reg.as_ref().unwrap().name, "R15");
    }

    #[test]
    fn too_many_stars_rejected() {
        // HolyC limit is 4.
        assert!(errs_of("I64 ***** x;").contains(&p_diag::TOO_MANY_STARS));
    }

    // ------------------------------------------------------------------
    // Statements
    // ------------------------------------------------------------------

    #[test]
    fn if_else_chain_is_nested_not_sugared() {
        let u = unit_of("if (a) b=1; else if (c) b=2; else b=3;");
        let Stmt::If { els, .. } = one(&u) else {
            panic!()
        };
        // `else if` parses as a nested If (no desugaring exists).
        assert!(matches!(&**els.as_ref().unwrap(), Stmt::If { .. }));
    }

    #[test]
    fn do_while_requires_while_and_semi() {
        assert!(errs_of("do x=1; until (x);").contains(&p_diag::MISSING_WHILE));
        assert!(errs_of("do x=1 while (x)").contains(&p_diag::MISSING_SEMI));
    }

    #[test]
    fn for_empty_and_update() {
        let u = unit_of("for(;;) i++;");
        let Stmt::For {
            init, cond, update, ..
        } = one(&u)
        else {
            panic!()
        };
        assert!(init.is_none() && cond.is_none() && update.is_none());
        let u = unit_of("for(i=0;i<10;i++) i++;");
        let Stmt::For {
            init, cond, update, ..
        } = one(&u)
        else {
            panic!()
        };
        assert!(init.is_some());
        assert!(cond.is_some());
        assert!(update.is_some());
    }

    #[test]
    fn switch_full_form() {
        let src = "U0 F(I64 x) {
  switch (x) {
    start: pre=1;
    case 1: a=1;
    case 2...5: b=2;
    case: c=3;
    default: d=4;
    end:
  }
}";
        let u = unit_of(src);
        let Stmt::FunDecl(f) = one(&u) else { panic!() };
        let body = f.body.as_ref().unwrap();
        let Stmt::Switch(sw) = &body.stmts[0] else {
            panic!()
        };
        assert!(!sw.nobound);
        assert_eq!(sw.items.len(), 6);
        assert!(matches!(&sw.items[0], SwitchItem::Start { .. }));
        assert!(matches!(&sw.items[1], SwitchItem::Case { hi: None, .. }));
        assert!(matches!(&sw.items[2], SwitchItem::Case { hi: Some(_), .. }));
        assert!(matches!(&sw.items[3], SwitchItem::NullCase { .. }));
        assert!(matches!(&sw.items[4], SwitchItem::Default { .. }));
        assert!(matches!(&sw.items[5], SwitchItem::End { .. }));
    }

    #[test]
    fn switch_unbound_and_header_error() {
        let u = unit_of("U0 F() { switch [x] { case 1: a=1; } }");
        let Stmt::FunDecl(f) = one(&u) else { panic!() };
        let body = f.body.as_ref().unwrap();
        let Stmt::Switch(sw) = &body.stmts[0] else {
            panic!()
        };
        assert!(sw.nobound);
        assert!(errs_of("U0 F() { switch x { } }").contains(&p_diag::EXPECT_LPAREN_OR_LBRACK));
    }

    #[test]
    fn dft_is_not_default() {
        // `dft:` is *not* the default label — it falls to the label path
        // (the reference has no `dft` keyword; ZealC-audit U5).
        let u = unit_of("U0 F() { switch (x) { dft: a=1; } }");
        let Stmt::FunDecl(f) = one(&u) else { panic!() };
        let body = f.body.as_ref().unwrap();
        let Stmt::Switch(sw) = &body.stmts[0] else {
            panic!()
        };
        assert!(matches!(&sw.items[0], SwitchItem::Code { .. }));
        let SwitchItem::Code { stmts, .. } = &sw.items[0] else {
            unreachable!()
        };
        assert!(matches!(&stmts[0], Stmt::Label { label, .. } if &*label.name == "dft"));
    }

    #[test]
    fn break_context() {
        assert!(errs_of("break;").contains(&p_diag::BREAK_NOT_ALLOWED));
        let u = unit_of("while (x) break;");
        assert!(matches!(one(&u), Stmt::While { .. }));
    }

    #[test]
    fn return_outside_fun_rejected() {
        assert!(errs_of("return 1;").contains(&p_diag::RETURN_NOT_IN_FUN));
    }

    #[test]
    fn try_requires_catch() {
        let u = unit_of("try { a=1; } catch { b=2; }");
        assert!(matches!(one(&u), Stmt::Try { .. }));
        assert!(errs_of("try { a=1; }").contains(&p_diag::MISSING_CATCH));
    }

    #[test]
    fn asm_block_capture_with_nesting() {
        let u = unit_of("asm { MOV RAX, 1; if (x) { y=2; } }");
        let Stmt::Asm(a) = one(&u) else { panic!() };
        // Brace-depth counting keeps the nested block's tokens.
        let names: Vec<String> = a
            .tokens
            .iter()
            .map(|t| t.ident_name().to_string())
            .collect();
        assert!(names.contains(&"MOV".to_string()));
        assert!(names.contains(&"x".to_string()));
        assert!(names.contains(&"y".to_string()));
        assert_eq!(
            a.tokens
                .iter()
                .filter(|t| matches!(t.kind, TokenKind::Punct(Punct::LBrace)))
                .count(),
            1
        );
    }

    #[test]
    fn no_warn_list() {
        let u = unit_of("no_warn a, b;");
        let Stmt::NoWarn { names, .. } = one(&u) else {
            panic!()
        };
        assert_eq!(names.len(), 2);
    }

    #[test]
    fn labels_need_fun() {
        assert!(errs_of("top:").contains(&p_diag::NO_GLOBAL_LABELS));
        let u = unit_of("U0 F() { top: a=1; }");
        assert!(matches!(one(&u), Stmt::FunDecl(_)));
    }

    #[test]
    fn goto_and_lock() {
        let u = unit_of("U0 F() { goto done; done: x=1; }");
        let Stmt::FunDecl(f) = one(&u) else { panic!() };
        let body = f.body.as_ref().unwrap();
        assert!(matches!(&body.stmts[0], Stmt::Goto { .. }));
        let u = unit_of("lock x=1;");
        assert!(matches!(one(&u), Stmt::Lock { .. }));
    }

    #[test]
    fn string_and_char_statements() {
        let u = unit_of("\"hello\";\n'a';");
        let Stmt::Expr { expr, .. } = &u.stmts[0] else {
            panic!()
        };
        // A statement-led string is an implicit Print/PutChars call with
        // the literal as the format and no further arguments.
        assert!(matches!(
            expr,
            Expr::ImplicitCall {
                fmt,
                args,
                ..
            } if matches!(**fmt, Expr::Lit(ExprLit::Str(ref s)) if &**s == "hello") && args.is_empty()
        ));
        let Stmt::Expr { expr, .. } = &u.stmts[1] else {
            panic!()
        };
        assert!(matches!(
            expr,
            Expr::ImplicitCall { fmt, args, .. }
                if matches!(**fmt, Expr::Lit(ExprLit::Char(97))) && args.is_empty()
        ));
    }

    // ------------------------------------------------------------------
    // Calls, casts, sizeof/offset/defined
    // ------------------------------------------------------------------

    #[test]
    fn empty_call_slots() {
        let u = unit_of("Test(,3);");
        let Stmt::Expr { expr, .. } = one(&u) else {
            panic!()
        };
        let Expr::Call { args, .. } = expr else {
            panic!("expected call")
        };
        assert_eq!(args.len(), 2);
        assert!(args[0].expr.is_none());
        assert_eq!(args[1].expr, Some(int(3)));
    }

    #[test]
    fn cast_vs_call_is_syntactic() {
        // Built-in type name in postfix parens → cast.
        let u = unit_of("x(I8);");
        let Stmt::Expr { expr, .. } = one(&u) else {
            panic!()
        };
        assert!(matches!(expr, Expr::Cast { .. }));
        // Identifier content → call (M1 divergence: the reference would
        // reject `x(f)` with "Invalid class at " — M2 re-derives).
        let u = unit_of("f(x);");
        let Stmt::Expr { expr, .. } = one(&u) else {
            panic!()
        };
        assert!(matches!(expr, Expr::Call { .. }));
    }

    #[test]
    fn prefix_cast_rejected() {
        // The reference rejects `(` + internal-type-name as a prefix cast
        // (`PrsExp.HC`:728–731). M1 recognizes the built-in intrinsic
        // spellings; bare `I64`/`U64`/... are source-level unions, not
        // internal types, so `(I64)x` parses as a grouped expression at
        // M1 (recorded divergence — M2 re-derives this from symbols).
        assert!(errs_of("(U0)x;").contains(&p_diag::PREFIX_CAST));
        assert!(errs_of("(I64i)x;").contains(&p_diag::PREFIX_CAST));
        // `(I64)x` is a group followed by an identifier: the reference
        // would reject it in sema, M1 reports the missing `;`.
        assert!(errs_of("(I64)x;").contains(&p_diag::MISSING_SEMI));
    }

    #[test]
    fn sizeof_forms() {
        let u = unit_of("sizeof(I64);");
        let Stmt::Expr { expr, .. } = one(&u) else {
            panic!()
        };
        assert!(matches!(expr, Expr::SizeOf { stars: 0, .. }));
        // Consecutive-paren quirk: `sizeof(((I64)))` needs 3 closers.
        let _ = unit_of("sizeof(((I64)));");
        // Stars after the path.
        let u = unit_of("sizeof CFile.dv*;");
        let Stmt::Expr { expr, .. } = one(&u) else {
            panic!()
        };
        let Expr::SizeOf { stars, target, .. } = expr else {
            panic!()
        };
        assert_eq!(*stars, 1);
        assert!(matches!(&**target, Expr::Member { .. }));
        // Errors.
        assert!(errs_of("sizeof 5;").contains(&p_diag::INVALID_CLASS));
        assert!(errs_of("sizeof(I64;").contains(&p_diag::MISSING_RPAREN));
    }

    #[test]
    fn offset_forms() {
        let u = unit_of("offset(CFile.de.dv);");
        let Stmt::Expr { expr, .. } = one(&u) else {
            panic!()
        };
        assert!(matches!(expr, Expr::Offset { .. }));
        assert!(errs_of("offset(CFile);").contains(&p_diag::EXPECT_DOT));
    }

    #[test]
    fn defined_quirk() {
        let u = unit_of("defined(X);");
        let Stmt::Expr { expr, .. } = one(&u) else {
            panic!()
        };
        let Expr::Defined { name, .. } = expr else {
            panic!()
        };
        assert_eq!(&*name.as_ref().unwrap().name, "X");
        // Non-identifier subject: no error (folds FALSE in M2).
        let u = unit_of("defined 5;");
        let Stmt::Expr { expr, .. } = one(&u) else {
            panic!()
        };
        assert!(matches!(expr, Expr::Defined { name: None, .. }));
    }

    // ------------------------------------------------------------------
    // Rejection gates from the M1 acceptance list
    // ------------------------------------------------------------------

    #[test]
    fn ternary_is_rejected() {
        // HolyC has no `?:` — the `?` leaves the expression and the
        // statement's `;` check fails.
        assert!(errs_of("a?b:c;").contains(&p_diag::MISSING_SEMI));
    }

    #[test]
    fn continue_parses_as_identifier_at_m1() {
        // `continue` is not a HolyC keyword; M1 accepts it as an
        // identifier expression (use `goto` instead). M2 sema rejects it
        // as an undefined identifier — recorded in the implementation
        // notes.
        let u = unit_of("continue;");
        assert!(matches!(one(&u), Stmt::Expr { .. }));
    }
}
