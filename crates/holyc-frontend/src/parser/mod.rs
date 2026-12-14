// SPDX-License-Identifier: AGPL-3.0-only
//! Recursive-descent parser for HolyC (parse-only at this stage).
//!
//! # Structure
//!
//! - [`Parser::parse_unit`] is the single funnel for every top-level item.
//!   A top-level item is either a statement or a declaration; top-level
//!   statements outside any function run in order at start-up (HolyC has no
//!   `main()`).
//! - A declaration is distinguished from a function *after* its type and
//!   name: a following `(` makes it a function, anything else is a variable
//!   declarator. Type syntax is a base type, any number of `*` (bounded by
//!   [`crate::dialect::DialectSpec::ptr_stars_num`]; exceeding it raises
//!   [`DiagId::PointerTooDeep`]), an optional inline `class`/`union`
//!   retype, the function-pointer form `(*name)(params)`, then array
//!   dimensions. Class members are separated by commas or semicolons; class
//!   function members use the function-pointer form.
//! - Expression precedence, loosest to tightest: the `=`-family
//!   (right-associative) < `||` < `^^` < `&&` < `==`/`!=` <
//!   `<`/`>`/`<=`/`>=` < `+`/`-` < `|` < `^` < `&` < `*`/`/`/`%` <
//!   `<<`/`>>`/`` ` ``. Note the non-C affinities: bitwise `|` binds
//!   *tighter* than `+`, and the shift operators bind *tighter* than
//!   `*`/`/`/`%`. `` ` `` (power) is right-associative; `<<`/`>>` are
//!   left-associative. Prefix `+` is a no-op.
//! - `sizeof`/`offset`/`defined` accept a run of leading `(`: every leading
//!   `(` is consumed, the operand is parsed, then one `)` is required per
//!   `(`. `defined`'s subject is exactly one token; a non-identifier subject
//!   folds to false without an error.
//!
//! # Error handling
//!
//! The first error is recorded and the parser latches [`Parser::failed`];
//! every parse level then unwinds immediately. [`Parser::parse_unit`] still
//! returns the (partial) unit so callers can inspect what was parsed; callers
//! check [`Parser::failed`] and the collected diagnostics.
//!
//! # Current limitations (semantic analysis lands in a later milestone)
//!
//! - **Cast-vs-call is syntactic.** Without a symbol table, a postfix `(` is
//!   treated as a cast only when its contents are a built-in type name
//!   (optionally with `*`); everything else parses as a call. A prefix `(T)x`
//!   is rejected with [`DiagId::PrefixCast`]. Deciding casts from resolved
//!   symbol types is a later milestone.
//! - **Type-name resolution is limited** to the built-in names recognized by
//!   [`crate::lexer::builtin_type_size`]. At statement level, an identifier
//!   followed by another identifier, `*`, or `(*` is read as a declaration
//!   (two adjacent identifiers cannot occur in any valid expression).
//!   Resolving user-declared type and class names needs a symbol table.
//! - **Checks deferred to semantic analysis:** switch case-range and
//!   duplicate-case validation (case values are parsed as expressions, not
//!   folded), system-symbol validation for `_extern`/`_import` targets (only
//!   identifier presence is checked here), undefined-identifier and lvalue
//!   checks, and `reg <name>` register-name validation. Class-member metadata
//!   is parsed and dropped.
//! - `Label::stmt` is always `None`; `break` context tracking covers for /
//!   while / do / switch nesting only.

pub mod ast;

use std::cell::Cell;
use std::collections::VecDeque;

use crate::diag::{DiagId, Diagnostic, FileId, Position, Span};
use crate::lexer::{
    BUILTIN_TYPE_SIZES, Keyword, Lexer, Punct, Token, TokenKind, builtin_type_size,
    keyword_from_name,
};
use ast::*;

/// x86-64 register names accepted after `reg`. The name is recorded here
/// without further validation; checking it against the calling convention is
/// a later milestone.
static REG_NAMES: [&str; 16] = [
    "RAX", "RCX", "RDX", "RBX", "RSP", "RBP", "RSI", "RDI", "R8", "R9", "R10", "R11", "R12", "R13",
    "R14", "R15",
];

/// Statement-dispatch result carrying accumulated declaration flags
/// (`public`/`static`/…). Flags accumulate across the loop iterations that
/// build one declaration list.
#[derive(Debug, Clone, Copy, Default)]
struct FlagAcc {
    /// `public`.
    public: bool,
    /// `static`.
    static_: bool,
    /// `interrupt` (implies `noargpop`).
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
    /// An inline `class`/`union` retype declaration *and* its variable
    /// list (`I64i union I64 { ... } a, b;`): the class declaration is
    /// emitted first, then the variables declared with its type.
    ClassVars(Box<ClassDecl>, Vec<Param>),
}

/// Declarator-list context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListMode {
    /// Global variables.
    Globals,
    /// Function-local variables.
    Locals,
    /// Function parameters.
    Params,
    /// Class members.
    ClassMembers,
}

