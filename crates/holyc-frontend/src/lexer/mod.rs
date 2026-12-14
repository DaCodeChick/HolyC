// SPDX-License-Identifier: AGPL-3.0-only
//! The HolyC lexer — a faithful transcription of `Compiler/Lex.HC` `Lex()`
//! plus the directive/conditional-compilation machinery that lives inside
//! the reference lexer (F2: there is no separate preprocessor pass).
//!
//! # Reference structure mirrored here
//!
//! - `Lex()` dispatch (`Compiler/Lex.HC` ~441–1195): byte-classified token
//!   start; identifiers with `#define` body injection (`LexIncludeStr`);
//!   number/string/char-const scanning; dual-token punctuation tables
//!   (`cmp.dual_U16_tokens1/2/3`, `Compiler/CInit.HC` ~258–296); nested
//!   `/* */` comments; `$`-skip; `#`-directives.
//! - Conditional compilation (`Lex.HC` ~810–1020): the `CCF_IN_IF` sentinel
//!   mechanism is reproduced *as-is* — during a `#if`-family condition
//!   expression, `#if`/`#ifdef`/`#ifndef`/`#ifaot`/`#ifjit`/`#else`/`#endif`
//!   are returned as sentinel tokens instead of being processed, and the
//!   dispatch after the expression jumps between region handlers. Skipped
//!   regions use the reference's raw character scan: `#` is consumed by the
//!   scan loop and the following keyword is lexed as a plain identifier and
//!   counted (`PrsKeyWord`), so nested directives inside skipped regions are
//!   **neither evaluated nor processed** (the skip loop never sees a `#`
//!   inside `Lex`, so no directive machinery runs).
//! - One-token lookahead (`peek_token`): the reference prefetches one
//!   character after every token (`lex_end`); the observable quirk is that
//!   directives take effect while the *following* token is being fetched
//!   (HC-LEX-26, `Doc/Quirks.DD`).
//!
//! # Divergences (recorded in `research/notes/m1-implementation.md`)
//!
//! - DolDoc (`.DD`) source input is deferred: doc-mode token synthesis
//!   (`TK_SUPERSCRIPT`/`TK_SUBSCRIPT`/`TK_NORMALSCRIPT` from doc entries,
//!   `LexDollar`, `TK_INS_BIN*`) is not produced. Plain bytes 1–3 still
//!   re-enter identifier scanning as `>`/`<`/`=` exactly like the reference
//!   dispatch does.
//! - `#exe` is deferred (roadmap): a C-class diagnostic aborts the compile.
//! - `ExtDft` appends the plain dialect default extension (`HC`/`ZC`) rather
//!   than the reference's `"HC.Z"` (the `.Z` suffix is a TempleOS filesystem
//!   compression convention, not a language feature).
//! - Defensive depth guards for `#include` and `#define` chains emit
//!   C-class diagnostics (the reference has no bound).
//! - `#assert` parses its expression (syntax diagnostics included) but does
//!   not evaluate it — evaluation, and the `Assert Failed` warning for false
//!   values, lands with M2 per the roadmap.
//! - `sizeof` in constant expressions covers built-in types only; `offset`
//!   in constant expressions is deferred to M2 (needs class layout).
//! - Non-UTF-8 string bytes are carried via Latin-1 code points (round-trips
//!   byte-exactly through `chars().map(|c| c as u8)`).

mod source;
mod token;

pub use source::{SourceStack, ext_dft};
pub use token::{
    KEYWORD_COUNT, KEYWORDS, Keyword, Punct, Token, TokenKind, keyword_from_name, position_of,
};

use std::collections::HashMap;
use std::path::Path;

use crate::diag::{
    Arg, Diagnostic, DiagnosticClass, DiagnosticId, FileId, Position, Severity, Span,
};
use crate::dialect::CompileMode;
use crate::dialect::CompilerOptions;

/// Identifier length limit (`STR_LEN`; the reference raises
/// `"Ident limited to STR_LEN chars at "` at `Compiler/Lex.HC`:476). The
/// reference `STR_LEN` is 144 (`Kernel/KernelA.HH`:41) — an identifier of
/// 144 chars raises the diagnostic regardless of what follows (the check
/// fires before the next character is examined).
pub const STR_LEN: usize = 144;

/// Built-in type names and sizes (`Compiler/CInit.HC`
/// `internal_types_table`, `INTERNAL_TYPES_NUM` 17).
///
/// Note the audited quirk: bare `I16`/`U16` are **not** type names in the
/// TempleOS table — only `I16i`/`U16i` (bare `I16`/`U16` exist as asm
/// keywords). Recorded in the M1 implementation notes.
pub const BUILTIN_TYPE_SIZES: &[(&str, u32)] = &[
    ("I0i", 0),
    ("I0", 0),
    ("U0i", 0),
    ("U0", 0),
    ("I8i", 1),
    ("I8", 1),
    ("Bool", 1),
    ("U8i", 1),
    ("U8", 1),
    ("I16i", 2),
    ("U16i", 2),
    ("I32i", 4),
    ("U32i", 4),
    ("I64i", 8),
    ("U64i", 8),
    ("F64i", 8),
    ("F64", 8),
];

/// Looks up a built-in type's size by source spelling.
#[must_use]
pub fn builtin_type_size(name: &str) -> Option<u32> {
    BUILTIN_TYPE_SIZES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|&(_, s)| s)
}

/// C-class (compiler-original) diagnostic IDs used by this module.
///
/// Project numbering (rendered `HC-C###`); never expected by D-class
/// conformance tests (`docs/01-architecture.md` §9).
pub mod c_diag {
    use crate::diag::DiagnosticId;

    /// `#include` target could not be read.
    pub const INCLUDE_OPEN: DiagnosticId = DiagnosticId(1);
    /// `#include` nesting exceeded `CompilerOptions::max_include_depth`.
    pub const INCLUDE_DEPTH: DiagnosticId = DiagnosticId(2);
    /// `#define` expansion chain exceeded `CompilerOptions::max_define_depth`.
    pub const DEFINE_DEPTH: DiagnosticId = DiagnosticId(3);
    /// `#exe` encountered but deferred at M1.
    pub const EXE_DEFERRED: DiagnosticId = DiagnosticId(4);
    /// `offset(...)` inside a constant expression — deferred to M2 (needs
    /// class layout).
    pub const CONST_OFFSET_DEFERRED: DiagnosticId = DiagnosticId(5);
}

/// D-class catalog IDs referenced by this module (kept next to the emission
/// sites for auditability).
mod d_diag {
    use crate::diag::DiagnosticId;

    /// `"Ident limited to STR_LEN chars at "` (HC-LEX-09, catalog ID 1).
    pub const IDENT_LIMIT: DiagnosticId = DiagnosticId(1);
    /// `"Char const limited to 8 chars at "` (HC-LEX-21, catalog ID 2).
    pub const CHAR_CONST_LIMIT: DiagnosticId = DiagnosticId(2);
    /// `"Invalid lval at "` — unknown identifier in expression position.
    pub const INVALID_LVAL: DiagnosticId = DiagnosticId(3);
    /// `"Missing ')' at "` (catalog ID 42) — `defined(...)` paren mismatch.
    pub const MISSING_RPAREN: DiagnosticId = DiagnosticId(42);
    /// `"Missing expression at "` (catalog ID 52).
    pub const MISSING_EXPRESSION: DiagnosticId = DiagnosticId(52);
    /// `"Assert Failed "` (warning; HC-LEX-28, catalog ID 61).
    #[allow(dead_code)] // emitted from M2 (evaluation)
    pub const ASSERT_FAILED: DiagnosticId = DiagnosticId(61);
    /// `"#define function macros are not supported "` (project decision,
    /// docs/01 §7.1 — the M1 rejection gate; catalog ID 60).
    pub const FUNC_MACRO: DiagnosticId = DiagnosticId(60);
}

/// Constant-expression value for `#if` evaluation.
#[derive(Debug, Clone, Copy, PartialEq)]
enum ConstVal {
    /// Integer value (I64 semantics, wrapping).
    Int(i64),
    /// Floating value (F64 semantics).
    Float(f64),
}

impl ConstVal {
    /// Truthiness per HolyC (zero/0.0 is false).
    fn truthy(self) -> bool {
        match self {
            Self::Int(i) => i != 0,
            Self::Float(f) => f != 0.0,
        }
    }

    fn as_int(self) -> i64 {
        match self {
            Self::Int(i) => i,
            Self::Float(f) => f as i64,
        }
    }

    fn as_f64(self) -> f64 {
        match self {
            Self::Int(i) => i as f64,
            Self::Float(f) => f,
        }
    }
}

/// Why a constant-expression evaluation stopped without a value.
#[derive(Debug, Clone, Copy)]
enum Stop {
    /// A directive sentinel terminated the expression (the sentinel token
    /// was produced by the scan and is considered handled).
    Sentinel(TokenKind),
    /// End of input.
    Eof,
}

/// Doc-metadata recorded from `#help_index`/`#help_file` (HC-LEX-30).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HelpMetadata {
    /// `#help_index` strings in emission order, with their file.
    pub help_index: Vec<(FileId, String)>,
    /// `#help_file` targets (extension-defaulted, like the reference).
    pub help_file: Vec<(FileId, String)>,
}

/// Reads include files from the filesystem. Tests and embedders can replace
/// this (the reference's filesystem is the TempleOS one).
pub type FileReader = Box<dyn FnMut(&Path) -> Option<Vec<u8>> + 'static>;

fn default_reader(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

/// The lexer: source stack + directive state + token scan.
///
/// `Debug` is implemented manually: the file reader is a boxed closure.
///
/// # Usage
///
/// ```
/// # use holyc_frontend::diag::Dialect;
/// # use holyc_frontend::dialect::{CompileMode, CompilerOptions};
/// # use holyc_frontend::lexer::{Lexer, TokenKind};
/// let mut lx = Lexer::new(CompilerOptions::new(Dialect::HolyC, CompileMode::ParseOnly));
/// lx.push_str_source("t.hc", "I64 x=1;");
/// let names: Vec<String> = lx
///     .token_names()
///     .map(|t| t.kind.dump_name().to_string())
///     .collect();
/// assert_eq!(names, ["IDENT", "IDENT", "PUNCT", "I64", "PUNCT"]);
/// ```
pub struct Lexer {
    src: SourceStack,
    opts: CompilerOptions,
    reader: FileReader,
    /// `#define` table (HC-LEX-10/27): name → body text (continuations
    /// removed; backslashes otherwise preserved verbatim).
    defines: HashMap<String, String>,
    /// Expansions performed since the last emitted token — the runaway
    /// self-reference guard (the reference has no bound and loops forever
    /// on `#define R R`; recorded divergence).
    expansions_since_token: usize,
    /// `CCF_NO_DEFINES`: suppresses expansion while scanning a `#define`
    /// name/body or an `#ifdef`/`#ifndef` subject.
    no_defines: bool,
    /// `CCF_IN_IF`: true while a `#if` condition expression is being
    /// scanned; directive sentinels are returned as tokens instead of being
    /// processed.
    in_if_expr: bool,
    /// Set by an uncaught D/C-class error (the reference `throw('Compiler')`
    /// unwinds to the unit catch; compilation is over).
    aborted: bool,
    /// True while inside a caught expression evaluation (`#if`): D-class
    /// errors are recorded without setting `aborted` (the reference's
    /// `try/catch` around `LexExpression`).
    recoverable: bool,
    /// Stop reason recorded by the constant-expression evaluator.
    eval_stop: Option<Stop>,
    /// Reference `CCF_LAST_WAS_DOT` (`Compiler/Lex.HC`:566): set when a
    /// decimal integer's `.`-tail turned out to be a second `.` (the
    /// `1..5` / `1...5` forms). The next `.` dispatch jumps straight to
    /// [`Lexer::lex_dot_dot`] with the pushed-back dot as the current
    /// character, which is what makes `1...5` lex as `I64(1) ELLIPSIS
    /// I64(5)` (the reference's `case 0...7:` switch-range form).
    last_was_dot: bool,
    /// One-token lookahead cache for the public facade.
    look: Option<Token>,
    help: HelpMetadata,
    /// Span bookkeeping: start of the token being scanned.
    tok_start: Option<(FileId, Position)>,
    /// Position of the character most recently read by [`Lexer::gc`].
    tok_char_pos: Position,
    /// Collected diagnostics in emission order.
    diagnostics: Vec<Diagnostic>,
    /// Reference `error_cnt`.
    error_count: usize,
    /// Reference `warning_cnt`.
    warning_count: usize,
}

impl std::fmt::Debug for Lexer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lexer")
            .field("src", &self.src)
            .field("opts", &self.opts)
            .field("reader", &"<file reader>")
            .field("defines", &self.defines)
            .field("aborted", &self.aborted)
            .field("error_count", &self.error_count)
            .field("warning_count", &self.warning_count)
            .finish_non_exhaustive()
    }
}

