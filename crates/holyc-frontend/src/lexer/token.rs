// SPDX-License-Identifier: AGPL-3.0-only
//! Token representation: payloads inside kinds, source spans, golden dumps.
//!
//! A [`Token`] is a [`TokenKind`] plus the byte [`Span`] it was lexed from.
//! Literal payloads — identifier names, string-literal content, integer,
//! floating-point, and character-constant values — live *inside* the kind,
//! so a token's kind fully determines its payload: an [`TokenKind::Ident`]
//! always carries its name and an [`TokenKind::I64`] always its value, and
//! mismatched reads are not representable.
//!
//! [`Token::dump`] renders the canonical one-line form used by the golden
//! token-stream conformance tests (HC-LEX-01…31). The kind names in that
//! rendering (`IDENT`, `STR`, `I64`, `F64`, `CHAR_CONST`, `PUNCT`, …) are a
//! stable conformance artifact.

use crate::diag::{Position, Span};

/// A lexical token: its kind (with any literal payload) and source span.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    /// Token kind; literal payloads live inside the kind.
    pub kind: TokenKind,
    /// Byte span in the defining file (start inclusive, end exclusive).
    pub span: Span,
}

impl Token {
    /// Creates a token from a kind and span.
    pub(crate) fn new(kind: TokenKind, span: Span) -> Self {
        Self { kind, span }
    }

    /// Whether this is the end-of-input token.
    #[must_use]
    pub fn is_eof(&self) -> bool {
        self.kind == TokenKind::Eof
    }

    /// Canonical one-line golden-stream rendering.
    ///
    /// Format: `<line>:<col> <KIND>[payload]` — the name in parentheses for
    /// `IDENT`, the escaped content in parentheses for `STR`, the decimal
    /// value for `I64`, the shortest round-tripping decimal for `F64`, the
    /// packed value with its non-zero bytes as `\xNN` escapes for
    /// `CHAR_CONST`, and the operator text in parentheses for `PUNCT`.
    #[must_use]
    pub fn dump(&self) -> String {
        let mut out = format!(
            "{}:{} {}",
            self.span.start.line,
            self.span.start.col,
            self.kind.dump_name()
        );
        match &self.kind {
            TokenKind::Ident(name) => {
                out.push('(');
                out.push_str(name);
                out.push(')');
            }
            TokenKind::Str(text) => {
                out.push_str("(\"");
                for &b in text.as_bytes() {
                    match b {
                        b'"' => out.push_str("\\\""),
                        b'\\' => out.push_str("\\\\"),
                        b'\n' => out.push_str("\\n"),
                        b'\r' => out.push_str("\\r"),
                        b'\t' => out.push_str("\\t"),
                        0x20..=0x7e => out.push(b as char),
                        _ => {
                            use std::fmt::Write;
                            let _ = write!(out, "\\x{b:02x}");
                        }
                    }
                }
                out.push_str("\")");
            }
            TokenKind::I64(v) => {
                use std::fmt::Write;
                let _ = write!(out, "({v})");
            }
            TokenKind::F64(v) => {
                use std::fmt::Write;
                let _ = write!(out, "({v})");
            }
            TokenKind::CharConst(v) => {
                use std::fmt::Write;
                let _ = write!(out, "(0x{v:x}");
                for i in 0..8 {
                    let b = (*v >> (i * 8)) & 0xff;
                    if b == 0 {
                        break;
                    }
                    let _ = write!(out, "\\x{b:02x}");
                }
                out.push(')');
            }
            TokenKind::Punct(p) => {
                out.push('(');
                out.push_str(p.dump_char());
                out.push(')');
            }
            _ => {}
        }
        out
    }
}

