// SPDX-License-Identifier: AGPL-3.0-only
//! HC-LEX-01…31 golden token-stream tests (`docs/04-roadmap.md` M1 gate).
//!
//! Each test cites its corpus ID from `research/holyc/conformance/01-lexical.md`
//! and asserts the exact token stream (dump form without the `line:col `
//! prefix). Where the corpus describes DolDoc (`.DD`) machinery that M1
//! defers, the test asserts the plain-text behavior and says so — deferred
//! halves are recorded in `research/notes/m1-implementation.md`, never faked.

use holyc_frontend::dialect::{CompileMode, CompilerOptions};
use holyc_frontend::lexer::{Lexer, builtin_type_size};

/// Golden form of the full token stream of `src` (dump strings without the
/// `line:col ` prefix, space-separated).
fn gold(src: &str) -> String {
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("gold.hc", src);
    lx.token_names()
        .map(|t| {
            let d = t.dump();
            d[d.find(' ').expect("dump has kind") + 1..].to_string()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Golden form over raw bytes (for 128–255 identifier bytes that are not
/// valid UTF-8).
fn gold_bytes(src: &[u8]) -> String {
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_source("gold.hc", src.to_vec());
    lx.token_names()
        .map(|t| {
            let d = t.dump();
            d[d.find(' ').expect("dump has kind") + 1..].to_string()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------------------------------------------------------------------------
// HC-LEX-01/02 — source forms (plain text vs DolDoc).
// ---------------------------------------------------------------------------

#[test]
fn hc_lex_01_plain_text_source() {
    // HC-LEX-01: plain text source. The `.DD` doc-mode walk is deferred at
    // M1 (recorded); plain text is the operative half for the M1 gate.
    assert_eq!(
        gold("U0 F() { return; }"),
        "IDENT(U0) IDENT(F) PUNCT(() PUNCT()) PUNCT({) IDENT(return) PUNCT(;) PUNCT(})"
    );
}

#[test]
fn hc_lex_02_doc_mode_deferred() {
    // HC-LEX-02: doc-mode entry-type filtering — deferred with the `.DD`
    // reader. The plain-text stream is unaffected by doc machinery, so the
    // golden is the plain-text token stream (honest partial coverage).
    assert_eq!(gold("a+b"), "IDENT(a) PUNCT(+) IDENT(b)");
}

// ---------------------------------------------------------------------------
// HC-LEX-03/04/05 — white space and non-EOL classes.
// ---------------------------------------------------------------------------

#[test]
fn hc_lex_03_whitespace_set() {
    // HC-LEX-03: {0x20, 0x09, 0x0a, 0x0d, 0x1f} separate tokens; 0x0b/0x0c
    // are NOT white space (they are unlexable bytes: skipped silently —
    // recorded divergence, the reference has no default case).
    assert_eq!(gold("a\x20b"), "IDENT(a) IDENT(b)");
    assert_eq!(gold("a\tb"), "IDENT(a) IDENT(b)");
    assert_eq!(gold("a\nb"), "IDENT(a) IDENT(b)");
    assert_eq!(gold("a\rb"), "IDENT(a) IDENT(b)");
    assert_eq!(gold("a\x1fb"), "IDENT(a) IDENT(b)");
    // 0x1f is normalized to 0x20 on every fetch (HC-LEX-03 rewrite).
    assert_eq!(gold("a\x1f\x1fb"), "IDENT(a) IDENT(b)");
}

#[test]
fn hc_lex_04_non_eol_whitespace() {
    // HC-LEX-04/05: {0x20, 0x09, 0x1f} are non-EOL white space; CR/LF end
    // the line — identifiers and strings cannot span them.
    assert_eq!(gold("a\x1f b\tb"), "IDENT(a) IDENT(b) IDENT(b)");
    // A raw LF splits: `ab` cannot be one identifier across a newline.
    assert_eq!(gold("a\nb"), "IDENT(a) IDENT(b)");
}

#[test]
fn hc_lex_05_identifiers_cannot_span_lines() {
    // HC-LEX-05: no identifier spans a raw LF/CR.
    assert_eq!(gold("foo\rbar"), "IDENT(foo) IDENT(bar)");
}

// ---------------------------------------------------------------------------
// HC-LEX-06/06a/06b — comments and the lone-`$` skip.
// ---------------------------------------------------------------------------

#[test]
fn hc_lex_06_line_comment() {
    assert_eq!(gold("a // c\nb"), "IDENT(a) IDENT(b)");
    assert_eq!(gold("// only\n"), "");
}

#[test]
fn hc_lex_06a_nested_block_comments() {
    // HC-LEX-06a: nestable `/* */`; unterminated → silent EOF.
    assert_eq!(gold("/* a /* b */ c */ d"), "IDENT(d)");
    assert_eq!(gold("/* unterminated"), "");
    // `//*` is just `//` + `*`: the line comment swallows the rest of the
    // line (the `lex_check_comment` rescan applies inside block comments).
    assert_eq!(gold("a //* */ b"), "IDENT(a)");
    assert_eq!(gold("a /* x * / y */ b"), "IDENT(a) IDENT(b)");
}

#[test]
fn hc_lex_06b_lone_dollar_skip() {
    // HC-LEX-06b: a lone `$` scans forward to the next `$` (or EOF) and
    // discards the span.
    assert_eq!(gold("a $junk$ b"), "IDENT(a) IDENT(b)");
    assert_eq!(gold("a $junk"), "IDENT(a)");
}

// ---------------------------------------------------------------------------
// HC-LEX-07/08/09/10 — identifiers.
// ---------------------------------------------------------------------------

#[test]
fn hc_lex_07_identifier_first_chars() {
    // HC-LEX-07: `A`–`Z`, `a`–`z`, `_`, bytes 128–255.
    assert_eq!(gold("_A9z"), "IDENT(_A9z)");
    assert_eq!(gold_bytes(&[0xC0, b'x']), "IDENT(\u{FFFD}x)"); // lossy dump of 0xC0
}

#[test]
fn hc_lex_08_identifier_continuation() {
    // HC-LEX-08: `char_bmp_alpha_numeric` includes `@` but not `>`/`<`/`=`
    // in plain text.
    assert_eq!(gold("a@b"), "IDENT(a@b)");
    assert_eq!(gold("a>b"), "IDENT(a) PUNCT(>) IDENT(b)");
    assert_eq!(gold("a=b"), "IDENT(a) PUNCT(=) IDENT(b)");
}

#[test]
fn hc_lex_09_identifier_length_limit() {
    // HC-LEX-09: > STR_LEN (144) chars → C-class diagnostic.
    // The reference checks `i>=STR_LEN` at the top of the identifier loop
    // (`Lex.HC`:474–477): the diagnostic fires when the 144th character
    // has been consumed, regardless of what follows; the compile aborts
    // (`LexExcept` throws).
    let long = "x".repeat(145);
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("gold.hc", &long);
    let _ = lx.token_names().count();
    assert_eq!(lx.error_count(), 1);
    assert_eq!(
        lx.diagnostics()[0].id,
        holyc_frontend::diag::DiagId::IdentTooLong
    );
    // Exactly 144 chars followed by a terminator also raises (the check
    // precedes the examining character).
    let ok = format!("{};", "x".repeat(144));
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("gold.hc", &ok);
    let _ = lx.token_names().count();
    assert_eq!(lx.error_count(), 1);
    // 143 chars is fine.
    let fine = "x".repeat(143);
    assert_eq!(gold(&fine), format!("IDENT({fine})"));
}

#[test]
fn hc_lex_10_define_expansion() {
    // HC-LEX-10/27: `#define` is a lexer-level textual substitution.
    assert_eq!(gold("#define X 42\nX;"), "I64(42) PUNCT(;)");
    assert_eq!(gold("#define N foo\nN+N"), "IDENT(foo) PUNCT(+) IDENT(foo)");
}

// ---------------------------------------------------------------------------
// HC-LEX-11…14 — integer literals.
// ---------------------------------------------------------------------------

#[test]
fn hc_lex_11_decimal() {
    assert_eq!(gold("42"), "I64(42)");
    assert_eq!(gold("007"), "I64(7)");
}

#[test]
fn hc_lex_12_hex() {
    // HC-LEX-12: case-insensitive digits; wrapping 64-bit value.
    assert_eq!(gold("0xFF"), "I64(255)");
    assert_eq!(gold("0XaBc"), "I64(2748)");
    assert_eq!(gold("0xFFFFFFFFFFFFFFFF"), "I64(-1)");
}

#[test]
fn hc_lex_13_binary() {
    // HC-LEX-13: `0`/`1` digits only, case-sensitive prefix; a non-binary
    // digit ends the literal and starts a new token.
    assert_eq!(gold("0b101"), "I64(5)");
    assert_eq!(gold("0B10"), "I64(2)");
    assert_eq!(gold("0b12"), "I64(1) I64(2)");
}

#[test]
fn hc_lex_14_no_suffix_no_narrowing() {
    // HC-LEX-14: always 64-bit, silent wrap, no suffixes.
    assert_eq!(gold("9223372036854775808"), "I64(-9223372036854775808)");
    assert_eq!(gold("17"), "I64(17)");
}

// ---------------------------------------------------------------------------
// HC-LEX-15…18 — floats and the `..` integer quirk.
// ---------------------------------------------------------------------------

#[test]
fn hc_lex_15_dotdot_stays_integer() {
    // HC-LEX-15: a digit run followed by `..` stays an integer
    // (`CCF_LAST_WAS_DOT` + `lex_is_int`). `1...5` upgrades to ELLIPSIS —
    // the reference switch-range form (`case 0...7:`, `PrsStmt.HC`:697).
    assert_eq!(gold("1..5"), "I64(1) PUNCT(..) I64(5)");
    assert_eq!(gold("3...7"), "I64(3) PUNCT(...) I64(7)");
    assert_eq!(
        gold("case 0...7:"),
        "IDENT(case) I64(0) PUNCT(...) I64(7) PUNCT(:)"
    );
}

#[test]
fn hc_lex_16_single_float_type() {
    // HC-LEX-16: exactly one floating type — structural: the builtin type
    // table has no F32, so `F32` is an ordinary identifier to the lexer.
    assert!(builtin_type_size("F32").is_none());
    assert!(builtin_type_size("F64").is_some());
    assert_eq!(gold("F32 x;"), "IDENT(F32) IDENT(x) PUNCT(;)");
}

#[test]
fn hc_lex_17_float_forms() {
    // HC-LEX-17: `d+.d*`, `d.`, exponent `e`/`E` with `-` only.
    // Corpus correction: `.5` IS a form per the source (`lex_dot` →
    // digit → `lex_float_start`); the corpus's ".d is not a form" claim
    // is corrected in the M1 record.
    assert_eq!(gold("1.5"), "F64(1.5)");
    assert_eq!(gold(".5"), "F64(0.5)");
    assert_eq!(gold("1e3"), "F64(1000)");
    assert_eq!(gold("1E3"), "F64(1000)");
    assert_eq!(gold("1e-3"), "F64(0.001)");
    // `+` exponent sign is NOT accepted: `1e+3` is F64(1) then `+3`.
    assert_eq!(gold("1e+3"), "F64(1) PUNCT(+) I64(3)");
}

#[test]
fn hc_lex_18_trailing_dot_is_float() {
    // HC-LEX-18: `1.` is float 1.0, not integer 1.
    assert_eq!(gold("1."), "F64(1)");
}

// ---------------------------------------------------------------------------
// HC-LEX-19/20 — strings.
// ---------------------------------------------------------------------------

#[test]
fn hc_lex_19_string_escapes() {
    // HC-LEX-19: `LexInStr` escape table (Lex.HC:376–421).
    assert_eq!(gold(r#""a\nb""#), "STR(\"a\\nb\")");
    assert_eq!(gold(r#""\t\r\\\""#), "STR(\"\\t\\r\\\\\\\"\")");
    assert_eq!(gold(r#" "\d" "#), "STR(\"$\")"); // `\d` → literal '$'
    assert_eq!(gold(r#" "\x41" "#), "STR(\"A\")");
    // Unknown escape: literal backslash + pushback of the escape char.
    assert_eq!(gold(r#" "\q" "#), r#"STR("\\q")"#);
}

#[test]
fn hc_lex_20_empty_string() {
    // HC-LEX-20: `""` is a valid zero-length TK_STR.
    assert_eq!(gold("\"\""), "STR(\"\")");
}

// ---------------------------------------------------------------------------
// HC-LEX-21…24 — char constants.
// ---------------------------------------------------------------------------

#[test]
fn hc_lex_21_char_const_eight_chars() {
    // HC-LEX-21: up to 8 characters, packed left-to-right ('ABC'=0x434241).
    // Packed little-endian ('A' = least-significant byte): 'ABC' =
    // 0x434241 per the corpus; the dump appends the raw byte slots.
    assert_eq!(gold("'ABC'"), "CHAR_CONST(0x434241\\x41\\x42\\x43)");
    assert_eq!(
        gold("'12345678'"),
        "CHAR_CONST(0x3837363534333231\\x31\\x32\\x33\\x34\\x35\\x36\\x37\\x38)"
    );
}

#[test]
fn hc_lex_22_empty_char_const() {
    // HC-LEX-22: `''` is valid and zero.
    assert_eq!(gold("''"), "CHAR_CONST(0x0)");
}

#[test]
fn hc_lex_23_char_const_escapes() {
    assert_eq!(gold(r"'\n'"), "CHAR_CONST(0xa\\x0a)");
    assert_eq!(gold(r"'\d'"), "CHAR_CONST(0x24\\x24)"); // `$$` → '$'
    assert_eq!(gold(r"'\x41'"), "CHAR_CONST(0x41\\x41)");
    // Unknown escape: literal backslash, escape char pushed back (so both
    // bytes land in the constant: 0x5C then 'q' → 0x715C).
    assert_eq!(gold(r"'\q'"), "CHAR_CONST(0x715c\\x5c\\x71)");
}

#[test]
fn hc_lex_24_dollar_in_char_const() {
    // HC-LEX-24: `$$` inside a char const emits one literal `$`.
    assert_eq!(gold("'$'"), "CHAR_CONST(0x24\\x24)");
    assert_eq!(gold("'$$'"), "CHAR_CONST(0x24\\x24)");
}

// ---------------------------------------------------------------------------
// HC-LEX-25 — dollar rules.
// ---------------------------------------------------------------------------

#[test]
fn hc_lex_25_dollar_token() {
    // HC-LEX-25: `$$` is the literal-`$` escape token; a lone `$` starts
    // the doc-tag skip (HC-LEX-06b).
    assert_eq!(gold("$$"), "PUNCT($$)");
    assert_eq!(gold("a $$ b"), "IDENT(a) PUNCT($$) IDENT(b)");
}

// ---------------------------------------------------------------------------
// HC-LEX-26…30 — directives.
// ---------------------------------------------------------------------------

#[test]
fn hc_lex_26_include_pushes_file() {
    // HC-LEX-26: `#include "file"` pushes a new lex file (string form only
    // at M1). The reader is injectable (docs/01 §13.1).
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.set_file_reader(Box::new(|path: &std::path::Path| {
        (path.file_name().is_some_and(|n| n == "inc.hc")).then(|| "I64 x;".as_bytes().to_vec())
    }));
    lx.push_str_source("main.hc", "#include \"inc.hc\"\nI64 y;");
    let toks: Vec<String> = lx
        .token_names()
        .map(|t| {
            let d = t.dump();
            d[d.find(' ').unwrap() + 1..].to_string()
        })
        .collect();
    assert_eq!(
        toks.join(" "),
        "IDENT(I64) IDENT(x) PUNCT(;) IDENT(I64) IDENT(y) PUNCT(;)"
    );
}

#[test]
fn hc_lex_27_define_directive() {
    assert_eq!(gold("#define A B\nA"), "IDENT(B)");
}

#[test]
fn hc_lex_28_assert_parses() {
    // HC-LEX-28: `#assert expr` parses; evaluation is M2. No tokens.
    // The reference returns the stopping token (`Lex.HC`:1025–1030):
    // `#assert 1;` leaves the `;` in the stream.
    assert_eq!(gold("#assert 1 == 1;"), "PUNCT(;)");
    assert_eq!(gold("#assert 1;\nQ;"), "PUNCT(;) IDENT(Q) PUNCT(;)");
}

#[test]
fn hc_lex_29_conditional_compilation() {
    // HC-LEX-29: `#ifaot`/`#ifjit` are both false in ParseOnly (project
    // extension — the reference compiles in exactly one mode at a time).
    assert_eq!(gold("#ifaot A #endif\nB;"), "IDENT(B) PUNCT(;)");
    assert_eq!(gold("#ifjit A #endif\nB;"), "IDENT(B) PUNCT(;)");
    assert_eq!(
        gold("#ifdef X\nA;\n#else\nB;\n#endif",),
        "IDENT(B) PUNCT(;)"
    );
    // With X defined the first branch wins.
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("g.hc", "#define X 1\n#ifdef X\nA;\n#else\nB;\n#endif");
    let toks: Vec<String> = lx
        .token_names()
        .map(|t| {
            let d = t.dump();
            d[d.find(' ').unwrap() + 1..].to_string()
        })
        .collect();
    assert_eq!(toks.join(" "), "IDENT(A) PUNCT(;)");
}

#[test]
fn hc_lex_30_help_metadata() {
    // HC-LEX-30: help metadata produces no code tokens.
    assert_eq!(
        gold("#help_index \"Docs\"\n#help_file \"Doc.HC\"\nA;"),
        "IDENT(A) PUNCT(;)"
    );
}

// ---------------------------------------------------------------------------
// HC-LEX-31 — token inventory sample.
// ---------------------------------------------------------------------------

#[test]
fn hc_lex_31_token_inventory_sample() {
    // HC-LEX-31: representative TK_* inventory (plain-text mode; doc-only
    // script tokens are deferred with the `.DD` reader).
    let src = "class U0 F(I64 a, ...) { return a; } // c\n";
    assert_eq!(
        gold(src),
        "IDENT(class) IDENT(U0) IDENT(F) PUNCT(() IDENT(I64) IDENT(a) PUNCT(,) PUNCT(...) PUNCT()) \
         PUNCT({) IDENT(return) IDENT(a) PUNCT(;) PUNCT(})"
    );
}

// Keep the unused-import lint quiet for CompileMode in case future fixtures
// need an explicit mode.
const _MODE: CompileMode = CompileMode::ParseOnly;
