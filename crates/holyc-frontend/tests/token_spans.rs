// SPDX-License-Identifier: AGPL-3.0-only
//! F1/F8 regression suite: complete, pushback-aware token spans.
//!
//! Every expected position in this file is established **independently** by
//! hand from the source text (never by regenerating a snapshot):
//!
//! - lines are 1-based and reset per physical line; columns are 1-based
//!   byte offsets within the line;
//! - a token's `start` is the byte position of its first character and its
//!   `end` is the *exclusive* position just past its last character, so for
//!   adjacent tokens `prev.end == next.start` (complete coverage, no gaps);
//! - a newline character itself belongs to no token: it advances the line and
//!   resets the column for the next token;
//! - the EOF token is a point span at the drained location (just past the
//!   last character of the last frame).
//!
//! Spans must survive the paths that historically broke them: single-slot
//! pushback (every token terminator), newlines (whose read advances the line
//! counter before the following token is scanned), `#define` body frames,
//! `#include` file frames (including a frame that ends without a trailing
//! newline), and end-of-input with and without a trailing newline.

use std::collections::HashMap;
use std::path::Path;

use holyc_frontend::diag::{Arg, DiagId, DiagnosticClass, FileId, Position, Severity};
use holyc_frontend::dialect::CompilerOptions;
use holyc_frontend::lexer::{Lexer, Token, TokenKind};

/// One lexed token reduced to `(span, kind-name)` for assertion.
type Spanned = ((u32, u32), (u32, u32), String);

/// Lexes `src` as `name` and returns every token including the final EOF
/// token, as `((start line, start col), (end line, end col), kind name)`.
fn lex_spans(name: &str, src: &str) -> (Lexer, Vec<Spanned>) {
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source(name, src);
    let mut out = Vec::new();
    loop {
        let t: Token = lx.next_token();
        let is_eof = t.kind == TokenKind::Eof;
        out.push(reduce(&t));
        if is_eof {
            break;
        }
    }
    (lx, out)
}

/// Renders one token: start point, end point, kind name.
fn reduce(t: &Token) -> Spanned {
    let s = &t.span;
    (
        (s.start.line, s.start.col),
        (s.end.line, s.end.col),
        t.kind.dump_name().to_string(),
    )
}

/// Adjacent punctuation: maximal munch, exact adjacency (`prev.end ==
/// next.start`), and correct EOF placement.
#[test]
fn punctuation_adjacency() {
    // "a++b": a | ++ | b — the `+` terminators are pushback-served.
    let (_, toks) = lex_spans("t.hc", "a++b");
    assert_eq!(
        toks,
        [
            ((1, 1), (1, 2), "IDENT".into()),
            ((1, 2), (1, 4), "PUNCT".into()),
            ((1, 4), (1, 5), "IDENT".into()),
            ((1, 5), (1, 5), "EOF".into()),
        ]
    );
    // "x=-1": `=` must not merge with the unary `-`.
    let (_, toks) = lex_spans("t.hc", "x=-1");
    assert_eq!(
        toks,
        [
            ((1, 1), (1, 2), "IDENT".into()),
            ((1, 2), (1, 3), "PUNCT".into()),
            ((1, 3), (1, 4), "PUNCT".into()),
            ((1, 4), (1, 5), "I64".into()),
            ((1, 5), (1, 5), "EOF".into()),
        ]
    );
    // "a<<=b": three-character operator wins over `<` + `<=`.
    let (_, toks) = lex_spans("t.hc", "a<<=b");
    assert_eq!(
        toks,
        [
            ((1, 1), (1, 2), "IDENT".into()),
            ((1, 2), (1, 5), "PUNCT".into()),
            ((1, 5), (1, 6), "IDENT".into()),
            ((1, 6), (1, 6), "EOF".into()),
        ]
    );
    // "p->q": arrow is two columns, not a `-` followed by `>`.
    let (_, toks) = lex_spans("t.hc", "p->q");
    assert_eq!(
        toks,
        [
            ((1, 1), (1, 2), "IDENT".into()),
            ((1, 2), (1, 4), "PUNCT".into()),
            ((1, 4), (1, 5), "IDENT".into()),
            ((1, 5), (1, 5), "EOF".into()),
        ]
    );
    // Explicit adjacency check for every pair above: adjacent tokens share
    // the boundary column (prev.end == next.start).
    for src in ["a++b", "x=-1", "a<<=b", "p->q"] {
        let (_, toks) = lex_spans("t.hc", src);
        for w in toks.windows(2) {
            assert_eq!(w[0].1, w[1].0, "adjacency in {src:?}");
        }
    }
}

