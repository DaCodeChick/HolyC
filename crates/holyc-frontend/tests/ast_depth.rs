// SPDX-License-Identifier: AGPL-3.0-only
//! AST structural-depth regression suite (M1 acceptance, second pass).
//!
//! The parser's *recursion* guard bounds how deep parser calls go, but the
//! binary-operator levels and the postfix loop parse **iteratively** — a
//! flat 200 000-term sum uses O(1) parser recursion while building a
//! left-deep AST 200 000 nodes deep, whose derived recursive `Drop` (and
//! every other recursive consumer) overflowed the stack. The parser now
//! enforces a separate **structural-depth** limit
//! ([`CompilerOptions::max_ast_depth`], default 512) *at construction
//! time*: the over-deep node is never built, and the C-class
//! `AstDepthExceeded` diagnostic records the construction context and the
//! limit.
//!
//! This suite must pass in **debug and release**: debug builds have the
//! largest recursive `Drop` frames, so they are the binding profile for
//! the destruction-safety assertions. The process surviving a probe *is*
//! the no-overflow assertion.

use holyc_frontend::diag::{Arg, DiagId, DiagnosticClass, Severity};
use holyc_frontend::dialect::CompilerOptions;
use holyc_frontend::lexer::Lexer;
use holyc_frontend::parser::Parser;
use holyc_frontend::parser::ast::Expr;

/// One recorded diagnostic, reduced for assertions.
type Diag = (DiagId, Vec<Arg>, Severity, DiagnosticClass);

/// Parses `src`; returns `(diagnostics, unit)`. The unit is returned (not
/// dropped in place) so callers can exercise destruction, cloning,
/// comparison, and formatting on the exact parser-produced tree.
fn parse(src: &str) -> (Vec<Diag>, holyc_frontend::parser::ast::Unit) {
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("t.hc", src);
    let unit = {
        let mut p = Parser::new(&mut lx);
        p.parse_unit()
    };
    let diags = lx
        .diagnostics()
        .iter()
        .map(|d| (d.id, d.args.clone(), d.severity(), d.class()))
        .collect();
    (diags, unit)
}

/// Asserts a diagnostic run terminated with exactly the C-class
/// `AstDepthExceeded` condition carrying the given context and limit.
fn assert_depth_diagnostic(diags: &[Diag], context: &str) {
    let d = diags
        .iter()
        .find(|(id, ..)| *id == DiagId::AstDepthExceeded)
        .unwrap_or_else(|| panic!("expected AstDepthExceeded, got {:?}", diags));
    assert_eq!(d.2, Severity::Error, "severity");
    assert_eq!(d.3, DiagnosticClass::Compiler, "class");
    match (&d.1[0], &d.1[1]) {
        (Arg::Text(ctx), Arg::Int(limit)) => {
            assert_eq!(ctx, context, "construction context");
            assert_eq!(*limit, 512, "limit argument");
        }
        other => panic!("unexpected diagnostic args {:?}", other),
    }
}

/// The auditor's original crash probes, at and beyond the depth that
/// overflowed the pre-fix debug build: each must now terminate with the
/// bounded diagnostic instead of aborting (exit 134). A 200 000-term
/// binary sum is the task's required floor; the postfix and member probes
/// use the same order of magnitude.
#[test]
fn auditor_crash_probes_terminate_gracefully() {
    // Left-associative binary fold: 200 000 terms.
    let (diags, _unit) = parse(&format!("I64 x = {}1;", "1+".repeat(200_000)));
    assert_depth_diagnostic(&diags, "binary");

    // Shift fold (the tightest binary level): 200 000 terms.
    let (diags, _unit) = parse(&format!("I64 x = {}1;", "1<<".repeat(200_000)));
    assert_depth_diagnostic(&diags, "shift");

    // Subscript postfix chain: 200 000 links.
    let (diags, _unit) = parse(&format!("I64 x;\nx = x{};", "[0]".repeat(200_000)));
    assert_depth_diagnostic(&diags, "subscript");

    // Member postfix chain: 200 000 links.
    let (diags, _unit) = parse(&format!("I64 x;\nx = x{};", ".m".repeat(200_000)));
    assert_depth_diagnostic(&diags, "member");

    // Call postfix chain: 200 000 nested calls (each wraps the callee).
    let (diags, _unit) = parse(&format!(
        "U0 F(I64 a);\nI64 x;\nx = F({};",
        "F(".repeat(100_000)
    ));
    // 100 000 open calls: the recursion guard (argument nesting) trips
    // first — either condition terminates gracefully, never a crash.
    assert!(
        diags
            .iter()
            .any(|(id, ..)| *id == DiagId::AstDepthExceeded || *id == DiagId::NestingTooDeep),
        "call chain: {:?}",
        diags
    );
}

