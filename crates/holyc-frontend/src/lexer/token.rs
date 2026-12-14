// SPDX-License-Identifier: AGPL-3.0-only
//! Token representations mirroring the reference `TK_*` table.
//!
//! The reference token codes live in `Kernel/KernelA.HH` ~2079–2122
//! (`TK_EOF` 0x000 … `TK_TKS_NUM` 0x127) and are enumerated in
//! `research/holyc/appendices/tokens-keywords.md`. Single-character
//! punctuation is passed through as the character itself; multi-character
//! operators come from the dual-token tables `cmp.dual_U16_tokens1/2/3`
//! (`Compiler/CInit.HC` ~258–296).
//!
//! Doc-mode-only tokens (`TK_SUPERSCRIPT`, `TK_SUBSCRIPT`,
//! `TK_NORMALSCRIPT`, `TK_INS_BIN`, `TK_INS_BIN_SIZE`) exist in the table
//! but are **not produced** by this plain-text lexer: DolDoc source input
//! (HC-LEX-01/02) is deferred (M1 record, Limitations). They are kept here
//! only where the reference remaps them (script tokens re-enter identifier
//! scanning as `>`/`<`/`=`).

use crate::diag::{Position, Span};

/// A lexical token: kind + payload + source span.
///
/// Payloads live beside the kind (string/integer/float/char-const tokens);
/// the AST and snapshots read them through the accessors below.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    /// Token kind.
    pub kind: TokenKind,
    /// Byte span in the defining file (start inclusive, end exclusive).
    pub span: Span,
    /// String/identifier payload (identifier name, string-literal content
    /// after escape processing, `#include` file name).
    pub text: Option<Box<str>>,
    /// `TK_I64` value and `TK_CHAR_CONST` packed value (reference packs up
    /// to 8 bytes into a U64-shaped union, `Compiler/Lex.HC` ~631–684).
    pub int: i64,
    /// `TK_F64` value.
    pub float: f64,
}

impl Token {
    /// Creates a payload-less token.
    pub(crate) fn new(kind: TokenKind, span: Span) -> Self {
        Self {
            kind,
            span,
            text: None,
            int: 0,
            float: 0.0,
        }
    }

    /// Whether this is the end-of-input token.
    #[must_use]
    pub fn is_eof(&self) -> bool {
        self.kind == TokenKind::Eof
    }

    /// Identifier payload (empty when the token is not an identifier).
    #[must_use]
    pub fn ident_name(&self) -> &str {
        self.text.as_deref().unwrap_or("")
    }

    /// String-literal content (empty when the token is not a string).
    #[must_use]
    pub fn str_value(&self) -> &str {
        self.text.as_deref().unwrap_or("")
    }