/// Coverage invariant: token spans never overlap and never go backwards —
/// for every adjacent pair, `prev.end <= next.start` (strictly equal when
/// the tokens are adjacent in the source, as asserted in
/// `punctuation_adjacency`); the first token starts at (1, 1).
#[test]
fn coverage_is_monotonic() {
    let src = "if(x<=y){a+=1;else b--;}";
    let (_, toks) = lex_spans("t.hc", src);
    assert_eq!(((toks[0].0.0), (toks[0].0.1)), (1, 1));
    for w in toks.windows(2) {
        assert!(
            w[0].1 <= w[1].0,
            "overlap between {:?} {:?} and {:?} {:?}",
            w[0].2,
            w[0].1,
            w[1].2,
            w[1].0
        );
    }
    // The same source without whitespace is exactly gapless.
    let (_, toks) = lex_spans("t.hc", "if(x<=y){a+=1;elseb--;}");
    for w in toks.windows(2) {
        assert_eq!(w[0].1, w[1].0, "gap between {:?} and {:?}", w[0].2, w[1].2);
    }
}

/// Whitespace and newlines: the column restarts per line and the token
/// after an indented newline sits at its true column.
#[test]
fn newlines_and_indentation() {
    // "ab\n  cd": second identifier starts at line 2, column 3 (two spaces).
    let (_, toks) = lex_spans("t.hc", "ab\n  cd");
    assert_eq!(
        toks,
        [
            ((1, 1), (1, 3), "IDENT".into()),
            ((2, 3), (2, 5), "IDENT".into()),
            ((2, 5), (2, 5), "EOF".into()),
        ]
    );
    // A trailing newline moves the drained EOF point to the next line.
    let (_, toks) = lex_spans("t.hc", "ab\n  cd\n");
    assert_eq!(toks.last().unwrap(), &((3, 1), (3, 1), "EOF".into()));
}

/// EOF placement with and without a trailing newline.
#[test]
fn eof_point() {
    // No trailing newline: EOF is the point just past `;` on line 1.
    let (_, toks) = lex_spans("t.hc", "1;");
    assert_eq!(
        toks,
        [
            ((1, 1), (1, 2), "I64".into()),
            ((1, 2), (1, 3), "PUNCT".into()),
            ((1, 3), (1, 3), "EOF".into()),
        ]
    );
    // Empty input: a single EOF point at (1, 1).
    let (_, toks) = lex_spans("t.hc", "");
    assert_eq!(toks, [((1, 1), (1, 1), "EOF".into())]);
}

/// Span endpoints map back to exact byte offsets: for every token, the byte
/// slice `[byte_offset_of(start), byte_offset_of(end))` equals the token's
/// source text. Multi-byte UTF-8 inside a string literal exercises the
/// byte-vs-character distinction.
#[test]
fn byte_offsets_round_trip() {
    let src = "s=\"\u{e9}\";"; // s = "é";  — é is two UTF-8 bytes
    let (mut lx, toks) = lex_spans("t.hc", src);
    // s | = | "é" | ; | EOF
    let expected_text = ["s", "=", "\"\u{e9}\"", ";"];
    assert_eq!(toks.len(), expected_text.len() + 1);
    for (t, want) in toks.iter().zip(expected_text) {
        let file = FileId(0);
        let start = Position {
            line: t.0.0,
            col: t.0.1,
        };
        let end = Position {
            line: t.1.0,
            col: t.1.1,
        };
        let so = lx.source().byte_offset_of(file, start).expect("start");
        let eo = lx.source().byte_offset_of(file, end).expect("end");
        let text = std::str::from_utf8(&lx.source().file_text(file)[so..eo]).unwrap();
        assert_eq!(text, want, "token {:?} byte round-trip", t.2);
    }
    // The multi-byte string literal spans columns 3..7 (4 bytes: quote,
    // two-byte é, quote), proving columns count bytes, not characters.
    assert_eq!(toks[2], ((1, 3), (1, 7), "STR".into()));
    let _ = &mut lx;
}