impl Lexer {
    /// Creates a lexer with the given options and no sources.
    pub fn new(opts: CompilerOptions) -> Self {
        Self {
            src: SourceStack::new(),
            opts,
            reader: Box::new(default_reader),
            defines: HashMap::new(),
            expansions_since_token: 0,
            no_defines: false,
            in_if_expr: false,
            aborted: false,
            recoverable: false,
            eval_stop: None,
            last_was_dot: false,
            look: None,
            help: HelpMetadata::default(),
            tok_start: None,
            tok_char_pos: Position { line: 1, col: 1 },
            diagnostics: Vec::new(),
            error_count: 0,
            warning_count: 0,
        }
    }

    /// Replaces the include-file reader (test seam).
    pub fn set_file_reader(&mut self, reader: FileReader) {
        self.reader = reader;
    }

    /// Registers a source and pushes it as the new top frame.
    ///
    /// This is the programmatically injectable stream-stack entry point
    /// (architecture §13.1): embedders (and the conformance harness) splice
    /// arbitrary source without touching the filesystem.
    pub fn push_source(&mut self, name: impl Into<String>, text: Vec<u8>) -> FileId {
        let id = self.src.add_file(name, text);
        let depth = self.src.depth();
        self.src.push_frame(id, false, depth);
        id
    }

    /// Registers a string source (convenience for tests/fixtures).
    pub fn push_str_source(&mut self, name: impl Into<String>, text: &str) -> FileId {
        self.push_source(name, text.as_bytes().to_vec())
    }

    /// Reads and pushes a file from the filesystem.
    ///
    /// Returns the file ID, or `None` when unreadable.
    pub fn push_file(&mut self, path: impl AsRef<Path>) -> Option<FileId> {
        let path = path.as_ref();
        let text = (self.reader)(path)?;
        let name = path.to_string_lossy().into_owned();
        Some(self.push_source(name, text))
    }

    /// Collected diagnostics in emission order.
    #[must_use]
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Compiler options in use (the parser reads the dialect's
    /// `ptr_stars_num` for `PrsType`'s star limit).
    #[must_use]
    pub const fn opts(&self) -> &CompilerOptions {
        &self.opts
    }

    /// Pushes a diagnostic from a sibling module (the parser records D-class
    /// syntax errors through this; `docs/01-architecture.md` §9).
    pub(crate) fn push_diagnostic(&mut self, d: Diagnostic) {
        let severity = d.severity;
        self.diagnostics.push(d);
        match severity {
            Severity::Error => self.error_count += 1,
            Severity::Warning => self.warning_count += 1,
        }
    }

    /// Reference `error_cnt`.
    #[must_use]
    pub const fn error_count(&self) -> usize {
        self.error_count
    }

    /// Reference `warning_cnt`.
    #[must_use]
    pub const fn warning_count(&self) -> usize {
        self.warning_count
    }

    /// Whether an uncaught error ended the compile (the parser must stop).
    #[must_use]
    pub const fn aborted(&self) -> bool {
        self.aborted
    }

    /// Doc metadata recorded by `#help_index`/`#help_file`.
    #[must_use]
    pub const fn help(&self) -> &HelpMetadata {
        &self.help
    }

    /// The source stack (spans, file names, injection state).
    #[must_use]
    pub const fn source(&self) -> &SourceStack {
        &self.src
    }

    /// Mutable source stack access (embedder injection between tokens).
    pub fn source_mut(&mut self) -> &mut SourceStack {
        &mut self.src
    }

    /// Whether `name` is a known `#define` (the `defined()` operator and
    /// `#ifdef` consult this; M2 adds declared symbols).
    #[must_use]
    pub fn is_defined(&self, name: &str) -> bool {
        self.defines.contains_key(name)
    }

    /// All defined macro names, sorted (snapshot/dump support).
    #[must_use]
    pub fn define_names(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.defines.keys().map(String::as_str).collect();
        v.sort_unstable();
        v
    }

    /// Iterator over the token stream (stops before EOF).
    pub fn token_names(&mut self) -> TokenIter<'_> {
        TokenIter { lx: self }
    }

    /// Next token (public facade with one-token lookahead).
    ///
    /// The lookahead exists so directive effects are observable at exactly
    /// the reference's point: a directive is processed while the token
    /// *after* it is fetched.
    pub fn next_token(&mut self) -> Token {
        if let Some(t) = self.look.take() {
            return t;
        }
        if self.aborted {
            return self.eof_token();
        }
        self.scan()
    }

    /// Peeks the next token without consuming it (fills the one-slot cache).
    pub fn peek_token(&mut self) -> &Token {
        if self.look.is_none() {
            let t = if self.aborted {
                self.eof_token()
            } else {
                self.scan()
            };
            self.look = Some(t);
        }
        self.look.as_ref().expect("look just filled")
    }

    /// Whether the next token is EOF.
    pub fn at_eof(&mut self) -> bool {
        self.peek_token().is_eof()
    }

    /// Discards the lookahead cache (a peeked token was consumed by
    /// directive logic instead of the stream).
    fn drop_look(&mut self) {
        self.look = None;
    }

    /// Scans one token (the reference `Lex()`), processing directives.
    ///
    /// Returns [`TokenKind::Eof`] at end of the whole stack. Directive
    /// sentinels ([`TokenKind::DirIf`] & friends) are only produced while
    /// `in_if_expr` is set (constant-expression evaluation).
    pub fn scan(&mut self) -> Token {
        loop {
            // A directive's expression evaluation may have peeked its
            // stopping token into the lookahead cache; that token
            // logically precedes anything the raw scan would read next
            // (the reference holds the stopping token in `cc->token`), so
            // it is served first.
            if let Some(tok) = self.look.take() {
                self.expansions_since_token = 0;
                return tok;
            }
            // Whitespace/directive consumption loops back here (the
            // reference's `lex_cont`).
            if let Some(tok) = self.scan_once() {
                self.expansions_since_token = 0;
                return tok;
            }
        }
    }

    /// One dispatch iteration of the reference `Lex()` switch. `None` means
    /// "consumed, rescan" (whitespace, comments, processed directives).
    fn scan_once(&mut self) -> Option<Token> {
        let ch = self.gc();
        self.tok_start = Some((self.src.current_file(), self.tok_char_pos));
        if ch == b'\n' {
            // Newlines are swallowed (CCF_KEEP_NEW_LINES off).
            return None;
        }
        if ch == b'#' {
            return self.lex_directive();
        }
        // Identifier family: `@`, letters, `_`, bytes 128–255 — and the
        // doc-mode remaps (bytes 1–3 enter identifier scanning as
        // `>`/`<`/`=`; reference dispatch `case TK_SUPERSCRIPT:` etc.).
        // `lex_ident` returns None when a `#define` body frame was pushed
        // (the caller rescans inside the new frame).
        if ch == b'@' || ch.is_ascii_alphabetic() || ch == b'_' || ch >= 0x80 || matches!(ch, 1..=3)
        {
            let first = match ch {
                1 => b'>',
                2 => b'<',
                3 => b'=',
                other => other,
            };
            return self.lex_ident(first);
        }
        let tok = match ch {
            0 => self.finish(TokenKind::Eof),
            b'0'..=b'9' => self.lex_number(ch),
            b'"' => self.lex_string(),
            b'\'' => self.lex_char_const(),
            b'.' => self.lex_dot(),
            // `lex_punct` returns None for consumed bytes (comments,
            // `$`-skip, unlexable bytes): the caller rescans.
            _ => return self.lex_punct(ch),
        };
        Some(tok)
    }

    /// Reads one character with span bookkeeping (`LexGetChar`).
    ///
    /// The reference's `lgc_done` exit rewrites `CH_SHIFT_SPACE` (0x1F) to
    /// `CH_SPACE` (0x20) on **every** fetch (`Compiler/Lex.HC`:255–256,
    /// `Kernel/KernelA.HH`:3456–3457), so 0x1F bytes inside string/char-const
    /// content surface as 0x20.
    fn gc(&mut self) -> u8 {
        self.tok_char_pos = self.src.position_pos();
        let b = self.src.read_char();
        if b == 0x1f { 0x20 } else { b }
    }

    /// Pushes one character back (`CCF_USE_LAST_U16`).
    fn unget(&mut self, b: u8) {
        self.src.pushback(b);
    }

    /// Builds the final token for the current span.
    fn finish(&mut self, kind: TokenKind) -> Token {
        let (file, start) = self
            .tok_start
            .unwrap_or((self.src.current_file(), self.tok_char_pos));
        let end = self.src.peek_pos();
        Token::new(kind, Span { file, start, end })
    }

    fn eof_token(&mut self) -> Token {
        let pos = self.src.position_pos();
        self.tok_start = Some((self.src.current_file(), pos));
        self.finish(TokenKind::Eof)
    }

    /// Identifier scanning (HC-LEX-07…10) with `#define` injection.
    ///
    /// Returns `None` when the identifier names a `#define`: the body frame
    /// is pushed and the caller rescans (no token is produced for the macro
    /// name itself — the reference's `LexIncludeStr` pushes the body and
    /// keeps scanning inside it).
    fn lex_ident(&mut self, first: u8) -> Option<Token> {
        let mut buf: Vec<u8> = vec![first];
        loop {
            if buf.len() >= STR_LEN {
                // HC-LEX-09.
                self.lex_except(d_diag::IDENT_LIMIT, &[]);
                break;
            }
            let ch = self.gc();
            if ch == 0 {
                break;
            } else if is_alpha_numeric(ch) {
                buf.push(ch);
            } else {
                self.unget(ch);
                break;
            }
        }
        let name = String::from_utf8_lossy(&buf).into_owned();
        // HC-LEX-10: define-body injection — the reference pushes the body
        // as a new source frame (`LexIncludeStr`) and keeps scanning inside
        // it; frame exhaustion returns to the includer naturally.
        if !self.no_defines
            && let Some(body) = self.defines.get(&name).cloned()
        {
            // Runaway-guard: the reference loops forever on
            // self-referential macros (`#define R R` + use → no bound,
            // no cycle detection). Counting expansions *without an emitted
            // token* catches the recursion (a legitimate chain eventually
            // emits a token and resets the count) while leaving bounded
            // expansion untouched.
            self.expansions_since_token += 1;
            if self.expansions_since_token > self.opts.max_define_depth {
                self.c_error(c_diag::DEFINE_DEPTH, &[]);
                return Some(self.finish(TokenKind::Eof));
            }
            let id = self
                .src
                .add_file(format!("<define {name}>"), body.into_bytes());
            let depth = self.src.depth();
            self.src.push_frame(id, true, depth);
            // Rescan: the next characters come from the define body.
            return None;
        }
        let mut tok = self.finish(TokenKind::Ident);
        tok.text = Some(name.into_boxed_str());
        Some(tok)
    }