/// Token kinds. Literal payloads are carried *inside* the kind, so the kind
/// alone determines what a token can hold.
///
/// The dump names produced by [`TokenKind::dump_name`] are part of the
/// golden token-stream conformance format and are stable.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum TokenKind {
    /// End of the whole input stack (all source frames drained).
    Eof,
    /// Identifier — also the carrier for a word before directive dispatch
    /// and for `#define` expansion results.
    Ident(Box<str>),
    /// String literal; the payload is the content after escape processing.
    Str(Box<str>),
    /// Integer literal (decimal/hex/binary; values wrap silently at 64
    /// bits, per the language contract).
    I64(i64),
    /// Character constant: up to 8 bytes packed little-endian into the
    /// value (`'ABC'` = 0x434241 left-to-right, `''` = 0).
    CharConst(u64),
    /// Floating-point literal.
    F64(f64),
    /// Punctuation or operator.
    Punct(Punct),
    /// `else` directive sentinel — only observable while an `#if`-family
    /// condition expression is being evaluated.
    DirElse,
    /// `if` directive sentinel (see [`TokenKind::DirElse`]).
    DirIf,
    /// `ifdef` directive sentinel.
    DirIfDef,
    /// `ifndef` directive sentinel.
    DirIfNDef,
    /// `ifaot` directive sentinel.
    DirIfAot,
    /// `ifjit` directive sentinel.
    DirIfJit,
    /// `endif` directive sentinel.
    DirEndIf,
    /// Newline token; produced only when newline-preserving mode is active
    /// (never in plain-text mode — recorded for the deferred asm-expressions
    /// path).
    Newline,
}

impl TokenKind {
    /// Stable name used in golden dumps.
    #[must_use]
    pub const fn dump_name(&self) -> &'static str {
        match self {
            Self::Eof => "EOF",
            Self::Ident(_) => "IDENT",
            Self::Str(_) => "STR",
            Self::I64(_) => "I64",
            Self::CharConst(_) => "CHAR_CONST",
            Self::F64(_) => "F64",
            Self::Punct(_) => "PUNCT",
            Self::DirElse => "DIR_ELSE",
            Self::DirIf => "DIR_IF",
            Self::DirIfDef => "DIR_IFDEF",
            Self::DirIfNDef => "DIR_IFNDEF",
            Self::DirIfAot => "DIR_IFAOT",
            Self::DirIfJit => "DIR_IFJIT",
            Self::DirEndIf => "DIR_ENDIF",
            Self::Newline => "NEWLINE",
        }
    }
}

/// Punctuation and operator tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Punct {
    /// `+`
    Plus,
    /// `-`
    Minus,
    /// `*`
    Star,
    /// `/`
    Slash,
    /// `%`
    Percent,
    /// `&`
    Amp,
    /// `|`
    Pipe,
    /// `^`
    Caret,
    /// `~`
    Tilde,
    /// `!`
    Not,
    /// `<`
    Less,
    /// `>`
    Greater,
    /// `=`
    Equ,
    /// `?` (lexed as a single character; HolyC has no ternary operator)
    Quest,
    /// `,`
    Comma,
    /// `;`
    Semicolon,
    /// `:`
    Colon,
    /// `.`
    Dot,
    /// `{`
    LBrace,
    /// `}`
    RBrace,
    /// `[`
    LBrack,
    /// `]`
    RBrack,
    /// `(`
    LParen,
    /// `)`
    RParen,
    /// `` ` `` (power operator)
    Power,
    /// `$` — produced by the `$$` escape; in expressions it denotes the
    /// instruction address / class offset (HC-LEX-25).
    Dollar,
    /// `++`
    PlusPlus,
    /// `--`
    MinusMinus,
    /// `->`
    Arrow,
    /// `::`
    DoubleColon,
    /// `<<`
    Shl,
    /// `>>`
    Shr,
    /// `==`
    EquEqu,
    /// `!=`
    NotEqu,
    /// `<=`
    LessEqu,
    /// `>=`
    GreaterEqu,
    /// `&&`
    AndAnd,
    /// `||`
    OrOr,
    /// `^^`
    XorXor,
    /// `<<=`
    ShlEqu,
    /// `>>=`
    ShrEqu,
    /// `*=`
    MulEqu,
    /// `/=`
    DivEqu,
    /// `&=`
    AndEqu,
    /// `|=`
    OrEqu,
    /// `^=`
    XorEqu,
    /// `+=`
    AddEqu,
    /// `-=`
    SubEqu,
    /// `%=`
    ModEqu,
    /// `..`
    DotDot,
    /// `...`
    Ellipsis,
}

