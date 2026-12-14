// SPDX-License-Identifier: AGPL-3.0-only
//! F2/F5 regression suite: `#define` body-vs-function-like distinction and
//! string-escape conformance.
//!
//! F2: the project decision to reject function-like macros while accepting
//! parenthesized value macros is preserved. The distinguishing rule is
//! *original source adjacency*: `name` followed immediately by `(` (no
//! whitespace) is function-like syntax and is rejected; whitespace
//! separates the name from a replacement body, so `#define P (1+2)` is a
//! value macro. The decision must not be (and is not) re-derived from the
//! trimmed replacement text.
//!
//! F5: the undocumented `\$` string-escape extension is removed. `\$`
//! follows the unknown-escape behavior — the backslash is preserved and the
//! escaped character re-enters the scan as ordinary content — which is
//! observably distinct from the documented `\d` (dollar) escape.

use holyc_frontend::diag::DiagId;
use holyc_frontend::dialect::CompilerOptions;
use holyc_frontend::lexer::{Lexer, Token, TokenKind};

/// Lexes `src` and returns (tokens, defines, diagnostics ids).
fn lex(src: &str) -> (Vec<Token>, Vec<String>, Vec<DiagId>) {
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("t.hc", src);
    let toks: Vec<Token> = lx.token_names().collect();
    let ids = lx.diagnostics().iter().map(|d| d.id).collect();
    (
        toks,
        lx.define_names().into_iter().map(String::from).collect(),
        ids,
    )
}

/// The replacement body of the first token stream produced by expanding
/// `macro` once (lexes `macro` and returns the token kind names).
fn expansion(macro_name: &str, body: &str) -> Vec<String> {
    let src = format!("#define {macro_name} {body}\n{macro_name}\n");
    let (toks, _, ids) = &lex(&src);
    assert!(ids.is_empty(), "clean expansion expected, got {ids:?}");
    // Drop the trailing newline token stream: the expansion is the whole
    // token stream here.
    toks.iter()
        .map(|t| t.kind.dump_name().to_string())
        .collect()
}

// ---------------------------------------------------------------------------
// F2: parenthesized value macros are accepted; function-like forms rejected.
// ---------------------------------------------------------------------------

/// A parenthesized *numeric* body is a value macro and expands.
#[test]
fn parenthesized_numeric_body_accepted() {
    let (_, defines, ids) = lex("#define P (1+2)\n");
    assert_eq!(ids, Vec::<DiagId>::new());
    assert_eq!(defines, ["P"]);
    assert_eq!(
        expansion("P", "(1+2)"),
        ["PUNCT", "I64", "PUNCT", "I64", "PUNCT"]
    );
}

/// A parenthesized *identifier* body is a value macro and expands.
#[test]
fn parenthesized_identifier_body_accepted() {
    let (_, defines, ids) = lex("#define N (foo)\n");
    assert_eq!(ids, Vec::<DiagId>::new());
    assert_eq!(defines, ["N"]);
    assert_eq!(expansion("N", "(foo)"), ["PUNCT", "IDENT", "PUNCT"]);
}

/// A *compound* body (parenthesized, mixed tokens) is a value macro and
/// expands token-for-token.
#[test]
fn parenthesized_compound_body_accepted() {
    let (_, defines, ids) = lex("#define BOX ((a) + (b))\n");
    assert_eq!(ids, Vec::<DiagId>::new());
    assert_eq!(defines, ["BOX"]);
    assert_eq!(
        expansion("BOX", "((a) + (b))"),
        [
            "PUNCT", "PUNCT", "IDENT", "PUNCT", "PUNCT", "PUNCT", "IDENT", "PUNCT", "PUNCT",
        ]
    );
}

/// Whitespace between name and `(` makes the parenthesized text a
/// *replacement body*, not function-like syntax — the adjacency rule keyed
/// on the original source, not on the trimmed body.
#[test]
fn whitespace_before_paren_is_a_value_macro() {
    let (_, defines, ids) = lex("#define P (1+2)\n");
    assert_eq!(
        ids,
        Vec::<DiagId>::new(),
        "whitespace separates name from body"
    );
    assert_eq!(defines, ["P"]);
}

/// Function-like forms are rejected: `name(` with immediate adjacency,
/// regardless of what the body looks like.
#[test]
fn function_like_forms_rejected() {
    for src in [
        "#define SQ(x) ((x)*(x))\n", // classic function-like
        "#define P(1+2)\n",          // adjacency wins over body shape
        "#define V()\n",             // empty parameter list
        "#define SQ((x))\n",         // parenthesized parameter
    ] {
        let (_, defines, ids) = lex(src);
        assert_eq!(ids, [DiagId::FunctionMacroDefine], "must reject {src:?}");
        assert!(
            defines.is_empty(),
            "rejected macro must not be defined: {src:?}"
        );
    }
}

/// The rejection diagnostic carries the span of the offending `(` — the
/// adjacency evidence in the original source.
#[test]
fn function_like_rejection_span_is_the_paren() {
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("t.hc", "#define SQ(x) ((x)*(x))\n");
    let _: Vec<Token> = lx.token_names().collect();
    let d = &lx.diagnostics()[0];
    assert_eq!(d.id, DiagId::FunctionMacroDefine);
    let s = d.span.expect("span");
    // `(` is column 11 of `#define SQ(x)`.
    assert_eq!((s.start.line, s.start.col), (1, 11));
    assert_eq!(s.end.col, s.start.col + 1);
}