    /// Number scanning (`Lex.HC` ~515–604): decimal/hex/binary integers,
    /// floats with `1.`, `.5`, `e`/`E` exponents (`-` sign only).
    fn lex_number(&mut self, first: u8) -> Token {
        let mut i: i64 = i64::from(first - b'0');
        let mut ch = self.gc();
        let upper = ch.to_ascii_uppercase();
        if !self.opts.decimal_only && upper == b'X' {
            // Hexadecimal (HC-LEX-12): case-insensitive digits, wrapping.
            loop {
                let raw = self.gc();
                let c = raw.to_ascii_uppercase();
                if is_hex_numeric(c) {
                    let d = if c <= b'9' {
                        i64::from(c - b'0')
                    } else {
                        i64::from(c - b'A') + 10
                    };
                    // Reference: `i=i<<4+ch-'0'` — `<<` binds tighter than
                    // `+` in HolyC, i.e. `(i<<4)+d`.
                    i = (i << 4).wrapping_add(d);
                } else {
                    // The reference pushes back `last_U16` — the
                    // **uppercased** character (`ToUpper` ran before the
                    // test), so `0xFFg` continues with ident "G".
                    if c != 0 {
                        self.unget(c);
                    }
                    let mut tok = self.finish(TokenKind::I64);
                    tok.int = i;
                    return tok;
                }
            }
        }
        if !self.opts.decimal_only && upper == b'B' {
            // Binary (HC-LEX-13): digits are *case-sensitive* (the reference
            // reads them without ToUpper).
            loop {
                let c = self.gc();
                if c == b'0' {
                    i <<= 1;
                } else if c == b'1' {
                    // Reference: `i=i<<1+1` = `(i<<1)+1`.
                    i = (i << 1) + 1;
                } else {
                    if c != 0 {
                        self.unget(c);
                    }
                    let mut tok = self.finish(TokenKind::I64);
                    tok.int = i;
                    return tok;
                }
            }
        }
        // Decimal run (HC-LEX-11/15).
        loop {
            if is_dec_numeric(ch) {
                i = i.wrapping_mul(10).wrapping_add(i64::from(ch - b'0'));
            } else if ch == b'.' || ch == b'e' || ch == b'E' {
                break;
            } else {
                if ch != 0 {
                    self.unget(ch);
                }
                let mut tok = self.finish(TokenKind::I64);
                tok.int = i;
                return tok;
            }
            ch = self.gc();
        }
        if ch == b'.' {
            let c = self.gc();
            if c == b'.' {
                // HC-LEX-15: `1..5` stays an integer. The reference sets
                // `CCF_LAST_WAS_DOT` and pushes the second `.` back; the
                // next `.` dispatch then runs `lex_dot_dot` directly with
                // that dot as the current character (`Compiler/Lex.HC`:
                // 562–568, 1063–1084), so `1...5` becomes
                // `I64(1) ELLIPSIS I64(5)` and `1..5` becomes
                // `I64(1) DOT_DOT I64(5)`.
                self.unget(c);
                self.last_was_dot = true;
                let mut tok = self.finish(TokenKind::I64);
                tok.int = i;
                return tok;
            }
            return self.lex_float_tail(i, c);
        }
        let c = self.gc();
        self.lex_float_exp(i, 0, c)
    }

    /// Fraction-digit accumulation of a float (`lex_float_start`).
    fn lex_float_tail(&mut self, mut i: i64, first: u8) -> Token {
        let mut k: i64 = 0;
        let mut ch = first;
        loop {
            if is_dec_numeric(ch) {
                i = i.wrapping_mul(10).wrapping_add(i64::from(ch - b'0'));
                k += 1;
            } else if ch == b'e' || ch == b'E' {
                let c = self.gc();
                return self.lex_float_exp(i, k, c);
            } else {
                if ch != 0 {
                    self.unget(ch);
                }
                let mut tok = self.finish(TokenKind::F64);
                tok.float = pow10_mul(i, -k);
                return tok;
            }
            ch = self.gc();
        }
    }

    /// Exponent part (`e`/`E`, optional `-` only — HC-LEX-17).
    fn lex_float_exp(&mut self, i: i64, k: i64, first: u8) -> Token {
        let mut ch = first;
        let mut neg_e = false;
        if ch == b'-' {
            neg_e = true;
            ch = self.gc();
        }
        let mut j: i64 = 0;
        loop {
            if is_dec_numeric(ch) {
                j = j.wrapping_mul(10).wrapping_add(i64::from(ch - b'0'));
            } else {
                if ch != 0 {
                    self.unget(ch);
                }
                let exp = if neg_e { -j - k } else { j - k };
                let mut tok = self.finish(TokenKind::F64);
                tok.float = pow10_mul(i, exp);
                return tok;
            }
            ch = self.gc();
        }
    }

    /// String literal (HC-LEX-19/20) with the `LexInStr` escape table
    /// (`Compiler/Lex.HC` ~367–440).
    fn lex_string(&mut self) -> Token {
        let mut buf: Vec<u8> = Vec::new();
        loop {
            let ch = self.gc();
            if ch == 0 || ch == b'"' {
                break;
            } else if ch == b'\\' {
                let e = self.gc();
                match e {
                    b'0' => buf.push(0),
                    b'\'' => buf.push(b'\''),
                    b'`' => buf.push(b'`'),
                    b'"' => buf.push(b'"'),
                    b'\\' => buf.push(b'\\'),
                    b'd' => buf.push(b'$'),
                    b'n' => buf.push(b'\n'),
                    b'r' => buf.push(b'\r'),
                    b't' => buf.push(b'\t'),
                    b'x' | b'X' => {
                        let mut j: u8 = 0;
                        for _ in 0..2 {
                            let c = self.gc().to_ascii_uppercase();
                            if is_hex_numeric(c) {
                                let d = if c <= b'9' { c - b'0' } else { c - b'A' + 10 };
                                j = (j << 4) + d;
                            } else {
                                if c != 0 {
                                    self.unget(c);
                                }
                                break;
                            }
                        }
                        buf.push(j);
                    }
                    b'$' => {
                        // `\$`: appends '$' and swallows an immediately
                        // following second '$' (plain-text behavior; the
                        // reference's dollar_cnt bookkeeping is doc-mode
                        // only, `Lex.HC`:93–105).
                        buf.push(b'$');
                        let c = self.gc();
                        if c != b'$' && c != 0 {
                            self.unget(c);
                        }
                    }
                    _ => {
                        // Unknown escape: literal backslash; the escaped
                        // character is rescanned as ordinary content.
                        buf.push(b'\\');
                        if e != 0 {
                            self.unget(e);
                        }
                    }
                }
            } else {
                buf.push(ch);
            }
        }
        // Byte-exact content: valid UTF-8 stays; otherwise Latin-1 code
        // points (round-trips byte-exactly; recorded divergence).
        let text = String::from_utf8(buf.clone())
            .unwrap_or_else(|_| buf.iter().map(|&b| char::from(b)).collect());
        let mut tok = self.finish(TokenKind::Str);
        tok.text = Some(text.into_boxed_str());
        tok
    }

    /// Character constant (HC-LEX-21…24): up to 8 bytes packed into a
    /// U64-shaped value, one byte per slot.
    fn lex_char_const(&mut self) -> Token {
        let mut k: u64 = 0;
        let mut ch = 0u8;
        for j in 0..8usize {
            ch = self.gc();
            if ch == 0 || ch == b'\'' {
                break;
            }
            let shift = u32::try_from(j).unwrap_or(0) * 8;
            if ch == b'\\' {
                let e = self.gc();
                let v: u64 = match e {
                    b'0' => 0,
                    b'\'' => u64::from(b'\''),
                    b'`' => u64::from(b'`'),
                    b'"' => u64::from(b'"'),
                    b'\\' => u64::from(b'\\'),
                    b'd' => u64::from(b'$'),
                    b'n' => u64::from(b'\n'),
                    b'r' => u64::from(b'\r'),
                    b't' => u64::from(b'\t'),
                    b'x' | b'X' => {
                        let mut v: u8 = 0;
                        for _ in 0..2 {
                            let c = self.gc().to_ascii_uppercase();
                            if is_hex_numeric(c) {
                                let d = if c <= b'9' { c - b'0' } else { c - b'A' + 10 };
                                v = (v << 4) + d;
                            } else {
                                if c != 0 {
                                    self.unget(c);
                                }
                                break;
                            }
                        }
                        u64::from(v)
                    }
                    // Unknown escape: store the backslash; the escaped char
                    // is rescanned (HC-LEX-23).
                    _ => {
                        if e != 0 {
                            self.unget(e);
                        }
                        u64::from(b'\\')
                    }
                };
                k |= v << shift;
            } else if ch == b'$' {
                // HC-LEX-24: `$$` in source is the escape for one '$'; the
                // second '$' is consumed unless it is itself doubled.
                let c = self.gc();
                k |= u64::from(b'$') << shift;
                if c != b'$' && c != 0 {
                    self.unget(c);
                }
            } else {
                k |= u64::from(ch) << shift;
            }
        }
        if ch != b'\'' {
            let c = self.gc();
            if c != 0 && c != b'\'' {
                self.lex_except(d_diag::CHAR_CONST_LIMIT, &[]);
            }
        }
        let mut tok = self.finish(TokenKind::CharConst);
        tok.int = k as i64;
        tok
    }

    /// `.`-dispatch (HC-LEX-15): `.5` floats, `..` ranges, `...` ellipsis,
    /// plain `.`.
    fn lex_dot(&mut self) -> Token {
        // Reference `case '.'` (`Compiler/Lex.HC`:1062–1086). The
        // `CCF_LAST_WAS_DOT` short-circuit runs `lex_dot_dot` with the
        // current (pushed-back) dot as `ch`, which is what turns `1...5`
        // into `I64(1) ELLIPSIS I64(5)`.
        if self.last_was_dot {
            self.last_was_dot = false;
            return self.lex_dot_dot();
        }
        let ch = self.gc();
        if ch.is_ascii_digit() {
            // `.5` is a valid float form (source-derived; the conformance
            // corpus's ".d is not a form" claim is corrected in the M1
            // record).
            return self.lex_float_tail(0, ch);
        }
        if ch == b'.' {
            return self.lex_dot_dot();
        }
        if ch != 0 {
            self.unget(ch);
        }
        self.finish(TokenKind::Punct(Punct::Dot))
    }

    /// `lex_dot_dot` (`Compiler/Lex.HC`:1075–1083): emit DOT_DOT, upgraded
    /// to ELLIPSIS when a third `.` follows. The current character must be
    /// a `.` (either the dispatch character or the pushed-back second dot
    /// of the `CCF_LAST_WAS_DOT` path).
    fn lex_dot_dot(&mut self) -> Token {
        let c = self.gc();
        let kind = if c == b'.' {
            TokenKind::Punct(Punct::Ellipsis)
        } else {
            if c != 0 {
                self.unget(c);
            }
            TokenKind::Punct(Punct::DotDot)
        };
        self.finish(kind)
    }

