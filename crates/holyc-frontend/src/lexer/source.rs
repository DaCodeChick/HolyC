// SPDX-License-Identifier: AGPL-3.0-only
//! The injectable source-stream stack (architecture §13.1).
//!
//! Frames are pushed for `#include` targets and — programmatically — for
//! `#define` expansion bodies and the deferred `#exe` stream block, so
//! embedders can inject source without touching the filesystem
//! (`docs/01-architecture.md` §13.1).
//!
//! Every non-empty text input ends at a `0x00` byte or true end: byte
//! `0x00` terminates input. Reading past the end of the top frame pops it
//! (returning to the including file); when no frames remain, reads yield
//! `0x00` (EOF).

use std::path::{Path, PathBuf};

use crate::diag::{FileId, Position};

/// One registered input (file content + name).
#[derive(Debug)]
pub struct SourceFile {
    /// Name as recorded for diagnostics (absolute path for real files,
    /// `<define NAME>` / `<inject>` style names for injected sources).
    pub name: String,
    /// Full content. A `0x00` byte terminates input; reads stop at the
    /// first `0x00` *or* the end.
    pub text: Vec<u8>,
}

/// One active frame on the stack.
#[derive(Debug)]
struct Frame {
    file: FileId,
    /// Byte cursor within the file content.
    cursor: usize,
    /// 1-based line counter.
    line: u32,
    /// Byte offset where the current line starts (for columns).
    line_start: usize,
    /// True when this frame is a `#define` expansion body.
    from_define: bool,
    /// Depth of the include chain that led here (for the depth guard).
    depth: usize,
    /// This frame's one-character pushback with its read position.
    ///
    /// The pending character is kept **per frame**, so a frame's terminator
    /// survives a nested `#include`/`#define` push and re-surfaces when the
    /// nested frame is exhausted.
    pushback: Option<(u8, Position)>,
}

/// The lexer's source stack: registered files plus the frame stack.
#[derive(Debug, Default)]
pub struct SourceStack {
    files: Vec<SourceFile>,
    frames: Vec<Frame>,
    /// Position of the character most recently returned by [`SourceStack::read_char`]
    /// (pushback-served reads report the pushback's recorded position). This is
    /// what [`SourceStack::pushback`] records for the character it stores, so a
    /// pushed-back character — including a newline, whose read already advanced
    /// the frame's line counter — re-surfaces at its true source position.
    last_read: Option<Position>,
    /// Where the input ended: the file and position of the last frame when the
    /// stack drained. Position bookkeeping after the final pop (the EOF token's
    /// span) would otherwise have no frame to read from.
    drained: Option<(FileId, Position)>,
    /// End position of the most recently popped frame, with its file: the
    /// position just past that frame's last character. A token whose
    /// terminator was read from an outer frame (its own frame popped mid-scan)
    /// uses this to keep its span inside the file holding the token's text.
    last_pop: Option<(FileId, Position)>,
}

impl SourceStack {
    /// Creates an empty stack.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a source and returns its file ID (does not push a frame).
    pub fn add_file(&mut self, name: impl Into<String>, text: Vec<u8>) -> FileId {
        let id = FileId(u32::try_from(self.files.len()).unwrap_or(u32::MAX));
        self.files.push(SourceFile {
            name: name.into(),
            text,
        });
        id
    }

    /// Pushes a frame reading `file` from offset 0 (`#include` semantics).
    ///
    /// A pending pushback belongs to the *previous* frame and stays with
    /// it: it re-surfaces when this frame is exhausted. Any recorded
    /// drained location is cleared: it described the *previous* stack's
    /// end, and a new frame makes it stale (post-drain bookkeeping must
    /// not attribute positions to the old input).
    pub fn push_frame(&mut self, file: FileId, from_define: bool, depth: usize) {
        self.drained = None;
        self.frames.push(Frame {
            file,
            cursor: 0,
            line: 1,
            line_start: 0,
            from_define,
            depth,
            pushback: None,
        });
    }

    /// Pops the top frame; returns whether a frame was popped.
    pub fn pop_frame(&mut self) -> bool {
        self.frames.pop().is_some()
    }

    /// Number of frames currently on the stack (the include stack depth;
    /// zero when no file is being read).
    #[must_use]
    pub fn depth(&self) -> usize {
        self.frames.len()
    }

    /// Whether the top frame is a `#define` expansion body.
    #[must_use]
    pub fn top_from_define(&self) -> bool {
        self.frames.last().is_some_and(|f| f.from_define)
    }