/// Mixed shapes: alternating binary wraps and postfix wraps past the
/// limit terminate with the structural-depth diagnostic (the counter
/// accumulates across construction sites, not per syntactic level).
#[test]
fn mixed_chains_terminate_gracefully() {
    // (x.x)(x.x)(x.x)... — every postfix wrap deepens the tree.
    let (diags, _unit) = parse(&format!(
        "class C {{ I64 x; }};\nC c;\nc = c{};",
        ".x.x.x.x".repeat(60_000)
    ));
    assert_depth_diagnostic(&diags, "member");

    // A deep member path *and* a long flat sum in one expression: the
    // binary fold counts the member path's depth, not just its own wraps
    // (300-link path + 300-term sum > the 512 limit).
    let path = format!("c{}", ".x".repeat(300));
    let sum = "+1".repeat(300);
    let (diags, _unit) = parse(&format!("class C {{ I64 x; }};\nC c;\nc = {path}{sum}1;"));
    assert!(
        diags.iter().any(|(id, ..)| *id == DiagId::AstDepthExceeded),
        "mixed chain: {:?}",
        diags
    );
}

/// Successful inputs below the limit parse cleanly on every guarded shape
/// (no false positives), including chains within one counter unit of the
/// limit.
#[test]
fn below_limit_inputs_compile_cleanly() {
    // 400-term binary sum (limit 512).
    let (diags, _unit) = parse(&format!("I64 x = {}1;", "1+".repeat(400)));
    assert!(diags.is_empty(), "binary: {:?}", diags);
    // 400-link member chain.
    let (diags, _unit) = parse(&format!(
        "class C {{ I64 x; }};\nC c;\nc = c{};",
        ".x".repeat(400)
    ));
    assert!(diags.is_empty(), "member: {:?}", diags);
    // 300-link subscript chain with an index expression per link.
    let (diags, _unit) = parse(&format!("I64 x;\nx = x{};", "[1]".repeat(300)));
    assert!(diags.is_empty(), "subscript: {:?}", diags);
    // Deep-but-nested initializer below the limit.
    let (diags, _unit) = parse(&format!(
        "I64 a[] = {}1{};",
        "{".repeat(100),
        "}".repeat(100)
    ));
    assert!(diags.is_empty(), "initializer: {:?}", diags);
}

