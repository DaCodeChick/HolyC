// SPDX-License-Identifier: AGPL-3.0-only
//! `defined` token-accounting regression suite (M1 acceptance, second
//! pass).
//!
//! Recorded project decision (`research/notes/m1-audit-remediation.md`,
//! second pass): `defined(X)` in both lanes uses **conventional balanced
//! parentheses** — one `)` per `(` — deliberately diverging from the
//! reference's extra-closing-paren accounting (the reference consumes one
//! additional token after the subject and therefore requires one more
//! `)`). The parenthesis-free form keeps the reference's
//! token-after-subject consumption in **both** lanes, so the parser and
//! the constant-expression evaluator account tokens identically.
//!
//! Note: semantic resolution of the subject against the define table is
//! deferred to M2 (recorded limitation); these tests pin *token
//! accounting and diagnostics*, not definedness values.

use holyc_frontend::diag::{DiagId, Severity};
use holyc_frontend::dialect::CompilerOptions;
use holyc_frontend::lexer::{Lexer, Token};
use holyc_frontend::parser::{Parser, ast::Expr};

/// Lexes `src`; returns (token kind names, diagnostic ids).
fn lex(src: &str) -> (Vec<String>, Vec<DiagId>) {
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("t.hc", src);
    let toks: Vec<Token> = lx.token_names().collect();
    (
        toks.iter()
            .map(|t| t.kind.dump_name().to_string())
            .collect(),
        lx.diagnostics().iter().map(|d| d.id).collect(),
    )
}

/// Parses `src`; returns (unit, diagnostic ids).
fn parse(src: &str) -> (holyc_frontend::parser::ast::Unit, Vec<DiagId>) {
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("t.hc", src);
    let unit = {
        let mut p = Parser::new(&mut lx);
        p.parse_unit()
    };
    (unit, lx.diagnostics().iter().map(|d| d.id).collect())
}

// ---------------------------------------------------------------------------
// Constant-expression lane (#if)
// ---------------------------------------------------------------------------

/// Balanced parentheses: `#if defined(X)` consumes exactly `defined ( X )`
/// and the expression continues cleanly at the next token.
#[test]
fn const_lane_balanced_parens() {
    // Subject undefined → FALSE → region skipped; the manifest point is
    // that the accounting leaves no dangling token and no diagnostic.
    let (toks, ids) = lex("#if defined(NOPE)\nA\n#endif\nB\n");
    assert!(ids.is_empty(), "clean accounting expected, got {ids:?}");
    assert_eq!(toks, ["IDENT"], "only the post-#endif B survives");
    // A *false* comparison keeps the region in: `0 == 0` is true only if
    // `defined(NOPE)` folded and the `==` was *not* eaten (balanced form).
    let (toks, ids) = lex("#if defined(NOPE) == 0\nA\n#endif\n");
    assert!(ids.is_empty(), "clean accounting expected, got {ids:?}");
    assert_eq!(toks, ["IDENT"], "region included: A appears");
}

/// Missing closing parenthesis: graceful `MissingRParen`, never a panic.
#[test]
fn const_lane_missing_close_paren() {
    let (_, ids) = lex("#if defined(NOPE\n#endif\n");
    assert!(
        ids.contains(&DiagId::MissingRParen),
        "expected MissingRParen, got {ids:?}"
    );
}

/// Surplus closing parenthesis: the balanced form consumes one `)`; the
/// surplus token terminates the expression and is handled by the region
/// logic — graceful, no panic, no dropped-input crash.
#[test]
fn const_lane_surplus_close_paren() {
    let (toks, ids) = lex("#if defined(NOPE))\nA\n#endif\nB\n");
    assert!(
        !ids.contains(&DiagId::MissingRParen),
        "the balanced form consumed its one ')'; surplus is stream content: {ids:?}"
    );
    // FALSE expression → the region (and the surplus `)` position) skips
    // to #endif; the post-region token survives.
    assert_eq!(toks, ["IDENT"], "B survives the skip");
}