impl Punct {
    /// The character that starts this token (the first character for
    /// multi-character operators); used to group candidate operators while
    /// scanning.
    #[must_use]
    pub const fn lead(self) -> u8 {
        match self {
            Self::Plus | Self::PlusPlus | Self::AddEqu => b'+',
            Self::Minus | Self::MinusMinus | Self::SubEqu => b'-',
            Self::Star | Self::MulEqu => b'*',
            Self::Slash | Self::DivEqu => b'/',
            Self::Percent | Self::ModEqu => b'%',
            Self::Amp | Self::AndAnd | Self::AndEqu => b'&',
            Self::Pipe | Self::OrOr | Self::OrEqu => b'|',
            Self::Caret | Self::XorXor | Self::XorEqu => b'^',
            Self::Tilde => b'~',
            Self::Not | Self::NotEqu => b'!',
            Self::Less | Self::Shl | Self::ShlEqu | Self::LessEqu => b'<',
            Self::Greater | Self::Shr | Self::ShrEqu | Self::GreaterEqu | Self::Arrow => b'>',
            Self::Equ | Self::EquEqu => b'=',
            Self::Quest => b'?',
            Self::Comma => b',',
            Self::Semicolon => b';',
            Self::Colon | Self::DoubleColon => b':',
            Self::Dot | Self::DotDot => b'.',
            Self::LBrace => b'{',
            Self::RBrace => b'}',
            Self::LBrack => b'[',
            Self::RBrack => b']',
            Self::LParen => b'(',
            Self::RParen => b')',
            Self::Power => b'`',
            Self::Dollar => b'$',
            Self::Ellipsis => b'.',
        }
    }

    /// Full operator text used in golden dumps (multi-character operators
    /// render whole, e.g. `<<` rather than `<`).
    #[must_use]
    pub const fn dump_char(self) -> &'static str {
        match self {
            Self::Plus => "+",
            Self::Minus => "-",
            Self::Star => "*",
            Self::Slash => "/",
            Self::Percent => "%",
            Self::Amp => "&",
            Self::Pipe => "|",
            Self::Caret => "^",
            Self::Tilde => "~",
            Self::Not => "!",
            Self::Less => "<",
            Self::Greater => ">",
            Self::Equ => "=",
            Self::Quest => "?",
            Self::Comma => ",",
            Self::Semicolon => ";",
            Self::Colon => ":",
            Self::Dot => ".",
            Self::LBrace => "{",
            Self::RBrace => "}",
            Self::LBrack => "[",
            Self::RBrack => "]",
            Self::LParen => "(",
            Self::RParen => ")",
            Self::Power => "`",
            Self::Dollar => "$$",
            Self::PlusPlus => "++",
            Self::MinusMinus => "--",
            Self::Arrow => "->",
            Self::DoubleColon => "::",
            Self::Shl => "<<",
            Self::Shr => ">>",
            Self::EquEqu => "==",
            Self::NotEqu => "!=",
            Self::LessEqu => "<=",
            Self::GreaterEqu => ">=",
            Self::AndAnd => "&&",
            Self::OrOr => "||",
            Self::XorXor => "^^",
            Self::ShlEqu => "<<=",
            Self::ShrEqu => ">>=",
            Self::MulEqu => "*=",
            Self::DivEqu => "/=",
            Self::AndEqu => "&=",
            Self::OrEqu => "|=",
            Self::XorEqu => "^=",
            Self::AddEqu => "+=",
            Self::SubEqu => "-=",
            Self::ModEqu => "%=",
            Self::DotDot => "..",
            Self::Ellipsis => "...",
        }
    }

    /// Maps a raw byte to its single-character punctuation token, if any.
    ///
    /// Multi-character operators are resolved by the scanner's
    /// longest-match logic, not here.
    #[must_use]
    pub const fn from_byte(b: u8) -> Option<Self> {
        Some(match b {
            b'+' => Self::Plus,
            b'-' => Self::Minus,
            b'*' => Self::Star,
            b'/' => Self::Slash,
            b'%' => Self::Percent,
            b'&' => Self::Amp,
            b'|' => Self::Pipe,
            b'^' => Self::Caret,
            b'~' => Self::Tilde,
            b'!' => Self::Not,
            b'<' => Self::Less,
            b'>' => Self::Greater,
            b'=' => Self::Equ,
            b'?' => Self::Quest,
            b',' => Self::Comma,
            b';' => Self::Semicolon,
            b':' => Self::Colon,
            b'.' => Self::Dot,
            b'{' => Self::LBrace,
            b'}' => Self::RBrace,
            b'[' => Self::LBrack,
            b']' => Self::RBrack,
            b'(' => Self::LParen,
            b')' => Self::RParen,
            b'`' => Self::Power,
            _ => return None,
        })
    }
}