    /// Include depth of the top frame.
    #[must_use]
    pub fn top_depth(&self) -> usize {
        self.frames.last().map_or(0, |f| f.depth)
    }

    /// File ID and name of the top frame; `None` when the stack is empty
    /// or the top frame has no registered file.
    #[must_use]
    pub fn top_file(&self) -> Option<(FileId, &str)> {
        self.frames
            .last()
            .and_then(|f| self.file_of(f.file).map(|sf| (f.file, sf.name.as_str())))
    }

    /// The registered file a frame refers to. Frames always reference a
    /// registered file; a dangling id reads as "no file" rather than
    /// panicking.
    fn file_of(&self, id: FileId) -> Option<&SourceFile> {
        usize::try_from(id.0).ok().and_then(|i| self.files.get(i))
    }

    /// Line number at the current read position of the top frame.
    #[must_use]
    pub fn top_line(&self) -> u32 {
        self.frames.last().map_or(0, |f| f.line)
    }

    /// File ID for diagnostics at the current position (top frame; file 0
    /// when the stack is drained).
    #[must_use]
    pub fn current_file(&self) -> FileId {
        self.frames.last().map_or(FileId(0), |f| f.file)
    }

    /// Position (line, column 1-based) of the current read position in the
    /// top frame.
    #[must_use]
    pub fn position(&self) -> (u32, u32) {
        self.position_raw()
    }

    /// [`Self::position`] as a [`Position`]. With an empty stack this is the
    /// position where the input drained ([`Self::drained_location`]), or
    /// `{ line: 0, col: 1 }` for a never-populated stack.
    #[must_use]
    pub fn position_pos(&self) -> Position {
        if let Some((_, pos)) = self.drained {
            return pos;
        }
        let (line, col) = self.position_raw();
        Position { line, col }
    }

    /// Position of the character most recently returned by [`Self::read_char`]
    /// (the position [`Self::pushback`] records for it).
    #[must_use]
    pub fn last_read_pos(&self) -> Option<Position> {
        self.last_read
    }

    /// The recorded end of the most recently popped frame, when it belongs to
    /// `file`.
    ///
    /// Used to close spans whose terminating character was read from an outer
    /// frame: the token's text lives in the popped frame, so its exclusive end
    /// is that frame's end, not the outer frame's current position.
    #[must_use]
    pub fn last_pop_end(&self, file: FileId) -> Option<Position> {
        self.last_pop.filter(|(f, _)| *f == file).map(|(_, p)| p)
    }

    /// Where the input drained: the file and end position of the last frame
    /// popped to empty the stack, `None` while frames remain or none were
    /// ever pushed.
    #[must_use]
    pub const fn drained_location(&self) -> Option<(FileId, Position)> {
        self.drained
    }

    /// Position of the character most recently pushed back, or the current
    /// read position — the exclusive end of a token whose terminator was
    /// pushed back.
    #[must_use]
    pub fn peek_pos(&self) -> Position {
        match self.frames.last().and_then(|f| f.pushback.as_ref()) {
            Some((_, p)) => *p,
            None => self.position_pos(),
        }
    }

    fn position_raw(&self) -> (u32, u32) {
        match self.frames.last() {
            None => (0, 1),
            Some(f) => {
                let col = (f.cursor.saturating_sub(f.line_start) + 1) as u32;
                (f.line, col)
            }
        }
    }

    /// Position of the byte at `cursor` within a frame's line state (the
    /// position of the character the frame's next file read returns).
    const fn cursor_pos(line: u32, cursor: usize, line_start: usize) -> Position {
        Position {
            line,
            col: (cursor.saturating_sub(line_start) + 1) as u32,
        }
    }