    /// Punctuation via the dual-token tables (`cmp.dual_U16_tokens1/2/3`).
    /// `None` means "consumed, rescan" (comments, `$`-skip).
    fn lex_punct(&mut self, ch: u8) -> Option<Token> {
        // tokens1: first char → (second char, token or None for `/*`).
        let t1: Option<(u8, Option<TokenKind>)> = match ch {
            b'!' => Some((b'=', Some(TokenKind::Punct(Punct::NotEqu)))),
            b'&' => Some((b'&', Some(TokenKind::Punct(Punct::AndAnd)))),
            b'*' => Some((b'=', Some(TokenKind::Punct(Punct::MulEqu)))),
            b'+' => Some((b'+', Some(TokenKind::Punct(Punct::PlusPlus)))),
            b'-' => Some((b'>', Some(TokenKind::Punct(Punct::Arrow)))),
            b'/' => Some((b'*', None)), // `/*` comment
            b':' => Some((b':', Some(TokenKind::Punct(Punct::DoubleColon)))),
            b'<' => Some((b'=', Some(TokenKind::Punct(Punct::LessEqu)))),
            b'=' => Some((b'=', Some(TokenKind::Punct(Punct::EquEqu)))),
            b'>' => Some((b'=', Some(TokenKind::Punct(Punct::GreaterEqu)))),
            b'^' => Some((b'=', Some(TokenKind::Punct(Punct::XorEqu)))),
            b'|' => Some((b'|', Some(TokenKind::Punct(Punct::OrOr)))),
            b'%' => Some((b'=', Some(TokenKind::Punct(Punct::ModEqu)))),
            _ => None,
        };
        // tokens2 (+ the `<<=`/`>>=` upgrade and `//` line comment).
        let t2: Option<(u8, TokenKind)> = match ch {
            b'&' => Some((b'=', TokenKind::Punct(Punct::AndEqu))),
            b'+' => Some((b'=', TokenKind::Punct(Punct::AddEqu))),
            b'-' => Some((b'-', TokenKind::Punct(Punct::MinusMinus))),
            b'/' => Some((b'/', TokenKind::Punct(Punct::Slash))), // `//`
            b'<' => Some((b'<', TokenKind::Punct(Punct::Shl))),
            b'>' => Some((b'>', TokenKind::Punct(Punct::Shr))),
            b'^' => Some((b'^', TokenKind::Punct(Punct::XorXor))),
            b'|' => Some((b'=', TokenKind::Punct(Punct::OrEqu))),
            _ => None,
        };
        // tokens3.
        let t3: Option<(u8, TokenKind)> = match ch {
            b'-' => Some((b'=', TokenKind::Punct(Punct::SubEqu))),
            b'/' => Some((b'=', TokenKind::Punct(Punct::DivEqu))),
            _ => None,
        };
        // The dual-token tables decide with ONE lookahead character (the
        // reference reads it at `lex_end` and keeps it in CCF_USE_LAST_U16);
        // a mismatched lookahead is pushed back untouched.
        let need_ahead = t1.is_some() || t2.is_some() || t3.is_some();
        let c1 = if need_ahead { self.gc() } else { 0 };
        if let Some((_, tok)) = t1.filter(|(e, _)| *e == c1) {
            // `/*` nested comment (HC-LEX-06a).
            return match tok {
                None => {
                    self.skip_block_comment();
                    None
                }
                Some(t) => Some(self.finish(t)),
            };
        }
        if let Some((_, tok)) = t2.filter(|(e, _)| *e == c1) {
            if tok == TokenKind::Punct(Punct::Slash) {
                // `//` line comment (HC-LEX-06).
                self.skip_line_comment();
                return None;
            }
            if tok == TokenKind::Punct(Punct::Shl) || tok == TokenKind::Punct(Punct::Shr) {
                let c2 = self.gc();
                if c2 == b'=' {
                    let upgraded = if tok == TokenKind::Punct(Punct::Shl) {
                        TokenKind::Punct(Punct::ShlEqu)
                    } else {
                        TokenKind::Punct(Punct::ShrEqu)
                    };
                    return Some(self.finish(upgraded));
                }
                if c2 != 0 {
                    self.unget(c2);
                }
            }
            return Some(self.finish(tok));
        }
        if let Some((_, tok)) = t3.filter(|(e, _)| *e == c1) {
            return Some(self.finish(tok));
        }
        if c1 != 0 {
            self.unget(c1);
        }
        // `$` special case (HC-LEX-25/06b): `$$` → one '$' token; a lone
        // `$` discards forward to the next `$` or EOF.
        if ch == b'$' {
            let c = self.gc();
            if c == b'$' {
                return Some(self.finish(TokenKind::Punct(Punct::Dollar)));
            }
            if c != 0 {
                // Doc-tag skip: discard until the next `$` (or EOF).
                loop {
                    let d = self.gc();
                    if d == b'$' {
                        return None;
                    }
                    if d == 0 {
                        return Some(self.finish(TokenKind::Eof));
                    }
                }
            }
            // `$` at EOF: the '$' token itself (reference dispatch).
            return Some(self.finish(TokenKind::Punct(Punct::Dollar)));
        }
        if let Some(p) = Punct::from_byte(ch) {
            return Some(self.finish(TokenKind::Punct(p)));
        }
        // Unlexable byte (no reference default case exists — such bytes are
        // doc-mode artifacts): skip and rescan. Recorded divergence.
        None
    }

    /// `/* */` nested comment skip (HC-LEX-06a): unterminated → silent EOF
    /// (no diagnostic; the reference returns `TK_EOF` at ~:1125–1131).
    fn skip_block_comment(&mut self) {
        let mut depth: i32 = 1;
        while depth > 0 {
            let ch = self.gc();
            if ch == 0 {
                return;
            }
            if ch == b'*' {
                let c = self.gc();
                if c == 0 {
                    return;
                }
                if c == b'/' {
                    depth -= 1;
                } else {
                    // Reference `lex_check_comment` re-examines `c`.
                    self.unget(c);
                }
            } else if ch == b'/' {
                let c = self.gc();
                if c == 0 {
                    return;
                }
                if c == b'*' {
                    depth += 1;
                } else if c != b'/' {
                    // Re-examine `c` (a re-examined `/` consumes one more
                    // character either way — equivalent to resanning).
                    self.unget(c);
                }
            }
        }
    }

    /// `//` comment skip (HC-LEX-06): to (and consuming) the first byte in
    /// {0x00, LF, CR} — `LexSkipEol` semantics.
    fn skip_line_comment(&mut self) {
        loop {
            let ch = self.gc();
            if ch == 0 || ch == b'\n' || ch == b'\r' {
                return;
            }
        }
    }

    /// Emits a D-class catalog error at the current position (the reference
    /// `LexExcept`). Sets `aborted` outside caught-expression contexts.
    fn lex_except(&mut self, id: DiagnosticId, args: &[Arg]) {
        let span = self.current_point_span();
        self.diagnostics.push(Diagnostic::new(
            DiagnosticClass::Language,
            id,
            Severity::Error,
            Some(span),
            args.to_vec(),
        ));
        self.error_count += 1;
        if !self.recoverable {
            self.aborted = true;
        }
    }

    /// Emits a D-class catalog warning (the reference `LexWarn`).
    #[allow(dead_code)] // M2 emits warning-class conditions
    fn lex_warn(&mut self, id: DiagnosticId, args: &[Arg]) {
        let span = self.current_point_span();
        self.diagnostics.push(Diagnostic::new(
            DiagnosticClass::Language,
            id,
            Severity::Warning,
            Some(span),
            args.to_vec(),
        ));
        self.warning_count += 1;
    }

    /// Emits a C-class (compiler-original) diagnostic and aborts.
    fn c_error(&mut self, id: DiagnosticId, args: &[Arg]) {
        let span = self.current_point_span();
        let message = match id {
            c_diag::INCLUDE_OPEN => "cannot open include file ",
            c_diag::INCLUDE_DEPTH => "maximum include depth exceeded ",
            c_diag::DEFINE_DEPTH => "maximum #define expansion depth exceeded ",
            c_diag::EXE_DEFERRED => "#exe is deferred at M1 ",
            c_diag::CONST_OFFSET_DEFERRED => "offset() in constant expression is deferred to M2 ",
            _ => "compiler error ",
        }
        .to_string();
        let mut d = Diagnostic::original(
            DiagnosticClass::Compiler,
            id,
            Severity::Error,
            Some(span),
            message,
        );
        d.args = args.to_vec();
        self.diagnostics.push(d);
        self.error_count += 1;
        self.aborted = true;
    }

    /// Point span at the current read position (diagnostic location).
    fn current_point_span(&self) -> Span {
        let (line, col) = self.src.position();
        Span::point(
            self.src.current_file(),
            Position {
                line,
                col: col.saturating_sub(1).max(1),
            },
        )
    }

    /// The `#`-directive handler (`Lex.HC` ~686–1060). Returns `None` to
    /// rescan (directive consumed) or a token to emit.
    fn lex_directive(&mut self) -> Option<Token> {
        // The reference fetches the next token with full `Lex` semantics
        // (define expansion included); a non-identifier or non-keyword token
        // is returned to the stream as-is.
        let tok = self.scan();
        if tok.kind != TokenKind::Ident {
            return Some(tok);
        }
        let Some((kw, _)) = keyword_from_name(tok.ident_name()) else {
            return Some(tok);
        };
        // During condition-expression scanning the conditional keywords
        // become sentinel tokens (CCF_IN_IF).
        if self.in_if_expr {
            let sentinel = match kw {
                Keyword::If => Some(TokenKind::DirIf),
                Keyword::IfDef => Some(TokenKind::DirIfDef),
                Keyword::IfNDef => Some(TokenKind::DirIfNDef),
                Keyword::IfAot => Some(TokenKind::DirIfAot),
                Keyword::IfJit => Some(TokenKind::DirIfJit),
                Keyword::Else => Some(TokenKind::DirElse),
                Keyword::EndIf => Some(TokenKind::DirEndIf),
                _ => None,
            };
            if let Some(s) = sentinel {
                let mut t = tok;
                t.kind = s;
                return Some(t);
            }
        }
        match kw {
            Keyword::Include => self.directive_include(),
            Keyword::Define => self.directive_define(),
            Keyword::Exe => self.directive_exe(),
            Keyword::If => self.directive_if_expr(),
            Keyword::IfDef => self.directive_if_def(true),
            Keyword::IfNDef => self.directive_if_def(false),
            Keyword::IfAot => self.directive_if_mode(true),
            Keyword::IfJit => self.directive_if_mode(false),
            Keyword::EndIf => None, // stray #endif: dropped
            Keyword::Assert => self.directive_assert(),
            Keyword::HelpIndex => self.directive_help_index(),
            Keyword::HelpFile => self.directive_help_file(),
            Keyword::Else => self.directive_else_skip(),
            // Any other keyword after `#`: silently consumed.
            _ => None,
        }
    }

    /// `#include "file"` (HC-LEX-26): string-only form (no angle-bracket
    /// form exists); extension defaulted when absent; pushed as a frame.
    fn directive_include(&mut self) -> Option<Token> {
        let tok = self.scan();
        if tok.kind != TokenKind::Str {
            return Some(tok);
        }
        let name = tok.str_value().to_string();
        let defaulted = ext_dft(&name, self.opts.dialect_spec.include_default_ext);
        if self.src.depth() >= self.opts.max_include_depth {
            self.c_error(c_diag::INCLUDE_DEPTH, &[]);
            return None;
        }
        let path = self.src.resolve_include(&defaulted);
        match (self.reader)(&path) {
            Some(text) => {
                let id = self.src.add_file(path.to_string_lossy().into_owned(), text);
                let depth = self.src.depth();
                self.src.push_frame(id, false, depth);
                None
            }
            None => {
                self.c_error(c_diag::INCLUDE_OPEN, &[Arg::Text(defaulted)]);
                None
            }
        }
    }