// ---------------------------------------------------------------------------
// F5: string escapes — documented `\d`, removed `\$`, unknown escapes.
// ---------------------------------------------------------------------------

/// Content of the single string literal in `src`.
fn str_content(src: &str) -> String {
    let (toks, _, ids) = lex(src);
    assert!(ids.is_empty(), "clean lex expected, got {ids:?}");
    match &toks[0].kind {
        TokenKind::Str(s) => s.to_string(),
        k => panic!("expected STR, got {k:?}"),
    }
}

/// The documented `\d` escape produces `$` (HC-LEX string escapes).
#[test]
fn documented_d_escape() {
    assert_eq!(str_content(r#""\d""#), "$");
    assert_eq!(str_content(r#""a\db""#), "a$b");
}

/// The removed `\$` extension: unknown-escape behavior — the backslash is
/// preserved and `$` re-enters the scan as ordinary content. Distinguishes
/// observably from `\d` (golden regression).
#[test]
fn dollar_escape_follows_unknown_escape_behavior() {
    // `\$` keeps BOTH characters: backslash preserved, `$` ordinary; and
    // likewise a preceding unknown escape `\a`.
    assert_eq!(str_content(r#""\a\$b""#), "\\a\\$b");
    assert_eq!(str_content(r#""\$""#), "\\$");
    // Distinct from `\d`: one character, no backslash.
    assert_eq!(str_content(r#""\d""#), "$");
    assert_ne!(str_content(r#""\$""#), str_content(r#""\d""#));
}

/// Other unknown escapes preserve the backslash identically (the rule is
/// uniform, not `$`-specific).
#[test]
fn unknown_escapes_preserve_backslash() {
    assert_eq!(str_content(r#""\q""#), "\\q");
    assert_eq!(str_content(r#""\k""#), "\\k");
}

/// Documented escapes are unaffected by the removal: `\\`, `\"`, `\n`,
/// `\r`, `\t`, `\0`, `\'`, `` \` ``, `\xHH`.
#[test]
fn documented_escapes_unaffected() {
    assert_eq!(str_content(r#""\\\""#), "\\\"");
    assert_eq!(str_content(r#""\n\r\t""#), "\n\r\t");
    assert_eq!(str_content(r#""\x41""#), "A");
    assert_eq!(str_content(r#""\0""#), "\0");
}

// ---------------------------------------------------------------------------
// #help_index continuation handling (additional observation).
// ---------------------------------------------------------------------------

/// `#help_index` string concatenation: `\`-continued strings concatenate
/// into one help entry; the directive emits no tokens.
#[test]
fn help_index_continuation_chain() {
    // Backslash immediately after the closing quote (reference adjacency):
    // "a" + "b" + "c" concatenate across continuations.
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("t.hc", "#help_index \"a\"\\\n \"b\"\\\n \"c\"\n7;\n");
    let toks: Vec<Token> = lx.token_names().collect();
    assert_eq!(
        toks.iter().map(|t| t.kind.dump_name()).collect::<Vec<_>>(),
        ["I64", "PUNCT"],
        "the directive must not emit its strings as tokens"
    );
    let entries = lx.help().help_index.clone();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].1, "abc");
}

/// After `\`, a *non-string* token does not concatenate but is not lost:
/// it re-enters the token stream.
#[test]
fn help_index_continuation_non_string_token_preserved() {
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("t.hc", "#help_index \"a\"\\ 5\n7;\n");
    let toks: Vec<Token> = lx.token_names().collect();
    // The `5` must survive: directive, then 5, then 7, then `;`.
    assert_eq!(
        toks.iter().map(|t| t.kind.dump_name()).collect::<Vec<_>>(),
        ["I64", "I64", "PUNCT"]
    );
    match &toks[0].kind {
        TokenKind::I64(v) => assert_eq!(*v, 5),
        k => panic!("expected I64, got {k:?}"),
    }
    assert_eq!(lx.help().help_index[0].1, "a");
}

/// Strings on one line without a `\` continuation are separate arguments —
/// only the first becomes the help entry, and the rest are ordinary tokens.
#[test]
fn help_index_uncontinued_strings_are_tokens() {
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("t.hc", "#help_index \"a\" \"b\"\n7;\n");
    let toks: Vec<Token> = lx.token_names().collect();
    assert_eq!(
        toks.iter().map(|t| t.kind.dump_name()).collect::<Vec<_>>(),
        ["STR", "I64", "PUNCT"]
    );
    assert_eq!(lx.help().help_index[0].1, "a");
}

/// The help entry carries the source file identity of the directive.
#[test]
fn help_index_records_file() {
    let (_, _, ids) = lex("#help_index \"only\"\n");
    assert_eq!(ids, Vec::<DiagId>::new());
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("unit.hc", "#help_index \"only\"\n");
    let _: Vec<Token> = lx.token_names().collect();
    let (file, text) = &lx.help().help_index[0];
    assert_eq!(*text, "only");
    assert_eq!(lx.source().file_name(*file), "unit.hc");
}