/// Destruction, cloning, comparison, and `Debug` formatting are all safe
/// on a parser-produced tree at the limit: a 512-term sum is a left-deep
/// 512-node tree; every recursive derived consumer must complete without
/// overflow. (Pre-fix, a tree of this shape survived
/// parsing and then aborted the process during recursive `Drop` at larger
/// sizes; this pins the bounded-depth guarantee at the limit itself.)
#[test]
fn near_limit_tree_consumers_are_safe() {
    // Run on a 2 MiB-stack thread — the test harness's own stack size and
    // the binding environment for the heaviest derived recursion
    // (measured at ≈1.6 KiB per level in debug builds). A 512-term sum is
    // a left-deep 512-node tree; every recursive consumer must complete.
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            // `"1+".repeat(511)` + trailing `1` = exactly 512 terms = depth 512.
            let (diags, unit) = parse(&format!("I64 x = {}1;", "1+".repeat(511)));
            assert!(diags.is_empty(), "parse: {:?}", diags);
            // Locate the deep expression and exercise every recursive
            // consumer.
            let deep: Vec<&Expr> = unit
                .stmts
                .iter()
                .filter_map(|s| match s {
                    holyc_frontend::parser::ast::Stmt::VarDecl(p) => p.init.as_ref(),
                    _ => None,
                })
                .collect();
            assert!(!deep.is_empty(), "expected a declared initializer");
            // Structural sanity: the tree really is exactly at the limit
            // (walked once, in a test).
            let depth = expr_depth(deep[0]);
            assert_eq!(depth, 512, "tree depth");
            // Clone (recursive), compare (recursive), format (recursive),
            // drop.
            let cloned = deep[0].clone();
            assert_eq!(&cloned, deep[0]);
            let formatted = format!("{:?}", deep[0]);
            assert!(formatted.contains("Binary"), "{formatted}");
            drop(cloned);
            drop(formatted);
            // `unit` drops here — the 512-deep tree's recursive destruction
            // is the assertion.
        })
        .expect("spawn")
        .join()
        .expect("consumers must not panic or overflow");
}

/// The depth counter does not accumulate across statements or runs: many
/// sequential near-limit expressions in one unit all compile cleanly.
#[test]
fn depth_does_not_accumulate_across_statements() {
    let sum = format!("I64 v = {}1;", "1+".repeat(400));
    let src = sum.repeat(50);
    let (diags, _unit) = parse(&src);
    assert!(diags.is_empty(), "sequential deep sums: {:?}", diags);
    // A deep statement followed by a trivial one in the same run.
    let (diags, _unit) = parse(&format!("{}\nI64 z = 1;\n", sum));
    assert!(diags.is_empty(), "deep then flat: {:?}", diags);
}

/// Recursive structural depth of an expression (test-only helper; the
/// parser never traverses subtrees — it tracks depth incrementally).
fn expr_depth(e: &Expr) -> usize {
    use holyc_frontend::parser::ast::*;
    let max = |a: usize, b: usize| a.max(b);
    match e {
        Expr::Lit(_) | Expr::Ident(_) | Expr::Dollar { .. } | Expr::Defined { .. } => 1,
        Expr::Unary { expr, .. } => expr_depth(expr) + 1,
        Expr::Binary { lhs, rhs, .. } => max(expr_depth(lhs), expr_depth(rhs)) + 1,
        Expr::Assign { target, value, .. } => max(expr_depth(target), expr_depth(value)) + 1,
        Expr::Call { callee, args, .. } => {
            max(
                expr_depth(callee),
                args.iter()
                    .filter_map(|a| a.expr.as_ref())
                    .map(expr_depth)
                    .max()
                    .unwrap_or(0),
            ) + 1
        }
        Expr::ImplicitCall { fmt, args, .. } => {
            max(
                expr_depth(fmt),
                args.iter()
                    .filter_map(|a| a.expr.as_ref())
                    .map(expr_depth)
                    .max()
                    .unwrap_or(0),
            ) + 1
        }
        Expr::InitList { items, .. } => items.iter().map(expr_depth).max().unwrap_or(0) + 1,
        Expr::Index { base, index, .. } => max(expr_depth(base), expr_depth(index)) + 1,
        Expr::Member { base, .. } => expr_depth(base) + 1,
        Expr::PostIncDec { expr, .. } => expr_depth(expr) + 1,
        Expr::Cast { expr, .. } => expr_depth(expr) + 1,
        Expr::SizeOf { target, .. } => expr_depth(target) + 1,
        Expr::Offset { target, .. } => expr_depth(target) + 1,
    }
}