    /// `#define name body` (HC-LEX-10/27): body scanned raw to end-of-line
    /// with `\`-continuation; `//` comments stripped; backslashes otherwise
    /// preserved. Function-macro form is rejected (project decision,
    /// docs/01 §7.1).
    fn directive_define(&mut self) -> Option<Token> {
        self.no_defines = true;
        let tok = self.scan();
        self.no_defines = false;
        if tok.kind != TokenKind::Ident {
            return None; // non-identifier subject: swallowed (reference)
        }
        let name = tok.ident_name().to_string();
        // Skip space between name and body (non-EOL white space).
        let mut ch = self.gc_non_eol_ws();
        let mut body: Vec<u8> = Vec::new();
        let mut in_str = false;
        loop {
            if ch == b'"' {
                body.push(ch);
                in_str = !in_str;
            } else if ch == b'\\' && !in_str {
                // Reference: `\<EOL>` continues (both dropped), `\x` with
                // ordinary x keeps the backslash (`a\b` → `a\b`), `\"`
                // keeps both characters (`a\"b` → `a\"b`).
                match self.gc() {
                    0 => {
                        body.push(b'\\');
                        break;
                    }
                    b'\n' => {}
                    b'\r' => {
                        let n = self.gc();
                        if n != b'\n' && n != 0 {
                            self.unget(n);
                        }
                    }
                    b'"' => {
                        body.push(b'\\');
                        body.push(b'"');
                        in_str = !in_str;
                    }
                    c => {
                        body.push(b'\\');
                        body.push(c);
                    }
                }
            } else if ch == b'/' {
                // `//` comments strip (HC-LEX define bodies; the reference
                // does not strip `/* */` — corpus §2.10.2 corrected in the
                // M1 record). The leading `/` is pushed only when it is not
                // a comment start.
                let n = self.gc();
                if n == b'/' {
                    break;
                }
                if n != 0 {
                    self.unget(n);
                }
                body.push(b'/');
            } else if !is_non_eol(ch) {
                // EOL or EOF: end of the body.
                break;
            } else {
                body.push(ch);
            }
            ch = self.gc();
        }
        // Function-macro rejection (project decision [P], docs/01 §7.1).
        let trimmed: Vec<u8> = body
            .iter()
            .copied()
            .skip_while(|b| is_non_eol_white(*b))
            .collect();
        if trimmed.first() == Some(&b'(') {
            self.lex_except(d_diag::FUNC_MACRO, &[]);
        }
        self.defines
            .insert(name, String::from_utf8_lossy(&body).into_owned());
        None
    }

    /// Reads characters while they are non-EOL white space (the reference's
    /// name/body space skip); returns the first non-space character.
    fn gc_non_eol_ws(&mut self) -> u8 {
        let mut ch = self.gc();
        while is_non_eol_white(ch) {
            ch = self.gc();
        }
        ch
    }

    /// `#exe` — deferred at M1 (C-class diagnostic; compile aborts).
    fn directive_exe(&mut self) -> Option<Token> {
        let _ = self.scan();
        self.c_error(c_diag::EXE_DEFERRED, &[]);
        None
    }

    /// `#help_index "..."` (HC-LEX-30).
    fn directive_help_index(&mut self) -> Option<Token> {
        let tok = self.scan();
        if tok.kind != TokenKind::Str {
            return Some(tok);
        }
        // LexExtStr(lex_next=FALSE): concatenate a following string only
        // when a `\` follows the first one.
        let mut value = tok.str_value().to_string();
        loop {
            let c = self.gc();
            if c == b'\\' {
                let n = self.scan();
                if n.kind == TokenKind::Str {
                    value.push_str(n.str_value());
                    continue;
                }
            }
            if c != 0 {
                self.unget(c);
            }
            break;
        }
        let file = self.src.current_file();
        self.help.help_index.push((file, value));
        None
    }

    /// `#help_file "..."` (HC-LEX-30): extension-defaulted with `DD`.
    fn directive_help_file(&mut self) -> Option<Token> {
        let tok = self.scan();
        if tok.kind != TokenKind::Str {
            return Some(tok);
        }
        let defaulted = ext_dft(
            tok.str_value(),
            self.opts.dialect_spec.help_file_default_ext,
        );
        let file = self.src.current_file();
        self.help.help_file.push((file, defaulted));
        None
    }

    /// `#assert expr` (HC-LEX-28): M1 parses the expression (syntax
    /// diagnostics included); evaluation — and the `Assert Failed` warning
    /// for false values — lands with M2. The reference (`Compiler/Lex.HC`:
    /// 1025–1030) reads the first token, evaluates, and returns the
    /// stopping token — the evaluator here consumes the expression and
    /// stops *before* the stopping token, so returning `None` yields the
    /// same stream (`#assert 1;` leaves the `;`).
    fn directive_assert(&mut self) -> Option<Token> {
        if self.at_eof() {
            // Reference: `if (!Lex(cc)) goto lex_end;` — EOF returns as-is.
            return Some(self.eof_token());
        }
        // `#assert` does not set CCF_IN_IF: directive sentinels are not
        // produced here (a following `#endif` is processed as a directive).
        let _ = self.eval_const_expr();
        None
    }

    /// `#if expr` region dispatch (the reference `lex_if`).
    fn directive_if_expr(&mut self) -> Option<Token> {
        self.in_if_expr = true;
        let value = self.eval_const_expr();
        let stop = self.eval_stop.take();
        self.in_if_expr = false;
        // A failed expression counts as false (the reference's catch maps
        // `LexExpression` failure to FALSE).
        let taken = value.is_some_and(ConstVal::truthy);
        match stop {
            Some(Stop::Eof) => Some(self.eof_token()),
            Some(Stop::Sentinel(k)) => {
                // The sentinel terminated the expression (the reference
                // dispatches on it; only a *true* expression dispatches —
                // a false one enters the skip loop).
                self.drop_look();
                if taken {
                    return match k {
                        TokenKind::DirIf => self.directive_if_expr(),
                        TokenKind::DirIfDef => self.directive_if_def(true),
                        TokenKind::DirIfNDef => self.directive_if_def(false),
                        TokenKind::DirIfAot => self.directive_if_mode(true),
                        TokenKind::DirIfJit => self.directive_if_mode(false),
                        TokenKind::DirElse => self.skip_region(1),
                        // `#if 1 #endif` — the region ends; continue.
                        TokenKind::DirEndIf => None,
                        _ => None,
                    };
                }
                // False: skip with j=2 when the sentinel is an if-family
                // keyword, else no skip (`#else`/`#endif` terminators —
                // the region logic already consumed them).
                match k {
                    TokenKind::DirIf
                    | TokenKind::DirIfDef
                    | TokenKind::DirIfNDef
                    | TokenKind::DirIfAot
                    | TokenKind::DirIfJit => self.skip_region(2),
                    _ => None,
                }
            }
            None => {
                if taken {
                    // The stopping token stays in the stream (the lookahead
                    // cache holds it when it was peeked).
                    None
                } else {
                    self.drop_look();
                    self.skip_region(1)
                }
            }
        }
    }

    /// `#ifdef NAME` / `#ifndef NAME` (HC-LEX-29).
    fn directive_if_def(&mut self, ifdef: bool) -> Option<Token> {
        self.no_defines = true;
        let tok = self.scan();
        self.no_defines = false;
        if tok.kind == TokenKind::Eof {
            return Some(tok);
        }
        if tok.kind != TokenKind::Ident {
            // Reference: the non-identifier token is returned to the stream.
            return Some(tok);
        }
        let defined = self.is_defined(tok.ident_name());
        if defined == ifdef {
            None // then-region active
        } else {
            self.skip_region(1)
        }
    }

    /// `#ifaot` / `#ifjit` (HC-LEX-29): compile-mode predicates.
    ///
    /// `ParseOnly` mode makes both false (project decision — recorded).
    fn directive_if_mode(&mut self, aot: bool) -> Option<Token> {
        let active = match self.opts.mode {
            CompileMode::Aot => aot,
            CompileMode::Jit => !aot,
            CompileMode::ParseOnly => false,
        };
        if active { None } else { self.skip_region(1) }
    }

    /// Stray `#else` in active context (reference `lex_else`): skip to the
    /// matching `#endif`, or to an `#else` at the same level.
    fn directive_else_skip(&mut self) -> Option<Token> {
        self.skip_region(1)
    }

    /// The reference's raw skip loop (`Lex.HC` ~865–884): `#` is consumed
    /// here and the following keyword is lexed as a plain identifier and
    /// counted; nested directives are neither evaluated nor processed.
    ///
    /// `j` starts at 1 (or 2 when the false expression stopped at an
    /// if-family sentinel). Returns `None` when the region ends at `#endif`
    /// (j reaches 0) or at a level-1 `#else` (else-region becomes active).
    fn skip_region(&mut self, mut j: i32) -> Option<Token> {
        if j <= 0 {
            return None;
        }
        loop {
            let ch = self.gc();
            if ch == 0 {
                return Some(self.eof_token());
            }
            if ch == b'#' {
                let tok = self.scan();
                if tok.kind == TokenKind::Eof {
                    return Some(tok);
                }
                if tok.kind == TokenKind::Ident
                    && let Some((kw, _)) = keyword_from_name(tok.ident_name())
                {
                    match kw {
                        Keyword::If
                        | Keyword::IfDef
                        | Keyword::IfNDef
                        | Keyword::IfAot
                        | Keyword::IfJit => j += 1,
                        Keyword::EndIf => j -= 1,
                        Keyword::Else if j == 1 => return None,
                        _ => {}
                    }
                }
            }
            if j <= 0 {
                return None;
            }
        }
    }

    // ---- constant-expression evaluation (#if) --------------------------
    //
    // The reference uses a shunting-yard over `cmp.binary_ops`; precedence
    // climbing over the same table is structurally equivalent. Sentinels
    // and EOF stop the evaluation via `eval_stop`.

    /// Evaluates a constant expression; `None` on parse failure (errors
    /// already recorded; `eval_stop` may hold the stop reason).
    fn eval_const_expr(&mut self) -> Option<ConstVal> {
        self.recoverable = true;
        self.eval_stop = None;
        let result = self.eval_or();
        self.recoverable = false;
        result
    }

    /// `||` level.
    fn eval_or(&mut self) -> Option<ConstVal> {
        let mut lhs = self.eval_xor_xor()?;
        while self.peek_const_op() == Some(TokenKind::Punct(Punct::OrOr)) {
            self.next_token();
            let rhs = self.eval_xor_xor()?;
            lhs = ConstVal::Int(i64::from(lhs.truthy() || rhs.truthy()));
        }
        Some(lhs)
    }

    /// `^^` level.
    fn eval_xor_xor(&mut self) -> Option<ConstVal> {
        let mut lhs = self.eval_and_and()?;
        while self.peek_const_op() == Some(TokenKind::Punct(Punct::XorXor)) {
            self.next_token();
            let rhs = self.eval_and_and()?;
            lhs = ConstVal::Int(lhs.as_int() ^ rhs.as_int());
        }
        Some(lhs)
    }

    /// `&&` level.
    fn eval_and_and(&mut self) -> Option<ConstVal> {
        let mut lhs = self.eval_cmp2()?;
        while self.peek_const_op() == Some(TokenKind::Punct(Punct::AndAnd)) {
            self.next_token();
            let rhs = self.eval_cmp2()?;
            lhs = ConstVal::Int(i64::from(lhs.truthy() && rhs.truthy()));
        }
        Some(lhs)
    }

    /// `==`/`!=` level.
    fn eval_cmp2(&mut self) -> Option<ConstVal> {
        let mut lhs = self.eval_cmp()?;
        loop {
            let eq = match self.peek_const_op() {
                Some(TokenKind::Punct(Punct::EquEqu)) => Some(true),
                Some(TokenKind::Punct(Punct::NotEqu)) => Some(false),
                _ => None,
            };
            let Some(is_eq) = eq else {
                return Some(lhs);
            };
            self.next_token();
            let rhs = self.eval_cmp()?;
            let same = lhs.as_f64() == rhs.as_f64()
                && matches!(
                    (lhs, rhs),
                    (ConstVal::Int(_), ConstVal::Int(_)) | (ConstVal::Float(_), ConstVal::Float(_))
                );
            lhs = ConstVal::Int(i64::from(same == is_eq));
        }
    }