/// Language keywords recognized by the lexer.
///
/// Directive keywords are listed without their `#` — the `#` is consumed
/// before the keyword lookup, so `include` (not `#include`) is the lookup
/// spelling. Keyword identity is by spelling alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
// The variant names *are* the keyword spellings; per-variant docs would add
// nothing. `enum_variant_names` fires on the `_`-prefixed (`Underscore*`)
// family, which mirrors the source spellings `_extern`/`_import`/`_intern`.
#[allow(missing_docs, clippy::enum_variant_names)]
pub enum Keyword {
    Include,
    Define,
    Union,
    Catch,
    Class,
    Try,
    If,
    Else,
    For,
    While,
    Extern,
    UnderscoreExtern,
    Return,
    SizeOf,
    UnderscoreIntern,
    Do,
    Asm,
    Goto,
    Exe,
    Break,
    Switch,
    Start,
    End,
    Case,
    Default,
    Public,
    Offset,
    Import,
    UnderscoreImport,
    IfDef,
    IfNDef,
    IfAot,
    IfJit,
    EndIf,
    Assert,
    Reg,
    NoReg,
    LastClass,
    NoWarn,
    HelpIndex,
    HelpFile,
    Static,
    Lock,
    Defined,
    Interrupt,
    HasErrCode,
    ArgPop,
    NoArgPop,
}

/// All language keywords, in table order.
pub const KEYWORDS: &[(Keyword, &str)] = &[
    (Keyword::Include, "include"),
    (Keyword::Define, "define"),
    (Keyword::Union, "union"),
    (Keyword::Catch, "catch"),
    (Keyword::Class, "class"),
    (Keyword::Try, "try"),
    (Keyword::If, "if"),
    (Keyword::Else, "else"),
    (Keyword::For, "for"),
    (Keyword::While, "while"),
    (Keyword::Extern, "extern"),
    (Keyword::UnderscoreExtern, "_extern"),
    (Keyword::Return, "return"),
    (Keyword::SizeOf, "sizeof"),
    (Keyword::UnderscoreIntern, "_intern"),
    (Keyword::Do, "do"),
    (Keyword::Asm, "asm"),
    (Keyword::Goto, "goto"),
    (Keyword::Exe, "exe"),
    (Keyword::Break, "break"),
    (Keyword::Switch, "switch"),
    (Keyword::Start, "start"),
    (Keyword::End, "end"),
    (Keyword::Case, "case"),
    (Keyword::Default, "default"),
    (Keyword::Public, "public"),
    (Keyword::Offset, "offset"),
    (Keyword::Import, "import"),
    (Keyword::UnderscoreImport, "_import"),
    (Keyword::IfDef, "ifdef"),
    (Keyword::IfNDef, "ifndef"),
    (Keyword::IfAot, "ifaot"),
    (Keyword::IfJit, "ifjit"),
    (Keyword::EndIf, "endif"),
    (Keyword::Assert, "assert"),
    (Keyword::Reg, "reg"),
    (Keyword::NoReg, "noreg"),
    (Keyword::LastClass, "lastclass"),
    (Keyword::NoWarn, "no_warn"),
    (Keyword::HelpIndex, "help_index"),
    (Keyword::HelpFile, "help_file"),
    (Keyword::Static, "static"),
    (Keyword::Lock, "lock"),
    (Keyword::Defined, "defined"),
    (Keyword::Interrupt, "interrupt"),
    (Keyword::HasErrCode, "haserrcode"),
    (Keyword::ArgPop, "argpop"),
    (Keyword::NoArgPop, "noargpop"),
];