    /// Reads the next byte, honoring pushback; `0x00` signals EOF (both a
    /// 0x00 byte in the input and end-of-stack).
    ///
    /// Pops frames when a file is exhausted, as on `#include` return; a
    /// fully drained stack yields `0x00`.
    pub fn read_char(&mut self) -> u8 {
        loop {
            let Some(frame) = self.frames.last_mut() else {
                return 0;
            };
            if let Some((b, pos)) = frame.pushback.take() {
                // The pushback carries the character's true position (see
                // `pushback`); record it as the last read.
                self.last_read = Some(pos);
                return b;
            }
            // Field-level lookup keeps the frame borrow disjoint from the
            // files borrow; a frame whose file is not registered reads as
            // exhausted.
            let next: Option<u8> = usize::try_from(frame.file.0)
                .ok()
                .and_then(|i| self.files.get(i))
                .filter(|f| frame.cursor < f.text.len() && f.text[frame.cursor] != 0)
                .map(|f| f.text[frame.cursor]);
            let Some(b) = next else {
                // End of this file: pop back to the includer. A single
                // remaining frame also pops cleanly and yields EOF; the
                // drained position is recorded so EOF-token spans resolve.
                let end = Self::cursor_pos(frame.line, frame.cursor, frame.line_start);
                let file = frame.file;
                self.last_pop = Some((file, end));
                self.frames.pop();
                if self.frames.is_empty() {
                    self.drained = Some((file, end));
                    return 0;
                }
                continue;
            };
            // Record the character's position *before* the cursor and line
            // counter advance (a '\n' read bumps the line, so the position
            // computed afterwards would be wrong).
            self.last_read = Some(Self::cursor_pos(frame.line, frame.cursor, frame.line_start));
            frame.cursor += 1;
            if b == b'\n' {
                frame.line += 1;
                frame.line_start = frame.cursor;
            }
            return b;
        }
    }

    /// Pushes one byte back into the top frame.
    ///
    /// The recorded re-read position is that of the character most recently
    /// returned by [`Self::read_char`] (which is what callers push back), so
    /// the character re-surfaces at its true position — including a newline
    /// or a character read after a frame pop. Only one byte of pushback
    /// exists; pushing twice overwrites. With no frames on the stack the byte
    /// is dropped (nothing can re-read it).
    pub fn pushback(&mut self, b: u8) {
        let Some(f) = self.frames.last() else { return };
        // Defensive fallback for a push without a preceding read: the
        // character would sit one position before the cursor.
        let pos = self.last_read.unwrap_or_else(|| Position {
            line: f.line,
            col: f.cursor.saturating_sub(f.line_start).max(1) as u32,
        });
        if let Some(f) = self.frames.last_mut() {
            f.pushback = Some((b, pos));
        }
    }

    /// Name of a registered file.
    #[must_use]
    pub fn file_name(&self, file: FileId) -> &str {
        self.files
            .get(usize::try_from(file.0).unwrap_or(usize::MAX))
            .map_or("<unknown>", |f| f.name.as_str())
    }

    /// All registered file names (diagnostics renderer input).
    #[must_use]
    pub fn file_names(&self) -> Vec<&str> {
        self.files.iter().map(|f| f.name.as_str()).collect()
    }

    /// Byte length of a file's content (0 for unknown).
    #[must_use]
    pub fn file_len(&self, file: FileId) -> usize {
        self.files
            .get(usize::try_from(file.0).unwrap_or(usize::MAX))
            .map_or(0, |f| f.text.len())
    }

    /// Byte offset of a source position within a registered file.
    ///
    /// Inverse of [`crate::lexer::position_of`]: lines are counted by `\n`,
    /// columns count bytes. Returns `None` when `line` is past the end of the
    /// file; an out-of-range column clamps to the line start.
    #[must_use]
    pub fn byte_offset_of(&self, file: FileId, pos: Position) -> Option<usize> {
        let text = self.file_text(file);
        let col = usize::try_from(pos.col)
            .unwrap_or(usize::MAX)
            .saturating_sub(1);
        if pos.line == 1 {
            return Some(col.min(text.len()));
        }
        // Walk to the start of `pos.line`: the byte after the last `\n`
        // before it.
        let mut line = 1;
        let mut prev_nl: Option<usize> = None;
        for (i, &b) in text.iter().enumerate() {
            if line == pos.line {
                break;
            }
            if b == b'\n' {
                line += 1;
                prev_nl = Some(i);
            }
        }
        if line != pos.line {
            return None;
        }
        let start = prev_nl.map_or(0, |p| p + 1);
        Some(start.saturating_add(col).min(text.len()))
    }

    /// The byte at a source position, if the position resolves within the
    /// file's content.
    #[must_use]
    pub fn char_at(&self, file: FileId, pos: Position) -> Option<u8> {
        let text = self.file_text(file);
        text.get(self.byte_offset_of(file, pos)?).copied()
    }

    /// Content of a registered file (for span-accurate diagnostics tooling
    /// and tests).
    #[must_use]
    pub fn file_text(&self, file: FileId) -> &[u8] {
        self.files
            .get(usize::try_from(file.0).unwrap_or(usize::MAX))
            .map_or([].as_slice(), |f| f.text.as_slice())
    }