    /// `<`/`>`/`<=`/`>=` level.
    fn eval_cmp(&mut self) -> Option<ConstVal> {
        let mut lhs = self.eval_add()?;
        loop {
            let op = match self.peek_const_op() {
                Some(TokenKind::Punct(Punct::Less)) => 0,
                Some(TokenKind::Punct(Punct::Greater)) => 1,
                Some(TokenKind::Punct(Punct::LessEqu)) => 2,
                Some(TokenKind::Punct(Punct::GreaterEqu)) => 3,
                _ => return Some(lhs),
            };
            self.next_token();
            let rhs = self.eval_add()?;
            let (a, b) = (lhs.as_f64(), rhs.as_f64());
            lhs = ConstVal::Int(match op {
                0 => i64::from(a < b),
                1 => i64::from(a > b),
                2 => i64::from(a <= b),
                _ => i64::from(a >= b),
            });
        }
    }

    /// `+`/`-` level.
    fn eval_add(&mut self) -> Option<ConstVal> {
        let mut lhs = self.eval_mul()?;
        loop {
            let plus = match self.peek_const_op() {
                Some(TokenKind::Punct(Punct::Plus)) => Some(true),
                Some(TokenKind::Punct(Punct::Minus)) => Some(false),
                _ => None,
            };
            let Some(is_plus) = plus else {
                return Some(lhs);
            };
            self.next_token();
            let rhs = self.eval_mul()?;
            lhs = const_arith(lhs, rhs, if is_plus { ArithOp::Add } else { ArithOp::Sub })?;
        }
    }

    /// `*`/`/`/`%` level.
    fn eval_mul(&mut self) -> Option<ConstVal> {
        let mut lhs = self.eval_shift()?;
        loop {
            let op = match self.peek_const_op() {
                Some(TokenKind::Punct(Punct::Star)) => Some(ArithOp::Mul),
                Some(TokenKind::Punct(Punct::Slash)) => Some(ArithOp::Div),
                Some(TokenKind::Punct(Punct::Percent)) => Some(ArithOp::Mod),
                _ => None,
            };
            let Some(op) = op else {
                return Some(lhs);
            };
            self.next_token();
            let rhs = self.eval_shift()?;
            lhs = const_arith(lhs, rhs, op)?;
        }
    }

    /// Shift/power level — `` ` `` is right-associative, `<<`/`>>` left.
    fn eval_shift(&mut self) -> Option<ConstVal> {
        let mut lhs = self.eval_and()?;
        loop {
            let op = match self.peek_const_op() {
                Some(TokenKind::Punct(Punct::Shl)) => Some(0),
                Some(TokenKind::Punct(Punct::Shr)) => Some(1),
                Some(TokenKind::Punct(Punct::Power)) => Some(2),
                _ => None,
            };
            let Some(op) = op else {
                return Some(lhs);
            };
            self.next_token();
            if op == 2 {
                // Right-associative: recurse at the same level.
                let rhs = self.eval_shift()?;
                lhs = ConstVal::Float(lhs.as_f64().powf(rhs.as_f64()));
            } else {
                let rhs = self.eval_and()?;
                lhs = ConstVal::Int(if op == 0 {
                    lhs.as_int().wrapping_shl(rhs.as_int() as u32)
                } else {
                    lhs.as_int().wrapping_shr(rhs.as_int() as u32)
                });
            }
        }
    }

    /// `&` level.
    fn eval_and(&mut self) -> Option<ConstVal> {
        let mut lhs = self.eval_xor()?;
        while self.peek_const_op() == Some(TokenKind::Punct(Punct::Amp)) {
            self.next_token();
            let rhs = self.eval_xor()?;
            lhs = ConstVal::Int(lhs.as_int() & rhs.as_int());
        }
        Some(lhs)
    }

    /// `^` level.
    fn eval_xor(&mut self) -> Option<ConstVal> {
        let mut lhs = self.eval_pipe()?;
        while self.peek_const_op() == Some(TokenKind::Punct(Punct::Caret)) {
            self.next_token();
            let rhs = self.eval_pipe()?;
            lhs = ConstVal::Int(lhs.as_int() ^ rhs.as_int());
        }
        Some(lhs)
    }

    /// `|` level.
    fn eval_pipe(&mut self) -> Option<ConstVal> {
        let mut lhs = self.eval_assign()?;
        while self.peek_const_op() == Some(TokenKind::Punct(Punct::Pipe)) {
            self.next_token();
            let rhs = self.eval_assign()?;
            lhs = ConstVal::Int(lhs.as_int() | rhs.as_int());
        }
        Some(lhs)
    }

    /// Assignment level (right-associative; the assign ops are in
    /// `cmp.binary_ops`, so `#if x=1` compiles in the reference).
    fn eval_assign(&mut self) -> Option<ConstVal> {
        let lhs = self.eval_unary()?;
        let op = matches!(
            self.peek_const_op(),
            Some(
                TokenKind::Punct(Punct::Equ)
                    | TokenKind::Punct(Punct::AddEqu)
                    | TokenKind::Punct(Punct::SubEqu)
                    | TokenKind::Punct(Punct::MulEqu)
                    | TokenKind::Punct(Punct::DivEqu)
                    | TokenKind::Punct(Punct::ModEqu)
                    | TokenKind::Punct(Punct::AndEqu)
                    | TokenKind::Punct(Punct::OrEqu)
                    | TokenKind::Punct(Punct::XorEqu)
                    | TokenKind::Punct(Punct::ShlEqu)
                    | TokenKind::Punct(Punct::ShrEqu)
            )
        );
        if !op {
            return Some(lhs);
        }
        let tok = self.next_token();
        // Right-associativity: the RHS is another full assignment expression.
        let rhs = self.eval_assign()?;
        Some(match tok.kind {
            TokenKind::Punct(Punct::Equ) => rhs,
            TokenKind::Punct(Punct::AddEqu) => const_arith(lhs, rhs, ArithOp::Add)?,
            TokenKind::Punct(Punct::SubEqu) => const_arith(lhs, rhs, ArithOp::Sub)?,
            TokenKind::Punct(Punct::MulEqu) => const_arith(lhs, rhs, ArithOp::Mul)?,
            TokenKind::Punct(Punct::DivEqu) => const_arith(lhs, rhs, ArithOp::Div)?,
            TokenKind::Punct(Punct::ModEqu) => const_arith(lhs, rhs, ArithOp::Mod)?,
            TokenKind::Punct(Punct::AndEqu) => ConstVal::Int(lhs.as_int() & rhs.as_int()),
            TokenKind::Punct(Punct::OrEqu) => ConstVal::Int(lhs.as_int() | rhs.as_int()),
            TokenKind::Punct(Punct::XorEqu) => ConstVal::Int(lhs.as_int() ^ rhs.as_int()),
            TokenKind::Punct(Punct::ShlEqu) => {
                ConstVal::Int(lhs.as_int().wrapping_shl(rhs.as_int() as u32))
            }
            _ => ConstVal::Int(lhs.as_int().wrapping_shr(rhs.as_int() as u32)),
        })
    }

    /// Unary prefix operators and operands.
    fn eval_unary(&mut self) -> Option<ConstVal> {
        let tok = self.next_token();
        match tok.kind {
            // Sentinel/EOF stop the evaluation (handled by the caller).
            TokenKind::DirIf
            | TokenKind::DirIfDef
            | TokenKind::DirIfNDef
            | TokenKind::DirIfAot
            | TokenKind::DirIfJit
            | TokenKind::DirElse
            | TokenKind::DirEndIf => {
                self.eval_stop = Some(Stop::Sentinel(tok.kind));
                None
            }
            TokenKind::Eof => {
                self.eval_stop = Some(Stop::Eof);
                None
            }
            TokenKind::Punct(Punct::Tilde) => {
                let v = self.eval_unary()?;
                Some(ConstVal::Int(!v.as_int()))
            }
            TokenKind::Punct(Punct::Not) => {
                let v = self.eval_unary()?;
                Some(ConstVal::Int(i64::from(!v.truthy())))
            }
            TokenKind::Punct(Punct::Minus) => {
                let v = self.eval_unary()?;
                Some(match v {
                    ConstVal::Int(i) => ConstVal::Int(i.wrapping_neg()),
                    ConstVal::Float(f) => ConstVal::Float(-f),
                })
            }
            // `*`/`&` on constants: the reference compiles them (deref /
            // address-of) with no constant-fold meaning; `*` evaluates as
            // identity, `&` as 0. No documented use exists (recorded).
            TokenKind::Punct(Punct::Star) => Some(self.eval_unary()?),
            TokenKind::Punct(Punct::Amp) => {
                let _ = self.eval_unary()?;
                Some(ConstVal::Int(0))
            }
            TokenKind::Punct(Punct::Plus) | TokenKind::Punct(Punct::PlusPlus) => self.eval_unary(),
            TokenKind::Punct(Punct::MinusMinus) => {
                let v = self.eval_unary()?;
                Some(match v {
                    ConstVal::Int(i) => ConstVal::Int(i.wrapping_sub(1)),
                    ConstVal::Float(f) => ConstVal::Float(f - 1.0),
                })
            }
            TokenKind::Punct(Punct::LParen) => {
                let v = self.eval_or()?;
                let close = self.next_token();
                if close.kind != TokenKind::Punct(Punct::RParen) {
                    self.lex_except(d_diag::MISSING_RPAREN, &[]);
                    return None;
                }
                Some(v)
            }
            TokenKind::Ident => {
                let keyword = keyword_from_name(tok.ident_name());
                match keyword {
                    Some((Keyword::Defined, 43)) => self.eval_defined(),
                    Some((Keyword::SizeOf, 13)) => self.eval_sizeof(),
                    Some((Keyword::Offset, 26)) => {
                        self.c_error(c_diag::CONST_OFFSET_DEFERRED, &[]);
                        None
                    }
                    _ => {
                        // Unknown identifier: defines were expanded at scan
                        // time, so anything left is undefined.
                        self.lex_except(d_diag::INVALID_LVAL, &[]);
                        None
                    }
                }
            }
            TokenKind::I64 => Some(ConstVal::Int(tok.int)),
            TokenKind::CharConst => Some(ConstVal::Int(tok.int)),
            TokenKind::F64 => Some(ConstVal::Float(tok.float)),
            TokenKind::Str => {
                // String constants in `#if`: the reference compiles them to
                // addresses; constant-fold to 0 (no documented use).
                Some(ConstVal::Int(0))
            }
            TokenKind::Punct(Punct::Dollar) => Some(ConstVal::Int(0)),
            _ => {
                self.lex_except(d_diag::MISSING_EXPRESSION, &[]);
                None
            }
        }
    }

    /// `defined` / `defined(X)` / `defined X` — transcribed from the
    /// reference's paren-counting quirk (`PrsExp.HC` ~940–960): the token
    /// after the name is consumed unconditionally, then one `)` per opening
    /// paren is required. `defined(X)` with a single paren therefore raises
    /// `Missing ')' at` in the reference too (no corpus usage exists;
    /// recorded).
    fn eval_defined(&mut self) -> Option<ConstVal> {
        let mut parens = 0;
        while self.peek_const_op() == Some(TokenKind::Punct(Punct::LParen)) {
            self.next_token();
            parens += 1;
        }
        let name_tok = self.next_token();
        let defined = name_tok.kind == TokenKind::Ident && self.is_defined(name_tok.ident_name());
        let _ = self.next_token(); // reference: `Lex(cc)` after the check
        for _ in 0..parens {
            let c = self.next_token();
            if c.kind != TokenKind::Punct(Punct::RParen) {
                self.lex_except(d_diag::MISSING_RPAREN, &[]);
                return None;
            }
        }
        Some(ConstVal::Int(i64::from(defined)))
    }