    /// Canonical one-line golden-stream rendering (see
    /// `research/holyc/conformance/README.md` golden format).
    ///
    /// Format: `<line>:<col> <KIND>[payload]` where the payload is the
    /// identifier/name in parentheses for `IDENT`/`STR`/include names, the
    /// decimal value for `I64`, the shortest round-tripping decimal for
    /// `F64`, the packed bytes as `\xNN` escapes for `CHAR_CONST`, and the
    /// character itself for single-character punctuation.
    #[must_use]
    pub fn dump(&self) -> String {
        let mut out = format!(
            "{}:{} {}",
            self.span.start.line,
            self.span.start.col,
            self.kind.dump_name()
        );
        match self.kind {
            TokenKind::Ident => {
                out.push('(');
                out.push_str(self.ident_name());
                out.push(')');
            }
            TokenKind::Str => {
                out.push_str("(\"");
                for &b in self.str_value().as_bytes() {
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
            TokenKind::I64 => {
                use std::fmt::Write;
                let _ = write!(out, "({})", self.int);
            }
            TokenKind::F64 => {
                use std::fmt::Write;
                let _ = write!(out, "({})", self.float);
            }
            TokenKind::CharConst => {
                use std::fmt::Write;
                let _ = write!(out, "(0x{:x}", self.int as u64);
                for i in 0..8 {
                    let b = ((self.int as u64) >> (i * 8)) & 0xff;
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

/// Token kinds — the reference `TK_*` table minus doc-mode synthesis and
/// plus structured punctuation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TokenKind {
    /// `TK_EOF` (0x000): end of the whole input stack (all frames drained).
    Eof,
    /// `TK_IDENT` (0x100).
    Ident,
    /// `TK_STR` (0x101).
    Str,
    /// `TK_I64` (0x102).
    I64,
    /// `TK_CHAR_CONST` (0x103).
    CharConst,
    /// `TK_F64` (0x104).
    F64,
    /// Single-character punctuation; the reference passes the character
    /// through as its own token value.
    Punct(Punct),
    /// `TK_ELSE` (0x121) — directive sentinel, only observable while a
    /// `#if`-family condition expression is being evaluated.
    DirElse,
    /// `TK_IF` (0x11B) — directive sentinel (see [`TokenKind::DirElse`]).
    DirIf,
    /// `TK_IFDEF` (0x11C) — directive sentinel.
    DirIfDef,
    /// `TK_IFNDEF` (0x11D) — directive sentinel.
    DirIfNDef,
    /// `TK_IFAOT` (0x11E) — directive sentinel.
    DirIfAot,
    /// `TK_IFJIT` (0x11F) — directive sentinel.
    DirIfJit,
    /// `TK_ENDIF` (0x120) — directive sentinel.
    DirEndIf,
    /// Newline token; produced only when the reference's
    /// `CCF_KEEP_NEW_LINES` mode is active (never at M1 — recorded for the
    /// deferred asm-expressions path).
    Newline,
}

impl TokenKind {
    /// Stable name used in golden dumps.
    #[must_use]
    pub const fn dump_name(self) -> &'static str {
        match self {
            Self::Eof => "EOF",
            Self::Ident => "IDENT",
            Self::Str => "STR",
            Self::I64 => "I64",
            Self::CharConst => "CHAR_CONST",
            Self::F64 => "F64",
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

/// Single-character punctuation tokens.
///
/// Names follow the reference spellings; the reference token *value* for
/// these is the character itself.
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
    /// instruction address / class offset (HC-LEX-25, `Doc/HolyC.DD`:222).
    Dollar,
    /// `++` (`TK_PLUS_PLUS` 0x105)
    PlusPlus,
    /// `--` (`TK_MINUS_MINUS` 0x106)
    MinusMinus,
    /// `->` (`TK_DEREFERENCE` 0x107)
    Arrow,
    /// `::` (`TK_DBL_COLON` 0x108)
    DoubleColon,
    /// `<<` (`TK_SHL` 0x109)
    Shl,
    /// `>>` (`TK_SHR` 0x10A)
    Shr,
    /// `==` (`TK_EQU_EQU` 0x10B)
    EquEqu,
    /// `!=` (`TK_NOT_EQU` 0x10C)
    NotEqu,
    /// `<=` (`TK_LESS_EQU` 0x10D)
    LessEqu,
    /// `>=` (`TK_GREATER_EQU` 0x10E)
    GreaterEqu,
    /// `&&` (`TK_AND_AND` 0x10F)
    AndAnd,
    /// `||` (`TK_OR_OR` 0x110)
    OrOr,
    /// `^^` (`TK_XOR_XOR` 0x111)
    XorXor,
    /// `<<=` (`TK_SHL_EQU` 0x112)
    ShlEqu,
    /// `>>=` (`TK_SHR_EQU` 0x113)
    ShrEqu,
    /// `*=` (`TK_MUL_EQU` 0x114)
    MulEqu,
    /// `/=` (`TK_DIV_EQU` 0x115)
    DivEqu,
    /// `&=` (`TK_AND_EQU` 0x116)
    AndEqu,
    /// `|=` (`TK_OR_EQU` 0x117)
    OrEqu,
    /// `^=` (`TK_XOR_EQU` 0x118)
    XorEqu,
    /// `+=` (`TK_ADD_EQU` 0x119)
    AddEqu,
    /// `-=` (`TK_SUB_EQU` 0x11A)
    SubEqu,
    /// `%=` (`TK_MOD_EQU` 0x122)
    ModEqu,
    /// `..` (`TK_DOT_DOT` 0x123)
    DotDot,
    /// `...` (`TK_ELLIPSIS` 0x124)
    Ellipsis,
}

impl Punct {
    /// The character that starts this token (first character for
    /// multi-character tokens); used by the dual-token tables.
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
    /// Multi-character operators are resolved by the dual-token tables in
    /// the scanner, not here.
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

/// Language keyword codes — the reference `KW_*` table (`CompilerA.HH`
/// ~239–312, `Compiler/OpCodes.DD` ~140–187). IDs are part of the language
/// surface (keyword identity), not project numbering: they match the
/// reference so diagnostics and dumps can cite them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
#[allow(missing_docs, clippy::enum_variant_names)]
pub enum Keyword {
    Include = 0,
    Define = 1,
    Union = 2,
    Catch = 3,
    Class = 4,
    Try = 5,
    If = 6,
    Else = 7,
    For = 8,
    While = 9,
    Extern = 10,
    UnderscoreExtern = 11,
    Return = 12,
    SizeOf = 13,
    UnderscoreIntern = 14,
    Do = 15,
    Asm = 16,
    Goto = 17,
    Exe = 18,
    Break = 19,
    Switch = 20,
    Start = 21,
    End = 22,
    Case = 23,
    Default = 24,
    Public = 25,
    Offset = 26,
    Import = 27,
    UnderscoreImport = 28,
    IfDef = 29,
    IfNDef = 30,
    IfAot = 31,
    IfJit = 32,
    EndIf = 33,
    Assert = 34,
    Reg = 35,
    NoReg = 36,
    LastClass = 37,
    NoWarn = 38,
    HelpIndex = 39,
    HelpFile = 40,
    Static = 41,
    Lock = 42,
    Defined = 43,
    Interrupt = 44,
    HasErrCode = 45,
    ArgPop = 46,
    NoArgPop = 47,
}

/// Number of language keywords (`KW_KWS_NUM` is 89 in the reference because
/// the table is sparse up to the asm-keyword namespace at 64).
pub const KEYWORD_COUNT: u16 = 48;

/// All language keywords in code order.
///
/// Spellings are the *lookup* names: directive keywords carry no `#`
/// (the reference registers them from `Compiler/OpCodes.DD` as bare names —
/// `KEYWORD include 0;` — and the `#` is consumed before the keyword
/// lookup, `Compiler/Lex.HC` `case '#':`).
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

/// Resolves an identifier's bytes to a keyword.
///
/// The reference resolves through the keyword hash table
/// (`PrsKeyWord`, `Compiler/PrsLib.HC`:31); a linear scan over the 48-entry
/// table is equivalent and avoids hash-order dependencies.
#[must_use]
pub fn keyword_from_name(name: &str) -> Option<(Keyword, u16)> {
    KEYWORDS
        .iter()
        .position(|(_, n)| *n == name)
        .map(|i| (KEYWORDS[i].0, KEYWORDS[i].0 as u16))
}

/// Builds the source position for a byte offset within `text`.
///
/// Columns count characters (1-based); the reference tracks U16 columns,
/// which coincide with byte columns for ASCII source. Multi-byte input
/// occurs only inside string/identifier bytes 128–255; column counts there
/// are byte counts (recorded divergence, benign for ASCII conformance).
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

    /// Keyword table matches the reference codes (spot checks across the
    /// range plus the count).
    #[test]
    fn keyword_codes_match_reference() {
        assert_eq!(keyword_from_name("include"), Some((Keyword::Include, 0)));
        assert_eq!(keyword_from_name("default"), Some((Keyword::Default, 24)));
        assert_eq!(keyword_from_name("lock"), Some((Keyword::Lock, 42)));
        assert_eq!(keyword_from_name("noargpop"), Some((Keyword::NoArgPop, 47)));
        assert_eq!(keyword_from_name("else"), Some((Keyword::Else, 7)));
        assert_eq!(KEYWORDS.len(), usize::from(KEYWORD_COUNT));
        assert_eq!(keyword_from_name("if"), Some((Keyword::If, 6)));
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