/// `#define` body expansion: the expanded token's span lives inside the
/// `<define …>` frame at the body's own coordinates; the token after the
/// expansion resumes correct coordinates in the includer.
#[test]
fn macro_expansion_spans() {
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("t.hc", "#define X 42\nX;");
    let toks: Vec<Token> = lx.token_names().collect();
    assert_eq!(toks.len(), 2);
    // Body "42" occupies columns 1..3 of the define frame. The terminating
    // `;` was read from the outer frame after the body frame popped; the
    // span must stay inside the frame holding the token text.
    let body = toks[0].span;
    assert_eq!(
        (body.start.line, body.start.col, body.end.line, body.end.col),
        (1, 1, 1, 3)
    );
    assert_eq!(lx.source().file_name(body.file), "<define X>");
    // `;` on line 2, column 2 of the original source.
    let semi = &toks[1].span;
    assert_eq!(
        (semi.start.line, semi.start.col, semi.end.line, semi.end.col),
        (2, 2, 2, 3)
    );
    assert_eq!(lx.source().file_name(semi.file), "t.hc");
    // EOF is the drained point in the outer file.
    let eof = lx.next_token();
    assert_eq!(
        (eof.span.start.line, eof.span.start.col),
        (2, 3),
        "EOF at drained location"
    );
    assert_eq!(lx.source().file_name(eof.span.file), "t.hc");
}

/// `#include` boundaries: tokens inside the included file carry the included
/// file's identity and coordinates, including when the included file ends
/// *without* a trailing newline (the pop happens mid-token-scanning).
#[test]
fn include_boundary_spans() {
    let mut lx = Lexer::new(CompilerOptions::default());
    let files: HashMap<String, Vec<u8>> = [("inc.HC".to_string(), b"42".to_vec())]
        .into_iter()
        .collect();
    lx.set_file_reader(Box::new(move |path: &Path| {
        files.get(&path.to_string_lossy().into_owned()).cloned()
    }));
    lx.push_str_source("main.hc", "#include \"inc\"\n7;");
    let toks: Vec<Token> = lx.token_names().collect();
    assert_eq!(toks.len(), 3);
    // `42` from inc.HC: entire (no trailing newline) frame.
    let a = &toks[0].span;
    assert_eq!(lx.source().file_name(a.file), "inc.HC");
    assert_eq!(
        (a.start.line, a.start.col, a.end.line, a.end.col),
        (1, 1, 1, 3)
    );
    // `7` and `;` resume on line 2 of main.hc.
    let b = &toks[1].span;
    assert_eq!(lx.source().file_name(b.file), "main.hc");
    assert_eq!((b.start.line, b.start.col), (2, 1));
    let c = &toks[2].span;
    assert_eq!(
        (c.start.line, c.start.col, c.end.line, c.end.col),
        (2, 2, 2, 3)
    );
    // EOF drains to main.hc just past `;`.
    let eof = lx.next_token();
    assert_eq!(lx.source().file_name(eof.span.file), "main.hc");
    assert_eq!((eof.span.start.line, eof.span.start.col), (2, 3));
}