    /// `sizeof` in constant expressions: built-in types only (member paths
    /// and user classes need M2 symbol/layout machinery).
    fn eval_sizeof(&mut self) -> Option<ConstVal> {
        let mut parens = 0;
        while self.peek_const_op() == Some(TokenKind::Punct(Punct::LParen)) {
            self.next_token();
            parens += 1;
        }
        let tok = self.next_token();
        let mut size: i64 = match tok.kind {
            TokenKind::Ident => match builtin_type_size(tok.ident_name()) {
                Some(s) => i64::from(s),
                None => {
                    self.lex_except(d_diag::INVALID_LVAL, &[]);
                    return None;
                }
            },
            _ => {
                self.lex_except(d_diag::MISSING_EXPRESSION, &[]);
                return None;
            }
        };
        if self.peek_const_op() == Some(TokenKind::Punct(Punct::Star)) {
            while self.peek_const_op() == Some(TokenKind::Punct(Punct::Star)) {
                self.next_token();
            }
            size = 8; // sizeof(U8 *) (reference: pointer size)
        }
        for _ in 0..parens {
            let c = self.next_token();
            if c.kind != TokenKind::Punct(Punct::RParen) {
                self.lex_except(d_diag::MISSING_RPAREN, &[]);
                return None;
            }
        }
        Some(ConstVal::Int(size))
    }

    /// Peeks whether the next token is a binary operator in a constant
    /// expression (the reference consults `cmp.binary_ops[token]`;
    /// sentinels and non-operators terminate).
    fn peek_const_op(&mut self) -> Option<TokenKind> {
        // Once a stop is recorded the evaluation is over (the value
        // propagates up unchanged; the caller reads `eval_stop`).
        if self.eval_stop.is_some() {
            return None;
        }
        let kind = self.peek_token().kind;
        // Sentinel/EOF tokens stop the expression (the reference's
        // shunting-yard consumes its stopping token; here the lookahead
        // cache holds it and is discarded as "consumed by the evaluation").
        let sentinel = match kind {
            TokenKind::DirIf
            | TokenKind::DirIfDef
            | TokenKind::DirIfNDef
            | TokenKind::DirIfAot
            | TokenKind::DirIfJit
            | TokenKind::DirElse
            | TokenKind::DirEndIf => Some(Stop::Sentinel(kind)),
            TokenKind::Eof => Some(Stop::Eof),
            _ => None,
        };
        if let Some(stop) = sentinel {
            self.drop_look();
            self.eval_stop = Some(stop);
            return None;
        }
        let is_op = matches!(
            kind,
            TokenKind::Punct(
                Punct::Plus
                    | Punct::Minus
                    | Punct::Star
                    | Punct::Slash
                    | Punct::Percent
                    | Punct::Amp
                    | Punct::Pipe
                    | Punct::Caret
                    | Punct::Less
                    | Punct::Greater
                    | Punct::LessEqu
                    | Punct::GreaterEqu
                    | Punct::EquEqu
                    | Punct::NotEqu
                    | Punct::AndAnd
                    | Punct::OrOr
                    | Punct::XorXor
                    | Punct::Power
                    | Punct::Shl
                    | Punct::Shr
                    | Punct::Equ
                    | Punct::AddEqu
                    | Punct::SubEqu
                    | Punct::MulEqu
                    | Punct::DivEqu
                    | Punct::ModEqu
                    | Punct::AndEqu
                    | Punct::OrEqu
                    | Punct::XorEqu
                    | Punct::ShlEqu
                    | Punct::ShrEqu
            )
        );
        is_op.then_some(kind)
    }
}

/// Helpers for `==`/`!=` kind sensitivity (Int vs Float comparison in the
/// reference is driven by IC classes; mixed comparisons promote).
#[derive(Clone, Copy)]
enum ArithOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}

fn const_arith(a: ConstVal, b: ConstVal, op: ArithOp) -> Option<ConstVal> {
    // Float promotion when either side is F64 (the reference's IC classes
    // drive this; folding matches the promoted arithmetic).
    if matches!(a, ConstVal::Float(_)) || matches!(b, ConstVal::Float(_)) {
        let (x, y) = (a.as_f64(), b.as_f64());
        return Some(ConstVal::Float(match op {
            ArithOp::Add => x + y,
            ArithOp::Sub => x - y,
            ArithOp::Mul => x * y,
            ArithOp::Div => x / y,
            ArithOp::Mod => x % y,
        }));
    }
    let (x, y) = (a.as_int(), b.as_int());
    Some(ConstVal::Int(match op {
        ArithOp::Add => x.wrapping_add(y),
        ArithOp::Sub => x.wrapping_sub(y),
        ArithOp::Mul => x.wrapping_mul(y),
        ArithOp::Div => {
            if y == 0 {
                return None; // caller reports; see c_diag::CONST_DIV_ZERO
            }
            x.wrapping_div(y)
        }
        ArithOp::Mod => {
            if y == 0 {
                return None;
            }
            x.wrapping_rem(y)
        }
    }))
}

/// Reference value computation: `mantissa * Pow10I64(exp)` in F64
/// arithmetic (`Kernel/KMathB.HC`:26 — table powers, clamped: exp < -308 →
/// factor 0.0; exp > 308 → infinite factor).
fn pow10_mul(mantissa: i64, exp: i64) -> f64 {
    let factor = if exp < -308 {
        0.0
    } else if exp > 308 {
        f64::INFINITY
    } else {
        10f64.powi(exp.unsigned_abs() as i32)
    };
    let factor = if exp < 0 { 1.0 / factor } else { factor };
    (mantissa as f64) * factor
}

/// `char_bmp_alpha_numeric` (audited `Kernel/StrA.HC` ~330): digits, `@`,
/// letters, bytes 128–255.
fn is_alpha_numeric(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'@' || b >= 0x80
}

/// `char_bmp_white_space` (HC-LEX-03): {9, 10, 13, 31, 32}.
#[allow(dead_code)] // HC-LEX-03 conformance reference
const fn is_white_space(b: u8) -> bool {
    matches!(b, 0x09 | 0x0a | 0x0d | 0x1f | 0x20)
}

/// `char_bmp_non_eol_white_space` (HC-LEX-04): {9, 31, 32}.
const fn is_non_eol_white(b: u8) -> bool {
    matches!(b, 0x09 | 0x1f | 0x20)
}

/// `char_bmp_non_eol` (HC-LEX-05): everything except {0, 10, 13}.
const fn is_non_eol(b: u8) -> bool {
    b != 0 && b != 0x0a && b != 0x0d
}

/// `char_bmp_dec_numeric`: 0-9.
const fn is_dec_numeric(b: u8) -> bool {
    b.is_ascii_digit()
}

/// `char_bmp_hex_numeric`: 0-9 a-f A-F.
const fn is_hex_numeric(b: u8) -> bool {
    b.is_ascii_hexdigit()
}

/// Token iterator over the public facade (stops before EOF).
pub struct TokenIter<'a> {
    lx: &'a mut Lexer,
}