/// The recursive-descent parser.
///
/// One parser drives one [`Lexer`]: the lexer handles directives, defines
/// and include frames; the parser handles grammar. A small replay buffer
/// over the lexer's one-slot lookahead provides two- and three-token
/// lookahead for decisions that need type knowledge (declaration
/// heuristics, cast-vs-call).
pub struct Parser<'a> {
    /// The token source.
    lx: &'a mut Lexer,
    /// Parser-level pushback (front = next token) over the lexer.
    replay: VecDeque<Token>,
    /// Inside a function body.
    in_fun: bool,
    /// First error recorded; all parse levels unwind while set.
    failed: bool,
    /// Enclosing loop/switch count for `break` (presence check only;
    /// HolyC has no `continue`).
    loop_depth: usize,
    /// Set by a top-level `asm {}` statement; applies to the next function
    /// declaration.
    pending_asm: bool,
    /// Span of the most recently consumed token (span bookkeeping).
    last_span: Span,
    /// Live recursion depth of the guarded recursive paths (expressions,
    /// initializers, declarations, statements). Incremented on entry and
    /// decremented on every exit by the [`Parser::nest_leave`] wrapper, so
    /// the count unwinds correctly on all return paths; exceeding
    /// [`crate::dialect::CompilerOptions::max_nesting_depth`] raises a
    /// C-class diagnostic instead of overflowing the stack.
    nest: Cell<usize>,
    /// Structural depth of the most recently constructed (or argument-list)
    /// expression — the bookkeeping behind the AST structural-depth bound.
    ///
    /// Invariant: whenever an expression-parsing function returns `Some(e)`,
    /// this field equals the structural depth of `e` (leaves are 1; a
    /// wrapper node is 1 + max(children); argument lists leave the maximum
    /// depth of their element expressions, 0 when empty). The value starts
    /// at 0 and is maintained incrementally at every construction site in
    /// O(1) — never by re-traversing a subtree — so the bounded-depth check
    /// at [`Parser::construct`] costs nothing per node. Exceeding
    /// [`crate::dialect::CompilerOptions::max_ast_depth`] raises the
    /// C-class `AstDepthExceeded` diagnostic *before* the over-deep node is
    /// constructed; see [`Parser::construct`].
    expr_depth: usize,
    /// Class/union names declared so far in this unit. Used to
    /// disambiguate `Ident * ...` (pointer declaration vs. multiplication)
    /// until cross-unit type resolution lands; see [`Parser::is_type_name`].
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
            last_span: Span::point(FileId(0), Position { line: 1, col: 1 }),
            nest: Cell::new(0),
            expr_depth: 0,
            declared_types: Vec::new(),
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

    /// Peeks the next unconsumed token without consuming. The token is
    /// never cloned: callers read kind/span/payload through the borrow and
    /// drop it before mutating.
    fn peek_ref(&mut self) -> &Token {
        if let Some(t) = self.replay.front() {
            return t;
        }
        self.lx.peek_token()
    }

    /// Consumes and returns the next token.
    fn tok(&mut self) -> Token {
        let t = if let Some(t) = self.replay.pop_front() {
            t
        } else {
            self.lx.next_token()
        };
        self.last_span = t.span;
        t
    }

    /// Pushes a previously consumed token back (multi-token decisions).
    fn push_back(&mut self, t: Token) {
        self.replay.push_front(t);
    }

    /// Whether the stream is exhausted (replay-aware).
    fn at_eof(&mut self) -> bool {
        self.peek_ref().kind == TokenKind::Eof
    }

    /// Current-position point span for diagnostics.
    fn point(&mut self) -> Span {
        let s = self.peek_ref().span;
        Span {
            file: s.file,
            start: s.start,
            end: s.start,
        }
    }

    /// Records a language error at the current position and sets `failed`.
    fn err(&mut self, id: DiagId) {
        self.err_with(id, Vec::new());
    }

    /// Records a diagnostic with arguments at the current position and sets
    /// `failed`.
    fn err_with(&mut self, id: DiagId, args: Vec<crate::diag::Arg>) {
        if self.failed {
            return;
        }
        let span = self.point();
        self.lx
            .push_diagnostic(Diagnostic::new(id, Some(span), args));
        self.failed = true;
    }

    /// Enters one level of guarded recursion. Returns `false` when the
    /// implementation nesting limit is reached (a C-class diagnostic is
    /// recorded); the caller must not continue.
    ///
    /// Every [`Parser::nest_enter`] call has a matching [`Parser::nest_leave`]
    /// in a wrapper that contains no early returns between the two, so the
    /// depth unwinds correctly on every return path — success or error.
    fn nest_enter(&mut self, context: &str) -> bool {
        let limit = self.lx.opts().max_nesting_depth;
        if self.nest.get() >= limit {
            self.err_with(
                DiagId::NestingTooDeep,
                vec![
                    crate::diag::Arg::Text(context.to_string()),
                    crate::diag::Arg::Int(i64::try_from(limit).unwrap_or(i64::MAX)),
                ],
            );
            return false;
        }
        self.nest.set(self.nest.get() + 1);
        true
    }

    /// Exits one level of guarded recursion (the unwind counterpart of
    /// [`Parser::nest_enter`]).
    fn nest_leave(&mut self) {
        self.nest.set(self.nest.get() - 1);
    }

    /// Bounds-checks and records the structural depth of an expression node
    /// about to be constructed, maintaining the [`Parser::expr_depth`]
    /// invariant. Returns `false` — having recorded the C-class
    /// `AstDepthExceeded` diagnostic — when `depth` exceeds
    /// [`crate::dialect::CompilerOptions::max_ast_depth`]; the caller must
    /// then unwind *without constructing the node*, so a tree deeper than
    /// the limit never exists (recursive destruction, cloning, comparison,
    /// and `Debug` formatting of parser-produced trees are therefore all
    /// bounded by the same limit).
    ///
    /// This guard is distinct from the [`Parser::nest_enter`] recursion
    /// guard: the recursion guard bounds how deep the parser *calls* go,
    /// while this guard bounds how deep the *tree* gets — the iterative
    /// binary/postfix levels recurse O(1) per term yet build O(N)-deep
    /// left-deep trees, which only this guard bounds.
    fn construct(&mut self, context: &str, depth: usize) -> bool {
        let limit = self.lx.opts().max_ast_depth;
        if depth > limit {
            self.err_with(
                DiagId::AstDepthExceeded,
                vec![
                    crate::diag::Arg::Text(context.to_string()),
                    crate::diag::Arg::Int(i64::try_from(limit).unwrap_or(i64::MAX)),
                ],
            );
            return false;
        }
        self.expr_depth = depth;
        true
    }

    /// Current token is the given punctuation (not yet consumed).
    fn at_p(&mut self, p: Punct) -> bool {
        self.peek_ref().kind == TokenKind::Punct(p)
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
    fn expect_p(&mut self, p: Punct, id: DiagId) -> Option<()> {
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
        match &self.peek_ref().kind {
            TokenKind::Ident(name) => keyword_from_name(name),
            _ => None,
        }
    }

    /// Consumes the current token as an identifier, recording
    /// [`DiagId::ExpectedIdentifier`] when it is not one.
    fn ident_tok(&mut self) -> Option<Token> {
        let t = self.tok();
        if !matches!(t.kind, TokenKind::Ident(_)) {
            self.err(DiagId::ExpectedIdentifier);
            return None;
        }
        Some(t)
    }

    /// Builds an [`Ident`] from an identifier token, or `None` when `t`
    /// is not an identifier. Every call site gates on
    /// [`TokenKind::Ident`] before calling, so `None` is unreachable on
    /// parsed paths; returning an `Option` keeps the extraction total
    /// without panicking on malformed input.
    fn ident_from(t: &Token) -> Option<Ident> {
        let TokenKind::Ident(name) = &t.kind else {
            return None;
        };
        Some(Ident {
            name: name.clone(),
            span: t.span,
        })
    }

    /// Consumes `;` or records the missing-semicolon condition (ID 44).
    fn require_semi(&mut self) -> Option<()> {
        if self.eat_p(Punct::Semicolon) {
            Some(())
        } else {
            self.err(DiagId::MissingSemi);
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
            end: self.last_span.end,
        }
    }

    // ------------------------------------------------------------------
    // Statement funnel
    // ------------------------------------------------------------------

    /// Parses statements until EOF/error. One call may produce several
    /// statements (declaration lists). `None` on error.
    fn parse_stmts(&mut self) -> Option<Vec<Stmt>> {
        let mut out = Vec::new();
        let mut flags = FlagAcc::default();
        loop {
            if self.failed {
                return None;
            }
            // Leading `;` and stray `,` are skipped — HolyC has no comma
            // operator, so `,` between statements is legal filler.
            if self.eat_p(Punct::Semicolon) || self.eat_p(Punct::Comma) {
                continue;
            }
            if self.at_eof() {
                break;
            }
            // Flag keywords accumulate; dispatch restarts with the
            // accumulated flags.
            if let Some(k) = self.peek_kw().filter(|k| Self::is_flag_keyword(*k)) {
                self.apply_flag(k, &mut flags);
                continue;
            }
            match self.parse_one(flags)? {
                One(s) => out.push(*s),
                Many(mut v) => out.append(&mut v),
            }
            // One logical statement per call unless a `,` continues it
            // (handled by the leading-skip above on the next call).
            break;
        }
        Some(out)
    }

    /// Whether the keyword is one of the declaration-flag keywords.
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
    /// `noargpop`).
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
    /// Nesting-guarded: nested control-flow bodies recurse through this
    /// funnel.
    fn parse_one(&mut self, flags: FlagAcc) -> Option<StmtOrVec> {
        if !self.nest_enter("statement") {
            return None;
        }
        let r = self.parse_one_inner(flags);
        self.nest_leave();
        r
    }

    /// The unguarded statement dispatch body.
    fn parse_one_inner(&mut self, flags: FlagAcc) -> Option<StmtOrVec> {
        // `{` block.
        if matches!(self.peek_ref().kind, TokenKind::Punct(Punct::LBrace)) {
            return self.parse_block().map(|b| One(Box::new(Stmt::Block(b))));
        }
        if matches!(self.peek_ref().kind, TokenKind::Ident(_)) {
            // Keyword dispatch happens before the declaration heuristic,
            // so `sizeof ...;` is an expression statement.
            let kw = match &self.peek_ref().kind {
                TokenKind::Ident(name) => keyword_from_name(name),
                _ => None,
            };
            if let Some(kw) = kw {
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
                    Keyword::Class | Keyword::Union => match self.parse_class(flags)? {
                        DeclOut::Class(cd) => Some(Many(vec![Stmt::ClassDecl(cd)])),
                        _ => None,
                    },
                    Keyword::Extern => self
                        .parse_extern(Keyword::Extern, flags)
                        .map(|s| One(Box::new(s))),
                    Keyword::Import => self
                        .parse_extern(Keyword::Import, flags)
                        .map(|s| One(Box::new(s))),
                    Keyword::UnderscoreExtern => self
                        .parse_extern(Keyword::UnderscoreExtern, flags)
                        .map(|s| One(Box::new(s))),
                    Keyword::UnderscoreImport => self
                        .parse_extern(Keyword::UnderscoreImport, flags)
                        .map(|s| One(Box::new(s))),
                    Keyword::UnderscoreIntern => self
                        .parse_extern(Keyword::UnderscoreIntern, flags)
                        .map(|s| One(Box::new(s))),
                    // `sizeof`/`offset`/`defined` lead expression statements.
                    Keyword::SizeOf | Keyword::Offset | Keyword::Defined => {
                        self.parse_expr_stmt().map(|s| One(Box::new(s)))
                    }
                    // Keywords not valid here are "just a symbol": fall
                    // through to the identifier path.
                    _ => self.parse_ident_stmt(flags),
                };
            }
            return self.parse_ident_stmt(flags);
        }
        // String/char-const/literal/expression statement. The implicit
        // Print/PutChars call for bare strings is M2 sema; M1 parses the
        // literal as the expression.
        self.parse_expr_stmt().map(|s| One(Box::new(s)))
    }

    /// True when `t` names a type usable in a declaration at this point:
    /// a builtin type name, or a class/union declared earlier in this
    /// unit.
    ///
    /// Types declared in *other* units (e.g. `_extern` classes) are not
    /// visible until cross-unit resolution lands, so `Foo *p;` for such a
    /// type parses as a multiplication expression (documented limitation).
    fn is_type_name(&self, t: &Token) -> bool {
        // Builtin type names: the 17 intrinsic spellings of
        // `BUILTIN_TYPE_SIZES` plus the six fixed-width integer spellings,
        // which are types for declaration purposes but not
        // `builtin_type_size` intrinsics.
        const PLAIN_KERNEL_TYPES: &[&str] = &["I16", "U16", "I32", "U32", "I64", "U64"];
        let TokenKind::Ident(raw) = &t.kind else {
            return false;
        };
        let name: &str = raw;
        BUILTIN_TYPE_SIZES.iter().any(|&(n, _)| n == name)
            || PLAIN_KERNEL_TYPES.contains(&name)
            || self.declared_types.iter().any(|n| &**n == name)
    }

    /// Rejects the type names `F32`, `UF32`, and `UF64` in type position
    /// with [`DiagId::ExpectedType`] (HC-TYP-03).
    ///
    /// These are **language restrictions**, not implementation
    /// limitations: the documented language contract states there is no
    /// F32 float, and these spellings never denote a type. A unit-local
    /// `class F32 { ... }` shadows the rejection — the name is then a
    /// user-declared class.
    fn reject_unimplemented_type(&mut self, t: &Token) -> bool {
        const NAMES: &[&str] = &["F32", "UF32", "UF64"];
        let TokenKind::Ident(raw) = &t.kind else {
            return true; // non-identifier: the type parser handles it
        };
        let name: &str = raw;
        if NAMES.contains(&name) && !self.is_type_name(t) {
            self.err(DiagId::ExpectedType);
            return false;
        }
        true
    }

    /// Identifier-led statement: declaration (heuristic), label, or
    /// expression statement.
    fn parse_ident_stmt(&mut self, flags: FlagAcc) -> Option<StmtOrVec> {
        // Declaration heuristic: an identifier followed by another
        // identifier, `*`, or `(` `*` can only begin a declaration — no
        // valid expression has two adjacent identifiers. `Ident * ...` is
        // ambiguous (pointer declaration `Foo *p;` vs. multiplication
        // `a*b;`) and is decided by whether the identifier names a known
        // type ([`Parser::is_type_name`]). A keyword-led statement is
        // never a declaration.
        let t1 = self.tok();
        let is_decl = match &t1.kind {
            TokenKind::Ident(name) if keyword_from_name(name).is_none() => {
                match &self.peek_ref().kind {
                    // Two adjacent identifiers never form an expression,
                    // so this is always a declaration (`Foo bar;`).
                    TokenKind::Ident(_) => true,
                    TokenKind::Punct(Punct::Star) => self.is_type_name(&t1),
                    TokenKind::Punct(Punct::LParen) => {
                        // `Ident (*name)(params)` — function-pointer
                        // declarator: the token after `(` must be `*`.
                        let open = self.tok();
                        let is_fp = matches!(self.peek_ref().kind, TokenKind::Punct(Punct::Star));
                        self.push_back(open);
                        is_fp && self.is_type_name(&t1)
                    }
                    _ => false,
                }
            }
            _ => false,
        };
        // Label: `ident:` — the colon follows `t1`, so check it while
        // `t1` is still consumed. Label/target resolution is M2 sema;
        // M1 defers unknown-identifier errors.
        let is_label = matches!(t1.kind, TokenKind::Ident(_))
            && matches!(self.peek_ref().kind, TokenKind::Punct(Punct::Colon));
        self.push_back(t1);
        if is_decl {
            return Some(Many(Self::decl_to_stmts(
                self.parse_decl(Bind::Plain, flags)?,
            )));
        }
        if is_label {
            let name_tok = self.tok();
            let _ = self.tok(); // ':'
            if !self.in_fun {
                self.err(DiagId::LabelAtGlobalScope);
                return None;
            }
            return Some(One(Box::new(Stmt::Label {
                label: Self::ident_from(&name_tok)?,
                span: name_tok.span,
            })));
        }
        // Expression statement.
        self.parse_expr_stmt().map(|s| One(Box::new(s)))
    }

    /// Parses an expression statement (current position: expression
    /// start).
    fn parse_expr_stmt(&mut self) -> Option<Stmt> {
        let start = self.peek_ref().span;
        // Statement-led string/char-const: an implicit `Print`/`PutChars`
        // call. The literal is the first argument (the format string /
        // char); any further comma-separated expressions are the remaining
        // arguments (no parentheses). The `Print` vs `PutChars` choice and
        // the empty-format/char variable form are M2 sema; M1 captures the
        // head and arguments syntactically.
        let expr = if matches!(
            self.peek_ref().kind,
            TokenKind::Str(_) | TokenKind::CharConst(_)
        ) {
            let head_start = self.peek_ref().span;
            let mut fmt = self.parse_expr()?; // the string/char literal
            // Empty-string / empty-char variable-format marker: the empty
            // literal is consumed and the next expression is the format
            // variable (`"" print_str,*q;`, `'' CH_SPACE;` — note the
            // absent comma between the marker and the format).
            let is_marker = matches!(&fmt, Expr::Lit(ExprLit::Str(s)) if s.is_empty())
                || matches!(&fmt, Expr::Lit(ExprLit::Char(0)));
            if is_marker
                && !matches!(
                    self.peek_ref().kind,
                    TokenKind::Punct(Punct::Semicolon | Punct::Comma)
                )
            {
                fmt = self.parse_expr()?;
            }
            let mut fmt_depth = self.expr_depth;
            let mut args = Vec::new();
            let mut args_depth = 0usize;
            while self.eat_p(Punct::Comma) {
                let astart = self.last_span;
                let e = self.parse_expr()?;
                args_depth = args_depth.max(self.expr_depth);
                args.push(Arg {
                    expr: Some(e),
                    span: self.last_span_of(&astart),
                });
            }
            fmt_depth = fmt_depth.max(args_depth);
            let depth = fmt_depth + 1;
            if !self.construct("implicit call", depth) {
                return None;
            }
            let end = self.last_span;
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
        let end = self.last_span;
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
                self.err(DiagId::MissingRBrace);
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
            self.err(DiagId::MissingExpression);
            return None;
        }
        let start = self.peek_ref().span;
        match self.parse_stmts()? {
            v if v.len() == 1 => v.into_iter().next(),
            v => Some(Stmt::Block(Block {
                stmts: v,
                span: Span {
                    file: start.file,
                    start: start.start,
                    end: self.last_span.end,
                },
            })),
        }
    }

    // ------------------------------------------------------------------
    // Control flow and single statements
    // ------------------------------------------------------------------

    /// `if (expr) stmt [else stmt]` — no `else if` sugar exists.
    fn parse_if(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'if'
        self.expect_p(Punct::LParen, DiagId::ExpectedLParen)?;
        let cond = self.parse_expr()?;
        self.expect_p(Punct::RParen, DiagId::MissingRParen)?;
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

    /// `while (expr) stmt`.
    fn parse_while(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'while'
        self.expect_p(Punct::LParen, DiagId::ExpectedLParen)?;
        let cond = self.parse_expr()?;
        self.expect_p(Punct::RParen, DiagId::MissingRParen)?;
        self.loop_depth += 1;
        let body = Box::new(self.parse_one_stmt()?);
        self.loop_depth -= 1;
        Some(Stmt::While {
            cond,
            body,
            span: self.span_from(&start),
        })
    }

    /// `do stmt while (expr);` — trailing `;` required.
    fn parse_do_while(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'do'
        self.loop_depth += 1;
        let body = Box::new(self.parse_one_stmt()?);
        self.loop_depth -= 1;
        if self.peek_kw() != Some(Keyword::While) {
            self.err(DiagId::MissingWhile);
            return None;
        }
        self.tok();
        self.expect_p(Punct::LParen, DiagId::ExpectedLParen)?;
        let cond = self.parse_expr()?;
        self.expect_p(Punct::RParen, DiagId::MissingRParen)?;
        self.require_semi()?;
        Some(Stmt::DoWhile {
            body,
            cond,
            span: self.span_from(&start),
        })
    }

    /// `for (init; cond; update) stmt` — init/update are *statements*;
    /// `cond` may be empty (`for (;;)`); update is parsed without a
    /// trailing `;`.
    fn parse_for(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'for'
        self.expect_p(Punct::LParen, DiagId::ExpectedLParen)?;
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
        self.expect_p(Punct::Semicolon, DiagId::MissingSemi)?;
        // Update: parsed only when not `)`; no trailing `;`.
        let update = if self.at_p(Punct::RParen) {
            None
        } else {
            Some(Box::new(self.parse_update_stmt()?))
        };
        self.expect_p(Punct::RParen, DiagId::MissingRParen)?;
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

    /// `break;` — context-checked.
    fn parse_break(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'break'
        if self.loop_depth == 0 {
            self.err(DiagId::BreakNotAllowed);
            return None;
        }
        self.require_semi()?;
        Some(Stmt::Break { span: start.span })
    }

    /// `goto label;` — label resolution is M2.
    fn parse_goto(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'goto'
        let name = self.ident_tok()?;
        self.require_semi()?;
        Some(Stmt::Goto {
            label: Self::ident_from(&name)?,
            span: start.span,
        })
    }

    /// `return [expr];` — outside a function this is an error.
    fn parse_return(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'return'
        if !self.in_fun {
            self.err(DiagId::ReturnValueOutsideFun);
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

    /// `lock stmt` — a *single* statement, braces not required.
    fn parse_lock(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'lock'
        let body = Box::new(self.parse_one_stmt()?);
        Some(Stmt::Lock {
            body,
            span: self.span_from(&start),
        })
    }

    /// `try stmt catch stmt` — SysTry/SysUntry header checks are M2 sema.
    fn parse_try(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'try'
        let body = Box::new(self.parse_one_stmt()?);
        if self.peek_kw() != Some(Keyword::Catch) {
            self.err(DiagId::MissingCatch);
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
    /// counting. Top level also marks the *next* function declaration
    /// with the asm flag; inside a function the block is a plain asm
    /// statement.
    fn parse_asm(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'asm'
        self.expect_p(Punct::LBrace, DiagId::ExpectedLBrace)?;
        let mut tokens = Vec::new();
        let mut depth = 1usize;
        loop {
            if self.failed || self.at_eof() {
                self.err(DiagId::MissingRBrace);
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
                    self.err(DiagId::MissingRBrace);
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

    /// `no_warn a, b, ...;` — suppresses warnings for the named locals;
    /// existence checking is M2 sema.
    fn parse_no_warn(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'no_warn'
        let mut names = Vec::new();
        loop {
            if !matches!(self.peek_ref().kind, TokenKind::Ident(_)) {
                self.err(DiagId::ExpectedComma);
                return None;
            }
            let name = self.tok();
            names.push(Self::ident_from(&name)?);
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

    /// `for` update clause: an expression statement with the `;` optional.
    fn parse_update_stmt(&mut self) -> Option<Stmt> {
        let start = self.peek_ref().span;
        let expr = self.parse_expr()?;
        let end = self.last_span;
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

    /// `switch (expr) { ... }` or unbound `switch [expr] { ... }`.
    /// Case-value range and duplicate-case checks need constant folding
    /// + the case table — M2.
    fn parse_switch(&mut self) -> Option<Stmt> {
        let start = self.tok(); // 'switch'
        // Header: `(` bound / `[` unbound / error.
        let (nobound, close_punct) = if self.eat_p(Punct::LParen) {
            (false, Punct::RParen)
        } else if self.eat_p(Punct::LBrack) {
            (true, Punct::RBrack)
        } else {
            self.err(DiagId::ExpectedSwitchHeader);
            return None;
        };
        let value = self.parse_expr()?;
        self.expect_p(close_punct, DiagId::MissingRBrack)?;
        self.expect_p(Punct::LBrace, DiagId::ExpectedLBrace)?;
        // The switch body is a `break`-target scope: `break` in a case
        // body (corpus T8/T9/T23) must parse; which construct a `break`
        // exits is M2's resolution. Error paths unwind via the `failed`
        // latch (parsing stops at the first error), so the matching
        // decrement is only taken on the success path.
        self.loop_depth += 1;
        let mut items: Vec<SwitchItem> = Vec::new();
        let mut start_depth = 0usize;
        loop {
            if self.failed {
                return None;
            }
            if self.at_eof() {
                self.err(DiagId::MissingRBrace);
                return None;
            }
            if self.at_p(Punct::RBrace) {
                if start_depth > 0 {
                    self.err(DiagId::MissingSwitchEnd);
                    return None;
                }
                self.tok(); // '}'
                break;
            }
            match self.peek_kw() {
                Some(Keyword::Case) => {
                    self.tok(); // 'case'
                    if self.at_p(Punct::Colon) {
                        // Null case: `case:` — "next higher int case";
                        // counter semantics are M2.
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
                    self.expect_p(Punct::Colon, DiagId::ExpectedColon)?;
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
                    self.expect_p(Punct::Colon, DiagId::ExpectedColon)?;
                    let (stmts, span) = self.collect_switch_body()?;
                    items.push(SwitchItem::Default { stmts, span });
                }
                Some(Keyword::Start) => {
                    self.tok(); // 'start'
                    self.expect_p(Punct::Colon, DiagId::ExpectedColon)?;
                    start_depth += 1;
                    let (stmts, span) = self.collect_switch_body()?;
                    items.push(SwitchItem::Start { stmts, span });
                }
                Some(Keyword::End) => {
                    let end_kw = self.tok(); // 'end'
                    self.expect_p(Punct::Colon, DiagId::ExpectedColon)?;
                    if start_depth == 0 {
                        self.err(DiagId::MissingSwitchEnd);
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
                end: self.last_span.end,
            },
        }))
    }

    /// Collects statements until the next switch label keyword or `}`.
    /// Returns the statements and their span.
    fn collect_switch_body(&mut self) -> Option<(Vec<Stmt>, Span)> {
        let start = self.peek_ref().span;
        let mut stmts = Vec::new();
        loop {
            if self.failed {
                return None;
            }
            if self.at_eof() {
                self.err(DiagId::MissingRBrace);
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
                end: self.last_span.end,
            },
        ))
    }

    // ------------------------------------------------------------------
    // Declarations
    // ------------------------------------------------------------------

    /// Parses a declaration group starting at the type-name identifier
    /// (current position). Handles functions (`(` after name), variable
    /// lists, function-pointer declarators and inline `class`/`union`
    /// retypes.
    fn parse_decl(&mut self, bind: Bind, flags: FlagAcc) -> Option<DeclOut> {
        // In-function declarations use the locals list semantics (`}`
        // terminates without `;`).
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
        let base = Self::ident_from(&type_tok)?;
        let mut out: Vec<Param> = Vec::new();
        let base_span = type_tok.span;
        let mut retype_class: Option<Box<ClassDecl>> = None;
        loop {
            // `reg`/`noreg` prefix.
            let reg = self.parse_reg_prefix()?;
            // Per-declarator stars — stars repeat each list iteration:
            // `I64 *a, *b;`.
            let mut stars = 0u8;
            while self.eat_p(Punct::Star) {
                stars += 1;
                if stars > self.ptr_stars_num() {
                    self.err(DiagId::PointerTooDeep);
                    return None;
                }
            }
            // Inline class/union retype (`I64i union I64 { ... }`): the
            // front type is recorded on the class as `pre_type` metadata
            // and the class declaration is emitted alongside the variable
            // list ([`DeclOut::ClassVars`]); the declared type for the
            // trailing variables is the new class name.
            if matches!(self.peek_kw(), Some(Keyword::Union) | Some(Keyword::Class)) {
                let pre = Ty {
                    stars,
                    base: TyBase::Named(base.clone()),
                    span: base_span,
                };
                // Anonymous inline body (`I64i union { ... } x;`): no
                // class name — the anonymous record rides on the
                // declarator ([`Param::inline_class`]) and *is* the
                // declared type. The member list is parsed here (it is
                // not a named class declaration statement).
                let kw_tok = self.tok(); // 'class' | 'union'
                if matches!(self.peek_ref().kind, TokenKind::Punct(Punct::LBrace)) {
                    let start = kw_tok;
                    let kind = match &start.kind {
                        TokenKind::Ident(name)
                            if matches!(keyword_from_name(name), Some(Keyword::Union)) =>
                        {
                            ClassKind::Union
                        }
                        _ => ClassKind::Class,
                    };
                    // Member list: the list entry runs to `}`.
                    self.tok(); // '{'
                    let members = self.parse_class_members()?;
                    let span = Span {
                        file: start.span.file,
                        start: start.span.start,
                        end: self.last_span.end,
                    };
                    let cd = ClassDecl {
                        kind,
                        name: Ident {
                            name: Box::from(""),
                            span,
                        },
                        base: None,
                        pre_type: Some(pre),
                        members,
                        tail_vars: Vec::new(),
                        forward: false,
                        span,
                    };
                    // The remaining declarators in this group declare
                    // variables of the anonymous type: attach a copy of
                    // the record to each (the form is rare; duplication
                    // is bounded and the records stay independent).
                    loop {
                        let dims = self.parse_dims(list_mode)?;
                        let init = if self.eat_p(Punct::Equ) {
                            Some(self.parse_init()?)
                        } else {
                            None
                        };
                        let name = match &self.peek_ref().kind {
                            TokenKind::Ident(_) => Self::ident_from(&self.tok())?,
                            _ => {
                                self.err(DiagId::ExpectedIdentifier);
                                return None;
                            }
                        };
                        out.push(Param {
                            ty: Ty {
                                stars,
                                base: TyBase::Named(base.clone()),
                                span: base_span,
                            },
                            name: Some(name),
                            dims,
                            init,
                            reg: reg.clone(),
                            static_: flags.static_,
                            meta: Vec::new(),
                            inline_class: Some(Box::new(cd.clone())),
                            span: base_span,
                        });
                        if !self.list_separator(list_mode)? {
                            break;
                        }
                    }
                    break;
                }
                // Named retype (`I64i union I64 { ... }`): hand the
                // keyword back and let the named-class parser run.
                self.push_back(kw_tok);
                if let DeclOut::Class(mut cd) = self.parse_class(flags)? {
                    cd.pre_type = Some(pre);
                    // parse_class consumed `}` plus the optional trailing
                    // var list or `;` — the retype declaration is
                    // complete; its trailing vars keep the new class type.
                    out.append(&mut cd.tail_vars);
                    retype_class = Some(cd);
                    break;
                }
            }
            // Function-pointer declarator: `(*name)(params)`.
            if self.at_p(Punct::LParen) {
                self.tok(); // '('
                if !self.eat_p(Punct::Star) {
                    self.err(DiagId::ExpectedStar);
                    return None;
                }
                let mut fstars = 1u8;
                while self.eat_p(Punct::Star) {
                    fstars += 1;
                    if fstars > self.ptr_stars_num() {
                        self.err(DiagId::PointerTooDeep);
                        return None;
                    }
                }
                let name = match &self.peek_ref().kind {
                    TokenKind::Ident(_) => Some(Self::ident_from(&self.tok())?),
                    TokenKind::Punct(
                        Punct::Comma | Punct::Semicolon | Punct::RParen | Punct::RBrace,
                    ) => None, // `_anon_` slot
                    _ => {
                        self.err(DiagId::ExpectedIdentifier);
                        return None;
                    }
                };
                self.expect_p(Punct::RParen, DiagId::MissingRParen)?;
                self.expect_p(Punct::LParen, DiagId::ExpectedLParen)?;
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
                    meta: Vec::new(),
                    span: base_span,
                    inline_class: None,
                });
                if !self.list_separator(list_mode)? {
                    break;
                }
                continue;
            }
            // Name (required for global variables).
            let name = match &self.peek_ref().kind {
                TokenKind::Ident(_) => Some(Self::ident_from(&self.tok())?),
                _ => {
                    self.err(DiagId::ExpectedIdentifier);
                    return None;
                }
            };
            // Function declaration: `(` after name+type.
            if self.at_p(Punct::LParen) {
                self.tok(); // '('
                let (params, variadic, _psig) = self.parse_param_list()?;
                let ret = Ty {
                    stars,
                    base: TyBase::Named(base.clone()),
                    span: base_span,
                };
                // Body: `{` block, `;` declaration-only, or any single
                // statement (non-block bodies are wrapped).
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
                meta: Vec::new(),
                span: base_span,
                inline_class: None,
            });
            if !self.list_separator(list_mode)? {
                break;
            }
        }
        Some(match retype_class {
            Some(cd) => DeclOut::ClassVars(cd, out),
            None => DeclOut::Vars(out),
        })
    }

    /// Span ending at the most recently consumed token, starting from
    /// `start`.
    fn last_span_of(&self, start: &Span) -> Span {
        Span {
            file: start.file,
            start: start.start,
            end: self.last_span.end,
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
                self.err(DiagId::MissingSemi);
                None
            }
            ListMode::Locals => {
                if self.eat_p(Punct::Semicolon) {
                    return Some(false);
                }
                if self.at_p(Punct::RBrace) {
                    self.tok(); // consumed
                    return Some(false);
                }
                self.err(DiagId::MissingSemi);
                None
            }
            ListMode::Params | ListMode::ClassMembers => {
                if self.eat_p(Punct::Semicolon) {
                    // `;` continues the list.
                    return Some(true);
                }
                if self.at_p(Punct::RBrace) || self.at_p(Punct::RParen) {
                    self.tok();
                    return Some(false);
                }
                self.err(DiagId::MissingSemi);
                None
            }
        }
    }

    /// Array dimensions: `[expr]` / `[]` repeated. Parameters reject
    /// dims with [`DiagId::ArrayParameter`].
    fn parse_dims(&mut self, mode: ListMode) -> Option<Vec<ArrayDim>> {
        let mut dims = Vec::new();
        while self.at_p(Punct::LBrack) {
            if mode == ListMode::Params {
                self.err(DiagId::ArrayParameter);
                return None;
            }
            let open = self.tok(); // '['
            let count = if self.at_p(Punct::RBrack) {
                None
            } else {
                Some(self.parse_expr()?)
            };
            self.expect_p(Punct::RBrack, DiagId::MissingRBrack)?;
            dims.push(ArrayDim {
                count,
                span: self.last_span_of(&open.span),
            });
        }
        Some(dims)
    }

    /// `reg`/`noreg` prefix (repeats; the last prefix wins). `reg NAME`
    /// records a register name only for the known x86-64 register names
    /// — M1 records without validating.
    fn parse_reg_prefix(&mut self) -> Option<RegSpec> {
        let mut spec = RegSpec::None;
        loop {
            match self.peek_kw() {
                Some(Keyword::Reg) => {
                    self.tok();
                    // Consume a register name only when it is one of the
                    // x86-64 register names.
                    let named = match &self.peek_ref().kind {
                        TokenKind::Ident(name) => {
                            let n: &str = name;
                            REG_NAMES.contains(&n)
                        }
                        _ => false,
                    };
                    spec = if named {
                        let r = self.tok();
                        RegSpec::RegNamed(Self::ident_from(&r)?)
                    } else {
                        RegSpec::Reg
                    };
                }
                Some(Keyword::NoReg) => {
                    self.tok();
                    spec = RegSpec::NoReg;
                }
                _ => break,
            }
        }
        Some(spec)
    }

    /// Parses `( params )` including both parens; returns the parameter
    /// list, the variadic flag, and the signature span. Nesting-guarded:
    /// nested function-pointer parameter types recurse through this funnel.
    fn parse_param_list(&mut self) -> Option<(Vec<Param>, bool, Span)> {
        if !self.nest_enter("declaration") {
            return None;
        }
        let r = self.parse_param_list_inner();
        self.nest_leave();
        r
    }

    /// The unguarded parameter-list body.
    fn parse_param_list_inner(&mut self) -> Option<(Vec<Param>, bool, Span)> {
        let open_span = self.last_span; // '(' just consumed by caller
        let mut params = Vec::new();
        let mut variadic = false;
        loop {
            if self.failed {
                return None;
            }
            if self.at_eof() {
                self.err(DiagId::ExpectedRParen);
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
                self.eat_p(Punct::RParen); // optional close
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
            self.err(DiagId::MissingSemi);
            return None;
        }
        Some((params, variadic, self.last_span_of(&open_span)))
    }

    /// One parameter: type, stars, optional fun-pointer form, optional
    /// name (`_anon_`), default argument.
    fn parse_param_one(&mut self, reg: RegSpec) -> Option<Param> {
        if !matches!(self.peek_ref().kind, TokenKind::Ident(_)) {
            self.err(DiagId::ExpectedType);
            return None;
        }
        let type_tok = self.tok();
        if !self.reject_unimplemented_type(&type_tok) {
            return None;
        }
        let base = Self::ident_from(&type_tok)?;
        let base_span = type_tok.span;
        let mut stars = 0u8;
        while self.eat_p(Punct::Star) {
            stars += 1;
            if stars > self.ptr_stars_num() {
                self.err(DiagId::PointerTooDeep);
                return None;
            }
        }
        // Function-pointer parameter: `Type (*name)(params)`.
        if self.at_p(Punct::LParen) {
            self.tok(); // '('
            if !self.eat_p(Punct::Star) {
                self.err(DiagId::ExpectedStar);
                return None;
            }
            let mut fstars = 1u8;
            while self.eat_p(Punct::Star) {
                fstars += 1;
                if fstars > self.ptr_stars_num() {
                    self.err(DiagId::PointerTooDeep);
                    return None;
                }
            }
            let name = match &self.peek_ref().kind {
                TokenKind::Ident(_) => Some(Self::ident_from(&self.tok())?),
                TokenKind::Punct(
                    Punct::Comma | Punct::Semicolon | Punct::RParen | Punct::RBrace,
                ) => None,
                _ => {
                    self.err(DiagId::ExpectedIdentifier);
                    return None;
                }
            };
            self.expect_p(Punct::RParen, DiagId::MissingRParen)?;
            self.expect_p(Punct::LParen, DiagId::ExpectedLParen)?;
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
                meta: Vec::new(),
                span: base_span,
                inline_class: None,
            });
        }
        let name = match &self.peek_ref().kind {
            TokenKind::Ident(_) => Some(Self::ident_from(&self.tok())?),
            TokenKind::Punct(Punct::Comma | Punct::Semicolon | Punct::RParen | Punct::RBrace) => {
                None
            } // anonymous slot
            _ => {
                self.err(DiagId::ExpectedIdentifier);
                return None;
            }
        };
        // Arrays are rejected in function parameters
        // ([`DiagId::ArrayParameter`]).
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
            meta: Vec::new(),
            span: base_span,
            inline_class: None,
        })
    }

    /// `= default` for a parameter: the `lastclass` keyword or an
    /// expression; constant folding is M2.
    fn parse_default_arg(&mut self) -> Option<Option<Expr>> {
        if !self.eat_p(Punct::Equ) {
            return Some(None);
        }
        if self.peek_kw() == Some(Keyword::LastClass) {
            let t = self.tok();
            return Some(Some(self.leaf(Expr::Ident(Self::ident_from(&t)?))));
        }
        Some(Some(self.parse_expr()?))
    }

    /// A declaration initializer: `= expr` or `= { item, … }` (aggregate).
    /// The brace form parses recursively — each item is an expression or a
    /// nested list (trailing commas and the empty `{}` are accepted).
    /// Type-driven layout and IR emission
    /// are M2; M1 captures the structure as [`Expr::InitList`]. The `=` is
    /// *not* consumed (callers gate on it). Nesting-guarded: nested lists
    /// recurse directly.
    fn parse_init(&mut self) -> Option<Expr> {
        if !self.nest_enter("initializer") {
            return None;
        }
        let r = self.parse_init_inner();
        self.nest_leave();
        r
    }

    /// The unguarded initializer body.
    fn parse_init_inner(&mut self) -> Option<Expr> {
        if !self.at_p(Punct::LBrace) {
            return self.parse_expr();
        }
        let open = self.tok(); // '{'
        let mut items = Vec::new();
        let mut max_depth = 0usize;
        loop {
            if self.failed {
                return None;
            }
            if self.at_eof() {
                self.err(DiagId::MissingRBrace);
                return None;
            }
            if self.at_p(Punct::RBrace) {
                self.tok(); // '}'
                break;
            }
            items.push(self.parse_init()?);
            max_depth = max_depth.max(self.expr_depth);
            if self.eat_p(Punct::Comma) {
                continue;
            }
            self.expect_p(Punct::RBrace, DiagId::MissingRBrace)?;
            break;
        }
        let end = self.last_span;
        let depth = max_depth + 1;
        if !self.construct("initializer", depth) {
            return None;
        }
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

    /// `class|union Name [: Base] { members } [vars];` — the member list
    /// may be introduced by `{` or `(` and terminates at `}`.
    fn parse_class(&mut self, flags: FlagAcc) -> Option<DeclOut> {
        let start = self.tok(); // 'class' | 'union'
        let kind = match &start.kind {
            TokenKind::Ident(name) if matches!(keyword_from_name(name), Some(Keyword::Union)) => {
                ClassKind::Union
            }
            _ => ClassKind::Class,
        };
        // Anonymous inline record (`union { ... } x;`): no class name —
        // the body directly introduces `{`/`(`. The trailing declarators'
        // type *is* this record (attached in [`Param::inline_class`]).
        let name = if matches!(
            self.peek_ref().kind,
            TokenKind::Punct(Punct::LBrace) | TokenKind::Punct(Punct::LParen)
        ) {
            Ident {
                name: Box::from(""),
                span: start.span,
            }
        } else {
            let name_tok = self.ident_tok()?;
            let name = Self::ident_from(&name_tok)?;
            // The class name becomes visible to the declaration
            // heuristic for the rest of the unit (single-pass order
            // sensitivity).
            if !name.name.is_empty() && !self.declared_types.iter().any(|n| **n == *name.name) {
                self.declared_types.push(name.name.clone());
            }
            name
        };
        // Optional single base class.
        let mut base_cls: Option<Ident> = None;
        if self.eat_p(Punct::Colon) {
            if !matches!(self.peek_ref().kind, TokenKind::Ident(_)) {
                self.err(DiagId::SizeOfOperandNotType);
                return None;
            }
            base_cls = Some(Self::ident_from(&self.tok())?);
            if self.at_p(Punct::Comma) {
                self.err(DiagId::MultipleBaseClasses);
                return None;
            }
        }
        // The bodyless forward-declaration form (`extern class Name;`):
        // no member list follows the name — the record awaits its
        // definition (only pointer references are valid until then).
        if self.at_p(Punct::Semicolon) {
            self.tok();
            return Some(DeclOut::Class(Box::new(ClassDecl {
                kind,
                name,
                base: base_cls,
                pre_type: None,
                members: Vec::new(),
                tail_vars: Vec::new(),
                forward: true,
                span: self.last_span_of(&start.span),
            })));
        }
        // Member list: the list entry skips one `(`/`{` and runs to `}`.
        if self.at_p(Punct::LBrace) || self.at_p(Punct::LParen) {
            self.tok();
        }
        let members = self.parse_class_members()?;
        // Trailing var list of the class type; otherwise `;`.
        let mut tail_vars = Vec::new();
        if !self.at_p(Punct::Semicolon) && matches!(self.peek_ref().kind, TokenKind::Ident(_)) {
            let list_mode = if self.in_fun {
                ListMode::Locals
            } else {
                ListMode::Globals
            };
            tail_vars = self.parse_class_tail_vars(&name, flags.static_, list_mode)?;
        } else if !self.eat_p(Punct::Semicolon) {
            self.err(DiagId::MissingSemi);
            return None;
        }
        let mut cd = ClassDecl {
            kind,
            name,
            base: base_cls,
            pre_type: None,
            members,
            tail_vars,
            forward: false,
            span: self.last_span_of(&start.span),
        };
        if cd.name.name.is_empty() {
            // Anonymous record: each trailing declarator carries a copy
            // of the record as its declared type (the name resolves to
            // nothing; the record *is* the type).
            let copies: Vec<ClassDecl> = cd.tail_vars.iter().map(|_| cd.clone()).collect();
            for (p, copy) in cd.tail_vars.iter_mut().zip(copies) {
                p.inline_class = Some(Box::new(copy));
            }
        }
        Some(DeclOut::Class(Box::new(cd)))
    }

    /// Trailing variables after a class body (`class Foo {...} a, b;`),
    /// declared with the class type.
    fn parse_class_tail_vars(
        &mut self,
        class_name: &Ident,
        static_: bool,
        list_mode: ListMode,
    ) -> Option<Vec<Param>> {
        let mut out = Vec::new();
        loop {
            let mut stars = 0u8;
            while self.eat_p(Punct::Star) {
                stars += 1;
                if stars > self.ptr_stars_num() {
                    self.err(DiagId::PointerTooDeep);
                    return None;
                }
            }
            let name = match &self.peek_ref().kind {
                TokenKind::Ident(_) => Some(Self::ident_from(&self.tok())?),
                _ => {
                    self.err(DiagId::ExpectedIdentifier);
                    return None;
                }
            };
            let dims = self.parse_dims(list_mode)?;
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
                static_,
                meta: Vec::new(),
                span: class_name.span,
                inline_class: None,
            });
            if !self.list_separator(list_mode)? {
                break;
            }
        }
        Some(out)
    }

    /// Class/union member list: `;`-skipping, `$$=expr;` offsets,
    /// anonymous nested unions, declarators with member metadata, `,`/`;`
    /// separated, terminated by `}` (consumed). Nesting-guarded: anonymous
    /// nested unions recurse through this funnel.
    fn parse_class_members(&mut self) -> Option<Vec<ClassMember>> {
        if !self.nest_enter("declaration") {
            return None;
        }
        let r = self.parse_class_members_inner();
        self.nest_leave();
        r
    }

    /// The unguarded class-member-list body.
    fn parse_class_members_inner(&mut self) -> Option<Vec<ClassMember>> {
        let mut members = Vec::new();
        loop {
            if self.failed {
                return None;
            }
            // `;` entries are skipped at the list top.
            while self.eat_p(Punct::Semicolon) {}
            // `$$=expr;` explicit member offset.
            while self.eat_p(Punct::Dollar) {
                self.expect_p(Punct::Equ, DiagId::ExpectedEquals)?;
                let e = self.parse_expr()?;
                self.require_semi()?;
                members.push(ClassMember::Offset(e));
            }
            // The list ends at the delimiter that opened it (both `)`
            // and `}` terminate).
            if self.at_p(Punct::RBrace) || self.at_p(Punct::RParen) {
                self.tok();
                break;
            }
            // `reg`/`noreg` member register specs.
            let reg = self.parse_reg_prefix()?;
            // Anonymous nested union.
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
            // type is read once per comma group (`I64 a, b, *c;` — the
            // type carries across `,`). EOF reaches the type check and
            // raises [`DiagId::ExpectedType`].
            if !matches!(self.peek_ref().kind, TokenKind::Ident(_)) {
                self.err(DiagId::ExpectedType);
                return None;
            }
            let type_tok = self.tok();
            if !self.reject_unimplemented_type(&type_tok) {
                return None;
            }
            let base = Self::ident_from(&type_tok)?;
            let base_span = type_tok.span;
            loop {
                let mut stars = 0u8;
                while self.eat_p(Punct::Star) {
                    stars += 1;
                    if stars > self.ptr_stars_num() {
                        self.err(DiagId::PointerTooDeep);
                        return None;
                    }
                }
                let param = if self.at_p(Punct::LParen) {
                    // Fun-pointer member: `U0 (*derive)(...)` — the
                    // class's method form.
                    self.tok(); // '('
                    if !self.eat_p(Punct::Star) {
                        self.err(DiagId::ExpectedStar);
                        return None;
                    }
                    let mut fstars = 1u8;
                    while self.eat_p(Punct::Star) {
                        fstars += 1;
                        if fstars > self.ptr_stars_num() {
                            self.err(DiagId::PointerTooDeep);
                            return None;
                        }
                    }
                    let name = match &self.peek_ref().kind {
                        TokenKind::Ident(_) => Some(Self::ident_from(&self.tok())?),
                        TokenKind::Punct(
                            Punct::Comma | Punct::Semicolon | Punct::RParen | Punct::RBrace,
                        ) => None,
                        _ => {
                            self.err(DiagId::ExpectedIdentifier);
                            return None;
                        }
                    };
                    self.expect_p(Punct::RParen, DiagId::MissingRParen)?;
                    self.expect_p(Punct::LParen, DiagId::ExpectedLParen)?;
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
                        meta: Vec::new(),
                        span: base_span,
                        inline_class: None,
                    }
                } else {
                    let name = match &self.peek_ref().kind {
                        TokenKind::Ident(_) => Some(Self::ident_from(&self.tok())?),
                        TokenKind::Punct(
                            Punct::Comma | Punct::Semicolon | Punct::RParen | Punct::RBrace,
                        ) => None,
                        _ => {
                            self.err(DiagId::ExpectedIdentifier);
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
                        meta: Vec::new(),
                        span: base_span,
                        inline_class: None,
                    }
                };
                // Member metadata: trailing `name [string|expr]` items —
                // recorded on the member (reflective data, not code).
                let mut meta = Vec::new();
                while matches!(self.peek_ref().kind, TokenKind::Ident(_)) {
                    let mname = Self::ident_from(&self.tok())?;
                    let value = if let TokenKind::Str(s) = &self.peek_ref().kind.clone() {
                        let s = s.clone();
                        let _ = self.tok();
                        Some(ast::MetaValue::Str(s))
                    } else {
                        Some(ast::MetaValue::Expr(self.parse_expr()?))
                    };
                    meta.push(ast::MemberMeta { name: mname, value });
                }
                let mut param = param;
                param.meta = meta;
                members.push(ClassMember::Var(param));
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
            self.err(DiagId::MissingSemi);
            return None;
        }
        Some(members)
    }

    /// `extern`/`import`/`_extern`/`_import`/`_intern` binding
    /// declarations. Sys-sym validation for the `_`-family targets is M2
    /// (M1 checks identifier presence only); the "import not needed"
    /// check is an AOT-mode concern — deferred.
    fn parse_extern(&mut self, kw: Keyword, flags: FlagAcc) -> Option<Stmt> {
        let start = self.tok(); // keyword
        if self.in_fun {
            self.err(DiagId::NotAllowedInFun);
            return None;
        }
        // Build the binding with its syntax-carried payload: the
        // differently named system sym (`_`-family) or the opcode value
        // (`_intern`).
        let bind = match kw {
            Keyword::Extern => Bind::Extern,
            Keyword::Import => Bind::Import,
            Keyword::UnderscoreIntern => Bind::Intern(self.parse_expr()?),
            Keyword::UnderscoreExtern | Keyword::UnderscoreImport => {
                if !matches!(self.peek_ref().kind, TokenKind::Ident(_)) {
                    self.err(DiagId::ExpectedSystemSymbol);
                    return None;
                }
                let target = Self::ident_from(&self.tok())?;
                if kw == Keyword::UnderscoreExtern {
                    Bind::UnderscoreExtern(target)
                } else {
                    Bind::UnderscoreImport(target)
                }
            }
            // Only the five extern-family keywords reach this funnel.
            _ => return None,
        };
        let decls = self.parse_extern_items(bind.clone(), flags)?;
        Some(Stmt::Extern(ExternDecl {
            bind,
            decls,
            span: self.last_span_of(&start.span),
        }))
    }

    /// Parses the declaration tail of an `extern`-family statement.
    fn parse_extern_items(&mut self, bind: Bind, flags: FlagAcc) -> Option<Vec<ExternItem>> {
        // `extern class Foo {...};` forward form.
        if matches!(self.peek_kw(), Some(Keyword::Class) | Some(Keyword::Union))
            && let DeclOut::Class(cd) = self.parse_class(flags)?
        {
            return Some(vec![ExternItem::Class(cd)]);
        }
        // Type-name token, then the shared declaration machinery. The
        // binding (payload included) rides into the declared function.
        if !matches!(self.peek_ref().kind, TokenKind::Ident(_)) {
            self.err(DiagId::ExpectedType);
            return None;
        }
        match self.parse_decl(bind, flags)? {
            DeclOut::Fun(f) => Some(vec![ExternItem::Fun(*f)]),
            DeclOut::Vars(v) => Some(v.into_iter().map(ExternItem::Var).collect::<Vec<_>>()),
            DeclOut::Class(cd) => Some(vec![ExternItem::Class(cd)]),
            DeclOut::ClassVars(cd, v) => {
                let mut items = vec![ExternItem::Class(cd)];
                items.extend(v.into_iter().map(ExternItem::Var));
                Some(items)
            }
        }
    }

    /// Converts a parsed declaration into its statement list (variable
    /// lists flatten into sibling `Stmt::VarDecl`s).
    fn decl_to_stmts(out: DeclOut) -> Vec<Stmt> {
        match out {
            DeclOut::Fun(f) => vec![Stmt::FunDecl(*f)],
            DeclOut::Vars(v) => v.into_iter().map(Stmt::VarDecl).collect(),
            DeclOut::Class(c) => vec![Stmt::ClassDecl(c)],
            DeclOut::ClassVars(c, v) => {
                let mut stmts = vec![Stmt::ClassDecl(c)];
                stmts.extend(v.into_iter().map(Stmt::VarDecl));
                stmts
            }
        }
    }

    // ------------------------------------------------------------------
    // Expressions
    // ------------------------------------------------------------------
    //
    // Precedence levels follow the language's documented precedence
    // structure (`research/holyc/04-operators-expressions.md`); the ladder
    // below runs loosest → tightest:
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
            end: self.last_span.end,
        }
    }

    /// Assignment (`=` family): right-associative, the loosest binary
    /// level. Nesting-guarded: the RHS recursion is unbounded in source
    /// depth (`a=b=c=…`).
    fn parse_assign(&mut self) -> Option<Expr> {
        if !self.nest_enter("expression") {
            return None;
        }
        let r = self.parse_assign_inner();
        self.nest_leave();
        r
    }

    /// The unguarded assignment-level body.
    fn parse_assign_inner(&mut self) -> Option<Expr> {
        let s0 = self.peek_ref().span;
        let lhs = self.parse_or_or()?;
        let lhs_depth = self.expr_depth;
        let op = match &self.peek_ref().kind {
            TokenKind::Punct(p) => match Self::assign_op(*p) {
                Some(op) => op,
                None => return Some(lhs),
            },
            _ => return Some(lhs),
        };
        let _ = self.tok();
        let value = self.parse_assign()?;
        let depth = lhs_depth.max(self.expr_depth) + 1;
        if !self.construct("assignment", depth) {
            return None;
        }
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

    /// The `||` precedence level.
    fn parse_or_or(&mut self) -> Option<Expr> {
        self.parse_binary_level(&[Punct::OrOr], BinOp::OrOr, Self::parse_xor_xor)
    }

    /// The `^^` precedence level.
    fn parse_xor_xor(&mut self) -> Option<Expr> {
        self.parse_binary_level(&[Punct::XorXor], BinOp::XorXor, Self::parse_and_and)
    }

    /// The `&&` precedence level.
    fn parse_and_and(&mut self) -> Option<Expr> {
        self.parse_binary_level(&[Punct::AndAnd], BinOp::AndAnd, Self::parse_cmp2)
    }

    /// The `==`/`!=` precedence level.
    fn parse_cmp2(&mut self) -> Option<Expr> {
        self.parse_binary_level(
            &[Punct::EquEqu, Punct::NotEqu],
            BinOp::EquEqu, // refined below by the operator
            Self::parse_cmp,
        )
    }

    /// The `<`/`>`/`<=`/`>=` precedence level.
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

    /// The `+`/`-` precedence level.
    fn parse_add(&mut self) -> Option<Expr> {
        self.parse_binary_level(&[Punct::Plus, Punct::Minus], BinOp::Add, Self::parse_pipe)
    }

    /// The `|` precedence level — *tighter* than `+`, a HolyC divergence from C.
    fn parse_pipe(&mut self) -> Option<Expr> {
        self.parse_binary_level(&[Punct::Pipe], BinOp::Or, Self::parse_caret)
    }

    /// The `^` precedence level.
    fn parse_caret(&mut self) -> Option<Expr> {
        self.parse_binary_level(&[Punct::Caret], BinOp::Xor, Self::parse_amp)
    }

    /// The `&` precedence level.
    fn parse_amp(&mut self) -> Option<Expr> {
        self.parse_binary_level(&[Punct::Amp], BinOp::BitAnd, Self::parse_mul)
    }

    /// The `*`/`/`/`%` precedence level.
    fn parse_mul(&mut self) -> Option<Expr> {
        self.parse_binary_level(
            &[Punct::Star, Punct::Slash, Punct::Percent],
            BinOp::Mul, // refined below by the operator
            Self::parse_shift,
        )
    }

    /// `<<`/`>>`/`` ` `` — the *tightest* binary level; `` ` `` is
    /// right-associative, shifts are left-associative. Nesting-guarded (the
    /// power recursion is unbounded in source depth).
    fn parse_shift(&mut self) -> Option<Expr> {
        if !self.nest_enter("expression") {
            return None;
        }
        let r = self.parse_shift_inner();
        self.nest_leave();
        r
    }

    /// The unguarded shift/power-level body. Like
    /// [`Parser::parse_binary_level`], the left-associative shifts fold
    /// iteratively into a left-deep tree whose depth is checked at every
    /// wrap against [`crate::dialect::CompilerOptions::max_ast_depth`].
    fn parse_shift_inner(&mut self) -> Option<Expr> {
        let s0 = self.peek_ref().span;
        let mut lhs = self.parse_unary()?;
        let mut lhs_depth = self.expr_depth;
        loop {
            if self.failed {
                return None;
            }
            let node = match &self.peek_ref().kind {
                TokenKind::Punct(Punct::Shl) => {
                    let _ = self.tok();
                    let rhs = self.parse_unary()?;
                    let depth = lhs_depth.max(self.expr_depth) + 1;
                    if !self.construct("shift", depth) {
                        return None;
                    }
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
                    let depth = lhs_depth.max(self.expr_depth) + 1;
                    if !self.construct("shift", depth) {
                        return None;
                    }
                    Expr::Binary {
                        op: BinOp::Shr,
                        lhs: Box::new(lhs),
                        rhs: Box::new(rhs),
                        span: self.expr_span(s0),
                    }
                }
                TokenKind::Punct(Punct::Power) => {
                    let _ = self.tok();
                    // Right-associative: recurse (recursion-guarded).
                    let rhs = self.parse_shift()?;
                    let depth = lhs_depth.max(self.expr_depth) + 1;
                    if !self.construct("power", depth) {
                        return None;
                    }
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
            lhs_depth = self.expr_depth;
        }
        Some(lhs)
    }

    /// Generic left-associative binary level: parses `next` operands
    /// separated by any of `ops` (all producing `binop` — levels with
    /// distinct operators refine in the dedicated comparison/equality
    /// levels). The fold
    /// is iterative, but each wrap deepens the left-deep AST by one; the
    /// structural-depth bound is checked at every wrap so the tree never
    /// exceeds [`crate::dialect::CompilerOptions::max_ast_depth`].
    fn parse_binary_level(
        &mut self,
        ops: &[Punct],
        binop: BinOp,
        next: fn(&mut Self) -> Option<Expr>,
    ) -> Option<Expr> {
        let s0 = self.peek_ref().span;
        let mut lhs = next(self)?;
        let mut lhs_depth = self.expr_depth;
        loop {
            if self.failed {
                return None;
            }
            let p = match &self.peek_ref().kind {
                TokenKind::Punct(p) if ops.contains(p) => *p,
                _ => break,
            };
            let _ = self.tok();
            let rhs = next(self)?;
            let depth = lhs_depth.max(self.expr_depth) + 1;
            if !self.construct("binary", depth) {
                return None;
            }
            lhs = Expr::Binary {
                op: Self::binop_for(p).unwrap_or(binop),
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span: self.expr_span(s0),
            };
            lhs_depth = depth;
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

    /// Prefix unary operators; `+` is a no-op. Nesting-guarded: unary
    /// chains recurse directly, and every parenthesized group descends
    /// through here.
    fn parse_unary(&mut self) -> Option<Expr> {
        if !self.nest_enter("expression") {
            return None;
        }
        let r = self.parse_unary_inner();
        self.nest_leave();
        r
    }

    /// The unguarded unary-level body.
    fn parse_unary_inner(&mut self) -> Option<Expr> {
        let s0 = self.peek_ref().span;
        let op = match &self.peek_ref().kind {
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
        let depth = self.expr_depth + 1;
        if !self.construct("unary", depth) {
            return None;
        }
        Some(Expr::Unary {
            op,
            expr: Box::new(e),
            span: self.expr_span(s0),
        })
    }

    /// Postfix modifiers (the tightest level): calls, casts, subscripts,
    /// member access, `++`/`--`.
    /// Postfix modifiers: calls, casts, subscripts, member access,
    /// `++`/`--`. The loop is iterative, yet each wrap deepens the
    /// left-deep AST by one; every wrap checks the new structural depth
    /// against [`crate::dialect::CompilerOptions::max_ast_depth`] before
    /// constructing, so chains of any source length cannot build an
    /// unboundedly deep tree.
    fn parse_postfix(&mut self) -> Option<Expr> {
        let mut e = self.parse_primary()?;
        let mut e_depth = self.expr_depth;
        loop {
            if self.failed {
                return None;
            }
            let s0 = self.peek_ref().span;
            match &self.peek_ref().kind {
                TokenKind::Punct(Punct::LParen) => {
                    // Cast vs call: syntactic in M1 (module docs).
                    if let Some(ty) = self.try_cast() {
                        let depth = e_depth + 1;
                        if !self.construct("cast", depth) {
                            return None;
                        }
                        e = Expr::Cast {
                            expr: Box::new(e),
                            ty,
                            span: self.expr_span(s0),
                        };
                    } else {
                        let args = self.parse_args()?;
                        let depth = e_depth.max(self.expr_depth) + 1;
                        if !self.construct("call", depth) {
                            return None;
                        }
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
                    self.expect_p(Punct::RBrack, DiagId::MissingRBrack)?;
                    let depth = e_depth.max(self.expr_depth) + 1;
                    if !self.construct("subscript", depth) {
                        return None;
                    }
                    e = Expr::Index {
                        base: Box::new(e),
                        index: Box::new(index),
                        span: self.expr_span(s0),
                    };
                }
                TokenKind::Punct(Punct::Dot) => {
                    let _ = self.tok(); // '.'
                    let name = self.ident_tok()?;
                    let depth = e_depth + 1;
                    if !self.construct("member", depth) {
                        return None;
                    }
                    e = Expr::Member {
                        base: Box::new(e),
                        name: Self::ident_from(&name)?,
                        arrow: false,
                        span: self.expr_span(s0),
                    };
                }
                TokenKind::Punct(Punct::Arrow) => {
                    let _ = self.tok(); // '->'
                    let name = self.ident_tok()?;
                    let depth = e_depth + 1;
                    if !self.construct("member", depth) {
                        return None;
                    }
                    e = Expr::Member {
                        base: Box::new(e),
                        name: Self::ident_from(&name)?,
                        arrow: true,
                        span: self.expr_span(s0),
                    };
                }
                TokenKind::Punct(Punct::PlusPlus) => {
                    let _ = self.tok();
                    let depth = e_depth + 1;
                    if !self.construct("postfix", depth) {
                        return None;
                    }
                    e = Expr::PostIncDec {
                        op: PostOp::Inc,
                        expr: Box::new(e),
                        span: self.expr_span(s0),
                    };
                }
                TokenKind::Punct(Punct::MinusMinus) => {
                    let _ = self.tok();
                    let depth = e_depth + 1;
                    if !self.construct("postfix", depth) {
                        return None;
                    }
                    e = Expr::PostIncDec {
                        op: PostOp::Dec,
                        expr: Box::new(e),
                        span: self.expr_span(s0),
                    };
                }
                _ => break,
            }
            e_depth = self.expr_depth;
        }
        Some(e)
    }

    /// Postfix cast probe: the current token is `(`. When its content is
    /// a built-in intrinsic type name (optionally with stars) followed by
    /// `)`, consumes the cast and returns the type; otherwise rewinds
    /// completely and returns `None` (the caller parses a call). The
    /// decision is purely syntactic — the callee's actual type is not
    /// consulted at M1.
    fn try_cast(&mut self) -> Option<Ty> {
        let mut consumed: Vec<Token> = Vec::new();
        consumed.push(self.tok()); // '('
        // Gate without consuming: the token after `(` must be a built-in
        // intrinsic type name. Function-call arguments fail this gate
        // and are never consumed or cloned.
        if !matches!(
            &self.peek_ref().kind,
            TokenKind::Ident(name) if builtin_type_size(name).is_some()
        ) {
            Self::rewind(consumed, self);
            return None;
        }
        let t = self.tok();
        let name = Self::ident_from(&t)?;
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
        // Failure: rewind the stars and `(`, then put `t` back ahead of
        // them so the stream order is restored exactly.
        Self::rewind(consumed, self);
        self.push_back(t);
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
    ///
    /// Per the [`Parser::expr_depth`] invariant, on return the field holds
    /// the **maximum** structural depth of the argument expressions (0
    /// when there are none), so the enclosing call node can bound its own
    /// construction depth in O(1).
    fn parse_args(&mut self) -> Option<Vec<Arg>> {
        let open = self.tok(); // '('
        let mut args = Vec::new();
        let mut max_depth = 0usize;
        if self.eat_p(Punct::RParen) {
            self.expr_depth = max_depth;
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
            max_depth = max_depth.max(self.expr_depth);
            args.push(Arg {
                expr,
                span: self.expr_span(open.span),
            });
            if self.eat_p(Punct::Comma) {
                continue;
            }
            self.expect_p(Punct::RParen, DiagId::MissingRParen)?;
            break;
        }
        self.expr_depth = max_depth;
        Some(args)
    }

    /// Primary expressions: literals, identifiers, `$$`, parenthesized
    /// groups, and the `sizeof`/`offset`/`defined` keywords.
    fn parse_primary(&mut self) -> Option<Expr> {
        let s0 = self.peek_ref().span;
        // Admission check first: a malformed primary leaves the offending
        // token unconsumed for error recovery.
        if !matches!(
            &self.peek_ref().kind,
            TokenKind::I64(_)
                | TokenKind::F64(_)
                | TokenKind::Str(_)
                | TokenKind::CharConst(_)
                | TokenKind::Punct(Punct::Dollar | Punct::LParen)
                | TokenKind::Ident(_)
        ) {
            self.err(DiagId::MissingExpression);
            return None;
        }
        let t = self.tok();
        match t.kind {
            TokenKind::I64(v) => Some(self.leaf(Expr::Lit(ExprLit::Int(v)))),
            TokenKind::F64(v) => Some(self.leaf(Expr::Lit(ExprLit::Float(v)))),
            TokenKind::Str(s) => {
                // Adjacent string literals concatenate into one value.
                // The lexer emits each `"…"` as its own token (the golden
                // stream is unaffected); the join happens here.
                let mut joined: String = s.into();
                while matches!(self.peek_ref().kind, TokenKind::Str(_)) {
                    let TokenKind::Str(next) = self.tok().kind else {
                        continue; // admission check above admits strings only
                    };
                    joined.push_str(&next);
                }
                Some(self.leaf(Expr::Lit(ExprLit::Str(joined.into()))))
            }
            TokenKind::CharConst(v) => Some(self.leaf(Expr::Lit(ExprLit::Char(v as i64)))),
            TokenKind::Punct(Punct::Dollar) => Some(self.leaf(Expr::Dollar { span: s0 })),
            TokenKind::Punct(Punct::LParen) => {
                // Prefix typecast rejection: `(` followed by a built-in
                // intrinsic type name is the forbidden prefix-cast form.
                let t2 = self.tok();
                let is_type = matches!(&t2.kind, TokenKind::Ident(name)
                    if builtin_type_size(name).is_some());
                self.push_back(t2);
                if is_type {
                    self.err(DiagId::PrefixCast);
                    return None;
                }
                let e = self.parse_expr()?;
                self.expect_p(Punct::RParen, DiagId::MissingRParen)?;
                // A parenthesized group adds no AST node: the operand's
                // tracked depth passes through unchanged.
                Some(e)
            }
            TokenKind::Ident(name) => {
                if let Some(kw) = keyword_from_name(&name) {
                    return match kw {
                        Keyword::SizeOf => self.parse_sizeof(s0),
                        Keyword::Offset => self.parse_offsetof(s0),
                        Keyword::Defined => self.parse_defined(s0),
                        _ => Some(self.leaf(Expr::Ident(Ident { name, span: t.span }))),
                    };
                }
                Some(self.leaf(Expr::Ident(Ident { name, span: t.span })))
            }
            _ => None, // excluded by the admission check above
        }
    }

    /// Records a leaf expression (structural depth 1) per the
    /// [`Parser::expr_depth`] invariant and returns it.
    fn leaf(&mut self, e: Expr) -> Expr {
        self.expr_depth = 1;
        e
    }

    /// `sizeof` operand: consecutive `(`, identifier, `.member` chain,
    /// `*` stars, then one `)` per `(`. The keyword token itself is
    /// consumed by the caller.
    fn parse_sizeof(&mut self, s0: Span) -> Option<Expr> {
        let mut j = 0u32;
        while self.eat_p(Punct::LParen) {
            j += 1;
        }
        let mut target = self.path_operand()?;
        // `.member` chain (each link deepens the path by one).
        while self.eat_p(Punct::Dot) {
            let m = match &self.peek_ref().kind {
                TokenKind::Ident(_) => self.tok(),
                _ => {
                    self.err(DiagId::SizeOfMemberMissing);
                    return None;
                }
            };
            let depth = self.expr_depth + 1;
            if !self.construct("member path", depth) {
                return None;
            }
            target = Expr::Member {
                base: Box::new(target),
                name: Self::ident_from(&m)?,
                arrow: false,
                span: self.expr_span(s0),
            };
        }
        let mut stars = 0u8;
        while self.eat_p(Punct::Star) {
            stars += 1;
        }
        for _ in 0..j {
            self.expect_p(Punct::RParen, DiagId::MissingRParen)?;
        }
        let depth = self.expr_depth + 1;
        if !self.construct("sizeof", depth) {
            return None;
        }
        Some(Expr::SizeOf {
            target: Box::new(target),
            stars,
            span: self.expr_span(s0),
        })
    }

    /// `offset` operand: identifier, then at least one `.member` link.
    /// The keyword token itself is consumed by the caller.
    fn parse_offsetof(&mut self, s0: Span) -> Option<Expr> {
        let mut j = 0u32;
        while self.eat_p(Punct::LParen) {
            j += 1;
        }
        let mut target = self.path_operand()?;
        if !self.eat_p(Punct::Dot) {
            self.err(DiagId::OffsetNeedsDotMember);
            return None;
        }
        loop {
            let m = self.ident_tok()?;
            let depth = self.expr_depth + 1;
            if !self.construct("member path", depth) {
                return None;
            }
            target = Expr::Member {
                base: Box::new(target),
                name: Self::ident_from(&m)?,
                arrow: false,
                span: self.expr_span(s0),
            };
            if !self.eat_p(Punct::Dot) {
                break;
            }
        }
        for _ in 0..j {
            self.expect_p(Punct::RParen, DiagId::MissingRParen)?;
        }
        let depth = self.expr_depth + 1;
        if !self.construct("offset", depth) {
            return None;
        }
        Some(Expr::Offset {
            target: Box::new(target),
            span: self.expr_span(s0),
        })
    }

    /// Shared `sizeof`/`offset` path root: a single identifier, or
    /// [`DiagId::SizeOfOperandNotType`].
    fn path_operand(&mut self) -> Option<Expr> {
        if !matches!(self.peek_ref().kind, TokenKind::Ident(_)) {
            self.err(DiagId::SizeOfOperandNotType);
            return None;
        }
        let t = self.tok();
        Some(self.leaf(Expr::Ident(Self::ident_from(&t)?)))
    }

    /// `defined` subject: consecutive `(`, then *exactly one* token (a
    /// non-identifier folds to FALSE without error), then one `)` per
    /// `(`. In the parenthesis-free form the token **after** the subject
    /// is additionally consumed and discarded — the project's recorded
    /// token-accounting decision, which keeps this lane consistent with
    /// the lexer's constant-expression evaluator (`eval_defined`). The
    /// parenthesized form uses conventional balanced parentheses: this
    /// is a deliberate project decision (recorded rationale: the
    /// project's research notes). The keyword token itself is consumed
    /// by the caller.
    fn parse_defined(&mut self, s0: Span) -> Option<Expr> {
        let mut j = 0u32;
        while self.eat_p(Punct::LParen) {
            j += 1;
        }
        let t = self.tok(); // exactly one token, consumed unconditionally
        let name = match &t.kind {
            TokenKind::Ident(_) => Self::ident_from(&t),
            _ => None,
        };
        if j == 0 {
            // Parenthesis-free form: the token following the subject is
            // consumed (and discarded) so both `defined` lanes account
            // tokens identically.
            let _ = self.tok();
        }
        for _ in 0..j {
            self.expect_p(Punct::RParen, DiagId::MissingRParen)?;
        }
        Some(self.leaf(Expr::Defined {
            name,
            span: self.expr_span(s0),
        }))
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
                .map(|d| (d.id, d.class()))
                .collect::<Vec<_>>()
        );
        u
    }

    /// Parses `src`, asserts failure, returns the diagnostic IDs.
    fn errs_of(src: &str) -> Vec<DiagId> {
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
    // Expression precedence (the documented HC-EXP structure)
    // ------------------------------------------------------------------

    #[test]
    fn shifts_bind_tighter_than_add() {
        // Shifts bind tighter than `+` in HolyC: the accumulation in the
        // assignment applies the digit *after* each shift (the language's
        // documented precedence quirk; the input exercises it below).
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
        // warn; the language parses it left-associatively).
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
        // language has no member-function declaration form).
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
        assert!(matches!(e.bind, Bind::Extern));
        assert!(matches!(&e.decls[0], ExternItem::Fun(_)));
        let Stmt::Extern(e) = &u.stmts[2] else {
            panic!()
        };
        let Bind::UnderscoreExtern(id) = &e.bind else {
            panic!()
        };
        assert_eq!(&*id.name, "_Sys");
        let Stmt::Extern(e) = &u.stmts[3] else {
            panic!()
        };
        assert!(matches!(&e.decls[0], ExternItem::Fun(_)));
        // The opcode payload rides the binding, on both the statement and
        // the declared function.
        let Bind::Intern(op) = &e.bind else {
            panic!("expected `_intern` binding, got {:?}", e.bind)
        };
        assert!(matches!(op, Expr::Lit(ExprLit::Int(42))));
        let ExternItem::Fun(f) = &e.decls[0] else {
            panic!()
        };
        assert_eq!(f.bind, e.bind);
        let Stmt::Extern(e) = &u.stmts[4] else {
            panic!()
        };
        assert!(matches!(&e.decls[0], ExternItem::Class(_)));
    }

    #[test]
    fn bodyless_forward_class() {
        // `extern class Q;` — the forward-declaration form parses with no
        // members and the forward flag set; a braced empty body is a
        // definition, not a forward declaration.
        let u = unit_of("extern class Q;");
        let Stmt::Extern(e) = &u.stmts[0] else {
            panic!()
        };
        let ExternItem::Class(cd) = &e.decls[0] else {
            panic!()
        };
        assert!(cd.forward);
        assert!(cd.members.is_empty());
        assert_eq!(&*cd.name.name, "Q");

        let u = unit_of("class E {};");
        let Stmt::ClassDecl(cd) = &u.stmts[0] else {
            panic!()
        };
        assert!(!cd.forward, "a braced empty body is a definition");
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
        assert_eq!(f.params[0].reg, RegSpec::Reg);
        assert_eq!(f.params[1].reg, RegSpec::NoReg);
        let RegSpec::RegNamed(id) = &f.params[2].reg else {
            panic!()
        };
        assert_eq!(&*id.name, "R15");
    }

    #[test]
    fn too_many_stars_rejected() {
        // HolyC limit is 4.
        assert!(errs_of("I64 ***** x;").contains(&DiagId::PointerTooDeep));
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
        assert!(errs_of("do x=1; until (x);").contains(&DiagId::MissingWhile));
        assert!(errs_of("do x=1 while (x)").contains(&DiagId::MissingSemi));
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
        assert!(errs_of("U0 F() { switch x { } }").contains(&DiagId::ExpectedSwitchHeader));
    }

    #[test]
    fn dft_is_not_default() {
        // `dft:` is *not* the default label — it falls to the label path
        // (`dft` is not a keyword; `default` is keyword 24).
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
        assert!(errs_of("break;").contains(&DiagId::BreakNotAllowed));
        let u = unit_of("while (x) break;");
        assert!(matches!(one(&u), Stmt::While { .. }));
    }

    #[test]
    fn return_outside_fun_rejected() {
        assert!(errs_of("return 1;").contains(&DiagId::ReturnValueOutsideFun));
    }

    #[test]
    fn try_requires_catch() {
        let u = unit_of("try { a=1; } catch { b=2; }");
        assert!(matches!(one(&u), Stmt::Try { .. }));
        assert!(errs_of("try { a=1; }").contains(&DiagId::MissingCatch));
    }

    #[test]
    fn asm_block_capture_with_nesting() {
        let u = unit_of("asm { MOV RAX, 1; if (x) { y=2; } }");
        let Stmt::Asm(a) = one(&u) else { panic!() };
        // Brace-depth counting keeps the nested block's tokens.
        let names: Vec<String> = a
            .tokens
            .iter()
            .filter_map(|t| match &t.kind {
                TokenKind::Ident(name) => Some(name.to_string()),
                _ => None,
            })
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
        assert!(errs_of("top:").contains(&DiagId::LabelAtGlobalScope));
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
        // Identifier content → call (M1 divergence: sema would reject
        // `x(f)` for a non-class `x` — M2 re-derives).
        let u = unit_of("f(x);");
        let Stmt::Expr { expr, .. } = one(&u) else {
            panic!()
        };
        assert!(matches!(expr, Expr::Call { .. }));
    }

    #[test]
    fn prefix_cast_rejected() {
        // A `(` followed by a type name is the forbidden prefix-cast
        // form. M1 recognizes the built-in intrinsic spellings; bare
        // `I64`/`U64`/... are source-level unions, not intrinsic type
        // names, so `(I64)x` parses as a grouped expression at M1
        // (recorded divergence — M2 re-derives this from symbols).
        assert!(errs_of("(U0)x;").contains(&DiagId::PrefixCast));
        assert!(errs_of("(I64i)x;").contains(&DiagId::PrefixCast));
        // `(I64)x` is a group followed by an identifier: sema would
        // reject it, M1 reports the missing `;`.
        assert!(errs_of("(I64)x;").contains(&DiagId::MissingSemi));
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
        assert!(errs_of("sizeof 5;").contains(&DiagId::SizeOfOperandNotType));
        assert!(errs_of("sizeof(I64;").contains(&DiagId::MissingRParen));
    }

    #[test]
    fn offset_forms() {
        let u = unit_of("offset(CFile.de.dv);");
        let Stmt::Expr { expr, .. } = one(&u) else {
            panic!()
        };
        assert!(matches!(expr, Expr::Offset { .. }));
        assert!(errs_of("offset(CFile);").contains(&DiagId::OffsetNeedsDotMember));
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
        // Non-identifier subject: no error (folds FALSE in M2). The
        // parenthesis-free form consumes the token after the subject
        // (recorded project decision — see `parse_defined`), so the
        // fixture carries a filler token before the `;`.
        let u = unit_of("defined 5 6;");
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
        assert!(errs_of("a?b:c;").contains(&DiagId::MissingSemi));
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

#[cfg(test)]
mod anon_union_tests {
    use super::*;
    use crate::dialect::CompilerOptions;

    /// Parses `src` and returns (diagnostics, unit).
    fn parse(src: &str) -> (Vec<DiagId>, Unit) {
        let mut lx = Lexer::new(CompilerOptions::default());
        lx.push_str_source("test.hc", src);
        let mut p = Parser::new(&mut lx);
        let u = p.parse_unit();
        (lx.diagnostics().iter().map(|d| d.id).collect(), u)
    }

    #[test]
    fn anon_inline_union_decl() {
        let (diags, u) = parse("I64i union { U8 b; } x;");
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(u.stmts.len(), 1);
        let Stmt::VarDecl(v) = &u.stmts[0] else {
            panic!("expected VarDecl, got {:?}", u.stmts[0]);
        };
        let cd = v.inline_class.as_ref().expect("inline class");
        assert_eq!(cd.kind, ClassKind::Union);
        assert_eq!(cd.members.len(), 1);
    }
}