/// Resolves an identifier's text to a keyword, if it spells one.
///
/// A linear scan over the keyword table; keyword identity is by spelling.
#[must_use]
pub fn keyword_from_name(name: &str) -> Option<Keyword> {
    KEYWORDS.iter().find(|(_, n)| *n == name).map(|(k, _)| *k)
}

/// Builds the source position for a byte offset within `text`.
///
/// Lines and columns are 1-based. Columns count bytes; multi-byte input
/// occurs only inside string/identifier bytes 128–255, where column counts
/// are byte counts (a recorded, benign divergence for ASCII conformance).
#[must_use]
pub fn position_of(text: &[u8], offset: usize) -> Position {
    let offset = offset.min(text.len());
    let line = text[..offset].iter().filter(|&&b| b == b'\n').count() + 1;
    let start = text[..offset]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |p| p + 1);
    let col = text[start..offset].len() + 1;
    Position {
        line: line as u32,
        col: col as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::FileId;

    fn tok(kind: TokenKind) -> Token {
        Token {
            kind,
            span: Span {
                file: FileId(0),
                start: Position { line: 1, col: 1 },
                end: Position { line: 1, col: 2 },
            },
        }
    }

    /// Keyword resolution is by spelling; the table covers 48 keywords.
    #[test]
    fn keyword_resolution() {
        assert_eq!(keyword_from_name("include"), Some(Keyword::Include));
        assert_eq!(keyword_from_name("default"), Some(Keyword::Default));
        assert_eq!(keyword_from_name("lock"), Some(Keyword::Lock));
        assert_eq!(keyword_from_name("noargpop"), Some(Keyword::NoArgPop));
        assert_eq!(keyword_from_name("else"), Some(Keyword::Else));
        assert_eq!(keyword_from_name("if"), Some(Keyword::If));
        assert_eq!(keyword_from_name("notakeyword"), None);
        assert_eq!(KEYWORDS.len(), 48);
    }

    /// The golden dump format is `<line>:<col> <KIND>[payload]`.
    #[test]
    fn dump_formats() {
        assert_eq!(tok(TokenKind::Eof).dump(), "1:1 EOF");
        assert_eq!(tok(TokenKind::Ident("foo".into())).dump(), "1:1 IDENT(foo)");
        assert_eq!(
            tok(TokenKind::Str("a\"b\\c\n".into())).dump(),
            "1:1 STR(\"a\\\"b\\\\c\\n\")"
        );
        assert_eq!(tok(TokenKind::I64(-5)).dump(), "1:1 I64(-5)");
        assert_eq!(tok(TokenKind::F64(1.5)).dump(), "1:1 F64(1.5)");
        assert_eq!(
            tok(TokenKind::CharConst(0x434241)).dump(),
            "1:1 CHAR_CONST(0x434241\\x41\\x42\\x43)"
        );
        assert_eq!(tok(TokenKind::CharConst(0)).dump(), "1:1 CHAR_CONST(0x0)");
        assert_eq!(tok(TokenKind::Punct(Punct::Shl)).dump(), "1:1 PUNCT(<<)");
    }

    /// Position counting: lines 1-based, columns 1-based.
    #[test]
    fn positions() {
        let text = b"ab\n_c d";
        assert_eq!(position_of(text, 0), Position { line: 1, col: 1 });
        assert_eq!(position_of(text, 3), Position { line: 2, col: 1 });
        assert_eq!(position_of(text, 6), Position { line: 2, col: 4 });
    }
}