/// Parenthesis-free form: the token after the subject is consumed
/// (reference behavior). `A` here is that token — it never reaches the
/// stream and never produces an undefined-identifier condition; the
/// FALSE expression then skips to `#endif`.
#[test]
fn const_lane_paren_free_consumes_next_token() {
    let (toks, ids) = lex("#if defined FOO\nA\n#endif\nB\n");
    assert!(ids.is_empty(), "no diagnostic expected, got {ids:?}");
    // `A` was consumed as the discarded post-subject token; only B
    // remains.
    assert_eq!(toks, ["IDENT"]);
}

// ---------------------------------------------------------------------------
// Parser lane (expressions)
// ---------------------------------------------------------------------------

/// Balanced parentheses parse to `Expr::Defined` with the subject, with
/// exactly the tokens `defined ( X )` consumed.
#[test]
fn parser_lane_balanced_parens() {
    let (unit, ids) = parse("defined(X);");
    assert!(ids.is_empty(), "clean parse expected, got {ids:?}");
    let stmt = &unit.stmts[0];
    let holyc_frontend::parser::ast::Stmt::Expr { expr, .. } = stmt else {
        panic!("expected an expression statement, got {stmt:?}")
    };
    let Expr::Defined { name, .. } = expr else {
        panic!("expected Defined, got {expr:?}")
    };
    assert_eq!(&*name.as_ref().unwrap().name, "X");
}

/// Missing closing parenthesis: graceful `MissingRParen`.
#[test]
fn parser_lane_missing_close_paren() {
    let (_, ids) = parse("defined(X;");
    assert!(
        ids.contains(&DiagId::MissingRParen),
        "expected MissingRParen, got {ids:?}"
    );
}

/// Surplus closing parenthesis: the balanced form consumed its one `)`;
/// the surplus token fails the statement's `;` check gracefully.
#[test]
fn parser_lane_surplus_close_paren() {
    let (_, ids) = parse("defined(X));");
    assert!(
        ids.contains(&DiagId::MissingSemi),
        "surplus ')' surfaces at the statement check, got {ids:?}"
    );
}

/// Parenthesis-free form: the token after the subject is consumed and
/// discarded — identical accounting to the constant-expression lane.
#[test]
fn parser_lane_paren_free_consumes_next_token() {
    // `x` is the discarded post-subject token; the `;` terminates.
    let (unit, ids) = parse("defined FOO x;");
    assert!(ids.is_empty(), "clean parse expected, got {ids:?}");
    let holyc_frontend::parser::ast::Stmt::Expr { expr, .. } = &unit.stmts[0] else {
        panic!("expected an expression statement")
    };
    let Expr::Defined { name, .. } = expr else {
        panic!("expected Defined, got {expr:?}")
    };
    assert_eq!(&*name.as_ref().unwrap().name, "FOO");
    // Without the extra consumption the `;` would have been eaten as the
    // post-subject token instead: the statement would then fail at EOF.
    let (_, ids) = parse("defined FOO;");
    assert!(
        ids.contains(&DiagId::MissingSemi),
        "the ';' was consumed as the discarded token: {ids:?}"
    );
}

/// Non-identifier subject: folds to an unnamed `Defined` (FALSE in M2)
/// without error, in both forms.
#[test]
fn parser_lane_non_identifier_subject() {
    let (unit, ids) = parse("defined 5 6;");
    assert!(ids.is_empty(), "clean parse expected, got {ids:?}");
    let holyc_frontend::parser::ast::Stmt::Expr { expr, .. } = &unit.stmts[0] else {
        panic!("expected an expression statement")
    };
    assert!(matches!(expr, Expr::Defined { name: None, .. }), "{expr:?}");
}

/// Cross-lane consistency of the *error* identities: both lanes report
/// the same condition for a missing closing parenthesis.
#[test]
fn lanes_report_same_missing_paren_identity() {
    let (_, const_ids) = lex("#if defined(NOPE\n#endif\n");
    let (_, parser_ids) = parse("defined(NOPE;");
    assert!(const_ids.contains(&DiagId::MissingRParen));
    assert!(parser_ids.contains(&DiagId::MissingRParen));
    // Severity is identity-derived and stable across lanes.
    assert_eq!(DiagId::MissingRParen.severity(), Severity::Error);
}
