// SPDX-License-Identifier: AGPL-3.0-only
//! Source locations.

/// Identifies a compilation input file.
///
/// The frontend assigns file IDs when opening inputs (`#include`d files get
/// their own IDs); ID 0 is conventionally the primary input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FileId(pub u32);

/// A 1-based line/column position.
///
/// 1-based to match the reference compiler's human-readable diagnostics
/// (`LexExcept` appends line/column context, `Compiler/Lex.HC`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    /// 1-based line number.
    pub line: u32,
    /// 1-based column number (in bytes; the language is byte-oriented —
    /// HolyC source is not required to be valid UTF-8 beyond lexer rules).
    pub col: u32,
}

/// A half-open source range `[start, end)` within one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// The file the span points into.
    pub file: FileId,
    /// First character of the range.
    pub start: Position,
    /// One past the last character of the range.
    pub end: Position,
}

impl Span {
    /// A single-character span at `pos` in `file`.
    #[must_use]
    pub fn point(file: FileId, pos: Position) -> Span {
        Span {
            file,
            start: pos,
            end: Position {
                line: pos.line,
                col: pos.col + 1,
            },
        }
    }
}
