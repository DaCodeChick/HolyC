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
    /// it: it re-surfaces when this frame is exhausted.
    pub fn push_frame(&mut self, file: FileId, from_define: bool, depth: usize) {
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

    /// Pops the top frame (reference `LexFilePop`); returns whether a frame
    /// was popped.
    pub fn pop_frame(&mut self) -> bool {
        self.frames.pop().is_some()
    }

    /// Number of frames currently on the stack (reference: the include
    /// stack length; `LexFilePush` starts `file_idx` at -1 → empty = -1).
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

    /// [`Self::position`] as a [`Position`].
    #[must_use]
    pub fn position_pos(&self) -> Position {
        let (line, col) = self.position_raw();
        Position { line, col }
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

    /// Reads the next byte, honoring pushback; `0x00` signals EOF (both the
    /// reference's byte-0 EOF and end-of-stack).
    ///
    /// Pops frames when a file is exhausted, as on `#include` return; a
    /// fully drained stack yields `0x00`.
    pub fn read_char(&mut self) -> u8 {
        loop {
            let Some(frame) = self.frames.last_mut() else {
                return 0;
            };
            if let Some((b, _)) = frame.pushback.take() {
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
                // remaining frame also pops cleanly and yields EOF.
                self.frames.pop();
                if self.frames.is_empty() {
                    return 0;
                }
                continue;
            };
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
    /// Only one byte of pushback exists; pushing twice overwrites. With no
    /// frames on the stack the byte is dropped (nothing can re-read it).
    pub fn pushback(&mut self, b: u8) {
        // The pushed-back character sits one position before the cursor;
        // record where it will be re-read from.
        let pos = match self.frames.last() {
            Some(f) => Position {
                line: f.line,
                col: f.cursor.saturating_sub(f.line_start).max(1) as u32,
            },
            None => return,
        };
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

    /// Content of a registered file (for span-accurate diagnostics tooling
    /// and tests).
    #[must_use]
    pub fn file_text(&self, file: FileId) -> &[u8] {
        self.files
            .get(usize::try_from(file.0).unwrap_or(usize::MAX))
            .map_or([].as_slice(), |f| f.text.as_slice())
    }

    /// Resolves an `#include` name against the directory of the frame that
    /// issued the include (reference: `FileNameAbs` relative to the current
    /// `Cd` directory; M1 models file-relative resolution only).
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

    /// A 0x00 byte acts as EOF mid-file (reference `case 0:`).
    #[test]
    fn nul_is_eof() {
        let mut s = SourceStack::new();
        let a = s.add_file("a.hc", b"ab\0cd".to_vec());
        s.push_frame(a, false, 0);
        assert_eq!(s.read_char(), b'a');
        assert_eq!(s.read_char(), b'b');
        assert_eq!(s.read_char(), 0);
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