    /// Resolves an `#include` name against the directory of the frame that
    /// issued the include (M1 models file-relative resolution only).
    ///
    /// Returns `None` when no frame is active (include from the root input
    /// with no directory context resolves against the plain name).
    pub fn resolve_include(&self, name: &str) -> PathBuf {
        let name_path = PathBuf::from(name);
        if name_path.is_absolute() {
            return name_path;
        }
        match self.top_file() {
            Some((file, _)) => {
                let dir = Path::new(self.file_name(file))
                    .parent()
                    .unwrap_or(Path::new(""))
                    .to_path_buf();
                if dir.as_os_str().is_empty() {
                    name_path
                } else {
                    dir.join(name_path)
                }
            }
            None => name_path,
        }
    }
}

/// Appends `.{ext}` when the file name has no extension dot.
///
/// Divergence `[P]`: the plain default extension from
/// [`crate::dialect::DialectSpec`] is appended; a `.Z` compressed-volume
/// suffix is a filesystem convention, not a language feature, and is never
/// appended. "Has an extension" = a `.` in the final path component.
#[must_use]
pub fn ext_dft(name: &str, ext: &str) -> String {
    let basename = name.rsplit(['/']).next().unwrap_or(name);
    if basename.contains('.') {
        name.to_string()
    } else {
        format!("{name}.{ext}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frame pops return to the includer; a drained stack yields 0x00.
    #[test]
    fn include_stack_returns() {
        let mut s = SourceStack::new();
        let a = s.add_file("a.hc", b"AB".to_vec());
        let b = s.add_file("b.hc", b"XY".to_vec());
        s.push_frame(a, false, 0);
        s.push_frame(b, false, 1);
        assert_eq!(s.read_char(), b'X');
        assert_eq!(s.read_char(), b'Y');
        // b exhausted -> pops back to a
        assert_eq!(s.read_char(), b'A');
        assert_eq!(s.read_char(), b'B');
        assert_eq!(s.read_char(), 0);
        assert_eq!(s.depth(), 0);
    }

    /// Pushback works one byte deep.
    #[test]
    fn pushback_single_byte() {
        let mut s = SourceStack::new();
        let a = s.add_file("a.hc", b"xy".to_vec());
        s.push_frame(a, false, 0);
        assert_eq!(s.read_char(), b'x');
        s.pushback(b'x');
        assert_eq!(s.read_char(), b'x');
        assert_eq!(s.read_char(), b'y');
    }

    /// A 0x00 byte acts as EOF mid-file.
    #[test]
    fn nul_is_eof() {
        let mut s = SourceStack::new();
        let a = s.add_file("a.hc", b"ab\0cd".to_vec());
        s.push_frame(a, false, 0);
        assert_eq!(s.read_char(), b'a');
        assert_eq!(s.read_char(), b'b');
        assert_eq!(s.read_char(), 0);
    }

    /// A source-stack reuse sequence (push → drain → push) clears the
    /// stale drained location: after draining `a`, pushing `b` must not
    /// leave `a`'s end recorded as the drain point — only reading `b` to
    /// its end records `b`'s end.
    #[test]
    fn drained_cleared_on_push_after_drain() {
        let mut s = SourceStack::new();
        let a = s.add_file("a.hc", b"1;".to_vec());
        let b = s.add_file("b.hc", b"42;".to_vec());
        s.push_frame(a, false, 0);
        while s.read_char() != 0 {}
        assert_eq!(
            s.drained_location(),
            Some((a, Position { line: 1, col: 3 })),
            "drain records a's end"
        );
        // Reuse: a new frame after the drain.
        s.push_frame(b, false, 0);
        assert_eq!(
            s.drained_location(),
            None,
            "the drained location must not survive into the new stack generation"
        );
        assert_eq!(s.read_char(), b'4');
        assert_eq!(s.read_char(), b'2');
        assert_eq!(s.read_char(), b';');
        assert_eq!(s.read_char(), 0);
        assert_eq!(
            s.drained_location(),
            Some((b, Position { line: 1, col: 4 })),
            "draining b records b's end"
        );
    }

    /// `ext_dft` appends only when the basename has no dot.
    #[test]
    fn ext_default_rule() {
        assert_eq!(ext_dft("Foo", "HC"), "Foo.HC");
        assert_eq!(ext_dft("Foo.HC", "HC"), "Foo.HC");
        assert_eq!(ext_dft("dir.NoDot/File", "HC"), "dir.NoDot/File.HC");
        assert_eq!(ext_dft("dir/File.txt", "HC"), "dir/File.txt");
    }
}