/// Diagnostic spans and identities on the lexer side: each condition's
/// identity, severity, class, arguments, and span (all hand-derived).
#[test]
fn diagnostic_identity_condition_severity_span() {
    // Char-constant overflow: detection point at the ninth content
    // character (column 10), one-column point span.
    let (_, lx) = {
        let mut lx = Lexer::new(CompilerOptions::default());
        lx.push_str_source("t.hc", "'abcdefghi'");
        let _: Vec<Token> = lx.token_names().collect();
        ((), lx)
    };
    let d = &lx.diagnostics()[0];
    assert_eq!(d.id, DiagId::CharConstTooLong);
    assert_eq!(d.severity(), Severity::Error);
    assert_eq!(d.class(), DiagnosticClass::Language);
    let s = d.span.expect("span");
    assert_eq!(
        (s.start.line, s.start.col, s.end.line, s.end.col),
        (1, 10, 1, 11)
    );

    // Undefined identifier in a constant expression: typed
    // undefined-identifier condition carrying the name, span covering the
    // identifier exactly (`NOPE` at columns 5..9 of `#if NOPE`).
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("t.hc", "#if NOPE\n1\n#endif");
    let _: Vec<Token> = lx.token_names().collect();
    let d = &lx.diagnostics()[0];
    assert_eq!(d.id, DiagId::UndefinedIdentifier);
    assert_eq!(d.args, [Arg::Text("NOPE".into())]);
    assert_eq!(d.severity(), Severity::Error);
    let s = d.span.expect("span");
    assert_eq!(
        (s.start.line, s.start.col, s.end.line, s.end.col),
        (1, 5, 1, 9)
    );

    // Unknown `sizeof` subject in a constant expression: the expected-type
    // condition carrying the name, span covering the subject exactly
    // (`NOSUCH` at columns 12..18 of `#if sizeof NOSUCH`).
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("t.hc", "#if sizeof NOSUCH\n1\n#endif");
    let _: Vec<Token> = lx.token_names().collect();
    let d = &lx.diagnostics()[0];
    assert_eq!(d.id, DiagId::ExpectedType);
    assert_eq!(d.args, [Arg::Text("NOSUCH".into())]);
    assert_eq!(d.severity(), Severity::Error);
    let s = d.span.expect("span");
    assert_eq!(
        (s.start.line, s.start.col, s.end.line, s.end.col),
        (1, 12, 1, 18)
    );

    // Function-macro `#define` rejection: C-class? No — Language class; the
    // span covers the offending `(` (column 11 of `#define SQ(x)`).
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("t.hc", "#define SQ(x) ((x)*(x))\n");
    let _: Vec<Token> = lx.token_names().collect();
    let d = &lx.diagnostics()[0];
    assert_eq!(d.id, DiagId::FunctionMacroDefine);
    assert_eq!(d.severity(), Severity::Error);
    let s = d.span.expect("span");
    assert_eq!(
        (s.start.line, s.start.col, s.end.line, s.end.col),
        (1, 11, 1, 12)
    );

    // Include failure: C-class compiler diagnostic carrying the resolved
    // target name, span at the `#include` directive position.
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.set_file_reader(Box::new(|_| None));
    lx.push_str_source("main.hc", "#include \"nope\"\n");
    let _: Vec<Token> = lx.token_names().collect();
    let d = &lx.diagnostics()[0];
    assert_eq!(d.id, DiagId::IncludeOpen);
    assert_eq!(d.class(), DiagnosticClass::Compiler);
    assert_eq!(d.severity(), Severity::Error);
    assert_eq!(d.args, [Arg::Text("nope.HC".into())]);
    assert!(d.span.is_some());
}

/// Parser-side diagnostic spans flow from complete token spans: a missing
/// semicolon is reported at the offending token that followed.
#[test]
fn parser_diagnostic_span_uses_token_span() {
    use holyc_frontend::parser::Parser;
    let mut lx = Lexer::new(CompilerOptions::default());
    // `I64 x = 1` with no `;`: the diagnostic points at the next token,
    // line 2 column 1 (a point span at the unexpected token).
    lx.push_str_source("t.hc", "I64 x = 1\nI64 y = 2;");
    {
        let mut p = Parser::new(&mut lx);
        let _ = p.parse_unit();
    }
    let d = lx
        .diagnostics()
        .iter()
        .find(|d| d.id == DiagId::MissingSemi)
        .expect("MissingSemi");
    let s = d.span.expect("span");
    assert_eq!(
        (s.start.line, s.start.col, s.end.line, s.end.col),
        (2, 1, 2, 1)
    );
}