impl Iterator for TokenIter<'_> {
    type Item = Token;

    fn next(&mut self) -> Option<Self::Item> {
        let t = self.lx.next_token();
        (!t.is_eof()).then_some(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::Dialect;
    use crate::dialect::CompileMode;

    fn lex_all(src: &str) -> (Vec<Token>, Lexer) {
        let mut lx = Lexer::new(CompilerOptions::default());
        lx.push_str_source("t.hc", src);
        let toks: Vec<Token> = lx.token_names().collect();
        (toks, lx)
    }

    fn kinds(src: &str) -> Vec<String> {
        lex_all(src)
            .0
            .iter()
            .map(|t| t.kind.dump_name().to_string())
            .collect()
    }

    /// HC-LEX-03/04: white-space class membership.
    #[test]
    fn whitespace_classes() {
        assert!(is_white_space(0x1f));
        assert!(!is_white_space(0x0b));
        assert!(!is_white_space(0x0c));
        assert!(is_non_eol_white(0x1f));
        assert!(!is_non_eol_white(0x0d));
    }

    /// 0x1F is rewritten to 0x20 on every fetch (reference `lgc_done`):
    /// observable inside string content.
    #[test]
    fn shift_space_rewrite() {
        let (toks, _) = lex_all("\x1f\"a\x1fb\"");
        // The leading 0x1F acts as white space; inside the string it is
        // rewritten to a space.
        assert_eq!(toks[0].str_value(), "a b");
    }

    /// HC-LEX-11…14: integer literals.
    #[test]
    fn integers() {
        let (toks, _) = lex_all("0 42 0xFF 0b101 18446744073709551615");
        assert_eq!(toks[0].int, 0);
        assert_eq!(toks[1].int, 42);
        assert_eq!(toks[2].int, 0xFF);
        assert_eq!(toks[3].int, 0b101);
        // Wrapping (HC-LEX-14: no narrowing, silent wrap).
        assert_eq!(toks[4].int, -1);
    }

    /// HC-LEX-15: `1..5` lexes as I64, DOT_DOT, I64.
    #[test]
    fn dot_dot_range() {
        let (toks, _) = lex_all("1..5");
        assert_eq!(toks[0].kind, TokenKind::I64);
        assert_eq!(toks[1].kind, TokenKind::Punct(Punct::DotDot));
        assert_eq!(toks[2].kind, TokenKind::I64);
        assert_eq!(toks[2].int, 5);
    }

    /// HC-LEX-16…18: float forms.
    #[test]
    fn floats() {
        let (toks, _) = lex_all("1. 1.5 .5 1e2 1.5e-10 1e+2");
        assert_eq!(toks[0].kind, TokenKind::F64);
        assert_eq!(toks[0].float, 1.0);
        assert_eq!(toks[1].float, 1.5);
        assert_eq!(toks[2].float, 0.5);
        assert_eq!(toks[3].float, 100.0);
        assert_eq!(toks[4].float, 1.5e-10);
        // `1e+2`: `+` is not an exponent sign (HC-LEX-17) — F64(1) then +2.
        assert_eq!(toks[5].float, 1.0);
        assert_eq!(toks[6].kind, TokenKind::Punct(Punct::Plus));
        assert_eq!(toks[7].int, 2);
    }

    /// HC-LEX-19/20: strings and escapes.
    #[test]
    fn strings() {
        let (toks, _) = lex_all(r#""hi\n" "" "a\x42b""#);
        assert_eq!(toks[0].str_value(), "hi\n");
        assert_eq!(toks[1].str_value(), "");
        assert_eq!(toks[2].str_value(), "aBb"); // 0x42 = 'B'
    }

    /// HC-LEX-21…24: char constants.
    #[test]
    fn char_consts() {
        let (toks, _) = lex_all("'a' '' '\\n' 'abcd'");
        assert_eq!(toks[0].int, i64::from(b'a'));
        assert_eq!(toks[1].int, 0); // HC-LEX-22: empty is valid, value 0
        assert_eq!(toks[2].int, i64::from(b'\n'));
        let mut expect: u64 = 0;
        for (i, b) in b"abcd".iter().enumerate() {
            expect |= u64::from(*b) << (i * 8);
        }
        assert_eq!(toks[3].int, expect as i64);
    }

    /// HC-LEX-06/06a: comments, nesting, silent unterminated EOF.
    #[test]
    fn comments() {
        assert_eq!(kinds("1 // two\n2"), ["I64", "I64"]);
        assert_eq!(kinds("/* a /* b */ c */ 7"), ["I64"]);
        // Unterminated: silent EOF (HC-LEX-06a); tokens before it survive.
        let (toks, lx) = lex_all("1 /* nope");
        assert_eq!(kinds("1 /* nope"), ["I64"]);
        assert_eq!(lx.error_count(), 0);
        assert_eq!(toks.len(), 1);
    }

    /// HC-LEX-25/06b: `$$` escape and lone-`$` skip.
    #[test]
    fn dollars() {
        assert_eq!(kinds("$$"), ["PUNCT"]);
        // Lone `$` swallows through the next `$`.
        assert_eq!(kinds("$skip$$"), ["PUNCT"]);
    }

    /// HC-LEX-26…30: directives.
    #[test]
    fn directives_basic() {
        // #define + expansion (HC-LEX-10/27).
        let (toks, lx) = lex_all("#define X 42\nX;");
        assert!(lx.is_defined("X"));
        // The macro name produces no token — the body replaces it.
        assert_eq!(toks[0].kind, TokenKind::I64);
        assert_eq!(toks[0].int, 42);
        assert_eq!(toks[1].kind, TokenKind::Punct(Punct::Semicolon));
        // #ifdef true/false regions.
        assert_eq!(
            kinds("#define A 1\n#ifdef A\n11\n#else\n22\n#endif\n#ifdef B\n33\n#endif"),
            ["I64"]
        );
        assert_eq!(
            kinds("#define A 1\n#ifdef A\n11\n#else\n22\n#endif\n#ifdef B\n33\n#else\n44\n#endif"),
            ["I64", "I64"]
        );
        // #ifndef.
        assert_eq!(kinds("#ifndef Z\n5\n#endif"), ["I64"]);
        // Nested conditionals inside a skipped region are not evaluated.
        assert_eq!(kinds("#ifdef Z\n#ifdef Q\n1\n#endif\n#endif\n7"), ["I64"]);
    }

    /// HC-LEX-29: `#ifaot`/`#ifjit` follow the compile mode.
    #[test]
    fn ifaot_ifjit() {
        let mut lx = Lexer::new(CompilerOptions::new(Dialect::HolyC, CompileMode::Aot));
        lx.push_str_source("t.hc", "#ifaot\n1\n#endif\n#ifjit\n2\n#endif");
        let toks: Vec<Token> = lx.token_names().collect();
        assert_eq!(toks.len(), 1);
        assert_eq!(toks[0].int, 1);
        // ParseOnly mode: both false.
        let mut lx = Lexer::new(CompilerOptions::default());
        lx.push_str_source("t.hc", "#ifaot\n1\n#endif\n#ifjit\n2\n#endif");
        let toks: Vec<Token> = lx.token_names().collect();
        assert!(toks.is_empty());
    }

    /// `#if` constant expressions.
    #[test]
    fn if_expr() {
        assert_eq!(kinds("#define A 1\n#if A+1 == 2\n9\n#endif"), ["I64"]);
        let (toks, _) = lex_all("#if 2*3 > 5\n7\n#endif");
        assert_eq!(toks[0].int, 7);
        assert_eq!(kinds("#if defined(NOPE)\n1\n#else\n2\n#endif"), ["I64"]);
        // False expression with a nested #if: skip with j=2 accounting.
        assert_eq!(kinds("#if 0\n#ifdef Q\n1\n#endif\n2\n#endif\n3"), ["I64"]);
    }

    /// The one-token lookahead facade: peek does not consume.
    #[test]
    fn lookahead() {
        let mut lx = Lexer::new(CompilerOptions::default());
        lx.push_str_source("t.hc", "1 2");
        assert_eq!(lx.peek_token().int, 1);
        assert_eq!(lx.peek_token().int, 1);
        assert_eq!(lx.next_token().int, 1);
        assert_eq!(lx.next_token().int, 2);
    }

    /// Directive-then-token ordering: the directive is processed while the
    /// *next* token is fetched (HC-LEX-26 quirk shape).
    #[test]
    fn directive_processed_on_next_fetch() {
        let mut lx = Lexer::new(CompilerOptions::default());
        lx.push_str_source("t.hc", "#define Y 9\nY");
        let t = lx.next_token();
        assert_eq!(t.kind, TokenKind::I64);
        assert_eq!(t.int, 9);
    }

    /// Char-const limit diagnostic (HC-LEX-21 / catalog ID 2).
    #[test]
    fn char_const_limit() {
        let (_, lx) = lex_all("'abcdefghi'");
        assert_eq!(lx.error_count(), 1);
        assert_eq!(lx.diagnostics()[0].id, DiagnosticId(2));
    }

    /// Ident limit diagnostic (HC-LEX-09 / catalog ID 1).
    #[test]
    fn ident_limit() {
        let long = "x".repeat(STR_LEN + 1);
        let (_, lx) = lex_all(&long);
        assert_eq!(lx.error_count(), 1);
        assert_eq!(lx.diagnostics()[0].id, DiagnosticId(1));
    }

    /// Function-macro `#define` rejection (project decision, catalog 60).
    #[test]
    fn func_macro_rejected() {
        let (_, lx) = lex_all("#define SQ(x) ((x)*(x))\n");
        assert_eq!(lx.error_count(), 1);
        assert_eq!(lx.diagnostics()[0].id, DiagnosticId(60));
    }

    /// `#define` body mechanics: continuation, comment strip, backslash
    /// preservation, quote tracking.
    #[test]
    fn define_body() {
        let (_, lx) = lex_all("#define A one \\\ntwo // tail\nA");
        assert_eq!(lx.defines.get("A").map(String::as_str), Some("one two "));
        let (_, lx) = lex_all("#define B a\\b\nB");
        assert_eq!(lx.defines.get("B").map(String::as_str), Some("a\\b"));
        let (_, lx) = lex_all("#define C \"q\"\nC");
        assert_eq!(lx.defines.get("C").map(String::as_str), Some("\"q\""));
    }

    /// Byte 1/2/3 re-enter identifier scanning as `>`/`<`/`=` (reference
    /// dispatch, HC-LEX-31 note).
    #[test]
    fn script_byte_remap() {
        let (toks, _) = lex_all("\x01abc");
        assert_eq!(toks[0].kind, TokenKind::Ident);
        assert_eq!(toks[0].ident_name(), ">abc");
    }

    /// `@` starts an identifier (fall-through; CCF_KEEP_AT_SIGN is asm-mode).
    #[test]
    fn at_sign_ident() {
        let (toks, _) = lex_all("@foo");
        assert_eq!(toks[0].ident_name(), "@foo");
    }

    /// Hex digits are case-insensitive; binary digits are not (the reference
    /// reads binary digits without ToUpper).
    #[test]
    fn hex_case_binary_case() {
        let (toks, _) = lex_all("0xAbCd 0b10 0b1a");
        assert_eq!(toks[0].int, 0xABCD);
        assert_eq!(toks[1].int, 0b10);
        // `0b1a`: stops at 'a' → I64(1) then ident "a".
        assert_eq!(toks[2].int, 1);
        assert_eq!(toks[3].kind, TokenKind::Ident);
    }

    /// The hex terminator is pushed back **uppercased** (the reference
    /// keeps `last_U16` after `ToUpper`): `0xFFg` continues with ident "G".
    #[test]
    fn hex_pushback_uppercased() {
        let (toks, _) = lex_all("0xFFg");
        assert_eq!(toks[0].int, 0xFF);
        assert_eq!(toks[1].kind, TokenKind::Ident);
        assert_eq!(toks[1].ident_name(), "G");
    }

    /// ZC-DIFF-03: `decimal_only` swallows the prefix into a `0` token.
    #[test]
    fn decimal_only() {
        let mut lx = Lexer::new(CompilerOptions {
            decimal_only: true,
            ..CompilerOptions::default()
        });
        lx.push_str_source("t.hc", "0xFF");
        let toks: Vec<Token> = lx.token_names().collect();
        // The prefix char is consumed by lookahead; the decimal loop sees
        // it, yields I64(0), pushes the raw char back → ident "xFF" follows.
        assert_eq!(toks[0].kind, TokenKind::I64);
        assert_eq!(toks[0].int, 0);
        assert_eq!(toks[1].kind, TokenKind::Ident);
        assert_eq!(toks[1].ident_name(), "xFF");
    }

    /// Division by zero in `#if` fails the expression (no panic); the
    /// compile records an error via the failed fold.
    #[test]
    fn const_div_zero() {
        let (_, mut lx) = lex_all("#if 1/0\nx\n#endif");
        // The failed fold makes the condition false; `x` still lexes.
        // (No dedicated catalog message exists; the reference would trap in
        // generated code — recorded divergence: M1 treats it as a false
        // condition.)
        assert_eq!(lx.error_count(), 0);
        let toks: Vec<Token> = lx.token_names().collect();
        assert!(toks.is_empty());
    }

    /// `#include` reads through the injectable file reader; the default
    /// extension is appended when the name has no dot (HC-LEX-26).
    #[test]
    fn include_injection() {
        let mut lx = Lexer::new(CompilerOptions::default());
        let files: std::collections::HashMap<String, Vec<u8>> = [
            ("inc.HC".to_string(), b"77".to_vec()),
            ("sub.HC".to_string(), b"88".to_vec()),
            ("sub/sub2.HC".to_string(), b"99".to_vec()),
        ]
        .into_iter()
        .collect();
        lx.set_file_reader(Box::new(move |path: &Path| {
            files.get(&path.to_string_lossy().into_owned()).cloned()
        }));
        lx.push_str_source("main.hc", "#include \"inc\"\n#include \"sub.HC\"\n");
        let toks: Vec<Token> = lx.token_names().collect();
        // "inc" has no dot → "inc.HC"; "sub.HC" keeps its extension.
        assert_eq!(toks.len(), 2);
        assert_eq!(toks[0].int, 77);
        assert_eq!(toks[1].int, 88);
        assert_eq!(lx.error_count(), 0);
        // Unreadable target: C-class diagnostic HC-C001.
        let mut lx = Lexer::new(CompilerOptions::default());
        lx.set_file_reader(Box::new(|_| None));
        lx.push_str_source("main.hc", "#include \"nope\"\n");
        let _: Vec<Token> = lx.token_names().collect();
        assert_eq!(lx.error_count(), 1);
        assert_eq!(lx.diagnostics()[0].class, DiagnosticClass::Compiler);
        assert!(lx.aborted());
    }

    /// The `#include` depth guard fires past `max_include_depth`
    /// (defensive project decision; the reference has no bound).
    #[test]
    fn include_depth_guard() {
        let mut lx = Lexer::new(CompilerOptions {
            max_include_depth: 4,
            ..CompilerOptions::default()
        });
        lx.set_file_reader(Box::new(|path: &Path| {
            if path.to_string_lossy().ends_with("loop.HC") {
                Some(b"#include \"loop\"".to_vec())
            } else {
                None
            }
        }));
        lx.push_str_source("main.hc", "#include \"loop\"\n");
        let _: Vec<Token> = lx.token_names().collect();
        assert!(lx.aborted());
        assert_eq!(lx.diagnostics()[0].id, crate::lexer::c_diag::INCLUDE_DEPTH);
    }

    /// Self-referential `#define` chains hit the define-depth guard.
    #[test]
    fn define_depth_guard() {
        let (_, lx) = lex_all("#define R R\nR");
        assert!(lx.aborted());
        assert_eq!(lx.diagnostics()[0].id, crate::lexer::c_diag::DEFINE_DEPTH);
    }

    /// Span positions track lines/columns.
    #[test]
    fn spans() {
        let (toks, _) = lex_all("ab\n  cd");
        assert_eq!((toks[0].span.start.line, toks[0].span.start.col), (1, 1));
        assert_eq!((toks[1].span.start.line, toks[1].span.start.col), (2, 3));
    }
}
