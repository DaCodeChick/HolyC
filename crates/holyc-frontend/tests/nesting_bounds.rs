// SPDX-License-Identifier: AGPL-3.0-only
//! F3 regression suite: bounded nesting for recursive lexer/parser paths.
//!
//! Before the corrective pass, deeply nested inputs crashed the compiler
//! with a stack overflow (exit 134) — an availability defect, not a
//! diagnostic. Every recursive descent path (expressions, unary chains,
//! assignment chains, blocks, initializers, class/union bodies, constant
//! expressions, nested conditionals) now passes through a depth counter
//! bounded by [`CompilerOptions::max_nesting_depth`] (default 128, a
//! deliberately conservative implementation limit — the language itself
//! defines no bound). Past the limit a C-class `HC-C006` diagnostic is
//! recorded and the compile aborts gracefully.
//!
//! This suite must pass in **debug and release** (`cargo test` and
//! `cargo test --release`): debug builds have larger stack frames, so a
//! path that overflows in release can hide in debug, and vice versa.
//!
//! Depths used:
//! - "below the limit" cases use depth 32 — under the limit on every
//!   guarded path even where one syntactic level consumes two counter
//!   units, so a clean run is unambiguous;
//! - "past the limit" cases use depth 4096 or more — past the limit on
//!   every guarded path regardless of how many counter units one syntactic
//!   level consumes.
//!
//! Exact per-path boundary calibration is deliberately not asserted: the
//! number of counter units per syntactic level is an implementation
//! detail, and tests must not freeze it.

use holyc_frontend::diag::{Arg, DiagId, DiagnosticClass, Severity};
use holyc_frontend::dialect::CompilerOptions;
use holyc_frontend::lexer::Lexer;
use holyc_frontend::parser::Parser;

/// Runs the full pipeline (lex + parse) over `src`; returns the
/// diagnostics in emission order.
fn parse_run(src: &str) -> Vec<(DiagId, Vec<Arg>, Severity, DiagnosticClass)> {
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("t.hc", src);
    {
        let mut p = Parser::new(&mut lx);
        let _ = p.parse_unit();
    }
    lx.diagnostics()
        .iter()
        .map(|d| (d.id, d.args.clone(), d.severity(), d.class()))
        .collect()
}

/// Lexer-only run (for constant-expression and conditional paths).
fn lex_run(src: &str) -> Vec<(DiagId, Vec<Arg>, Severity, DiagnosticClass)> {
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("t.hc", src);
    let _: Vec<_> = lx.token_names().collect();
    lx.diagnostics()
        .iter()
        .map(|d| (d.id, d.args.clone(), d.severity(), d.class()))
        .collect()
}

/// One generated boundary case: a source builder for a given depth and the
/// guarded context name the diagnostic must carry (when deterministic).
struct Case {
    name: &'static str,
    /// Expected `NestingTooDeep` context argument, if the case trips exactly
    /// one guarded context.
    context: &'static str,
    lexer_only: bool,
    build: fn(usize) -> String,
}

const CASES: &[Case] = &[
    Case {
        name: "unary chain",
        context: "expression",
        lexer_only: false,
        // Spaced minuses: `--` would lex as prefix decrement, not a unary
        // minus chain.
        build: |n| format!("I64 x = {}x;", "- ".repeat(n)),
    },
    Case {
        name: "parentheses",
        context: "expression",
        lexer_only: false,
        build: |n| format!("{}x{};", "(".repeat(n), ")".repeat(n)),
    },
    Case {
        name: "assignment chain",
        context: "expression",
        lexer_only: false,
        build: |n| format!("I64 x;\n{}1;", "x=".repeat(n)),
    },
    Case {
        name: "nested blocks",
        context: "statement",
        lexer_only: false,
        build: |n| format!("{}{{x;}}{}", "{".repeat(n), "}".repeat(n)),
    },
    Case {
        name: "nested initializer lists",
        context: "initializer",
        lexer_only: false,
        build: |n| format!("I64 a[] = {}1{};", "{".repeat(n), "}".repeat(n)),
    },
    Case {
        name: "anonymous union nesting",
        context: "declaration",
        lexer_only: false,
        build: |n| format!("class C {{ {}{}}};", "union{".repeat(n), "}".repeat(n)),
    },
    Case {
        name: "constant-expression parentheses",
        context: "expression",
        lexer_only: true,
        build: |n| format!("#if {}1{}\n1\n#endif", "(".repeat(n), ")".repeat(n)),
    },
    Case {
        name: "constant-expression unary chain",
        context: "expression",
        lexer_only: true,
        build: |n| format!("#if {}1\n1\n#endif", "- ".repeat(n)),
    },
    Case {
        name: "nested conditional directives",
        // The trip context depends on which recursion carries the nesting
        // (conditional dispatch vs. expression evaluation); the identity is
        // what matters, so the context is not pinned here.
        context: "",
        lexer_only: true,
        build: |n| {
            format!(
                "#if 1\n{}#endif\n{}",
                "#if 1\n".repeat(n),
                "#endif\n".repeat(n + 1)
            )
        },
    },
];

/// Below the limit: every guarded path compiles the deeply nested source
/// cleanly (no diagnostics at all — in particular, no false
/// `NestingTooDeep`).
#[test]
fn success_below_limit() {
    for c in CASES {
        let src = (c.build)(32);
        let diags = if c.lexer_only {
            lex_run(&src)
        } else {
            parse_run(&src)
        };
        assert!(
            diags.is_empty(),
            "{} at depth 32 must compile cleanly, got {:?}",
            c.name,
            diags.iter().map(|(id, ..)| id).collect::<Vec<_>>()
        );
    }
}

/// Past the limit: every guarded path terminates with the C-class
/// `NestingTooDeep` diagnostic carrying the context and the configured
/// limit — never a stack overflow (the test process surviving *is* the
/// no-overflow assertion).
#[test]
fn graceful_diagnostic_past_limit() {
    for c in CASES {
        let src = (c.build)(4096);
        let diags = if c.lexer_only {
            lex_run(&src)
        } else {
            parse_run(&src)
        };
        let d = diags
            .iter()
            .find(|(id, ..)| *id == DiagId::NestingTooDeep)
            .unwrap_or_else(|| panic!("{} at depth 4096: {:?}", c.name, diags));
        assert_eq!(d.2, Severity::Error, "{}: severity", c.name);
        assert_eq!(d.3, DiagnosticClass::Compiler, "{}: class", c.name);
        let want_text = Arg::Text(if c.context.is_empty() {
            // Accept either guarded context for the dispatch-dependent
            // case.
            String::new()
        } else {
            c.context.to_string()
        });
        match (&d.1[0], &d.1[1]) {
            (got_text, Arg::Int(limit)) => {
                assert_eq!(*limit, 128, "{}: limit argument", c.name);
                if !c.context.is_empty() {
                    assert_eq!(*got_text, want_text, "{}: context", c.name);
                }
            }
            other => panic!("{}: unexpected args {:?}", c.name, other),
        }
    }
}

/// The auditor's adversarial probes at their original depths: each of
/// these crashed the pre-corrective debug build with a stack overflow
/// (exit 134). Each must now terminate with the bounded diagnostic.
#[test]
fn auditor_probes_at_original_depths() {
    // Deep unary chain (100 000).
    let diags = parse_run(&format!("I64 x = {}x;", "- ".repeat(100_000)));
    assert!(diags.iter().any(|(id, ..)| *id == DiagId::NestingTooDeep));
    // Deep parentheses (20 000).
    let diags = parse_run(&format!("{}x{};", "(".repeat(20_000), ")".repeat(20_000)));
    assert!(diags.iter().any(|(id, ..)| *id == DiagId::NestingTooDeep));
    // Deep assignment chain (20 000).
    let diags = parse_run(&format!("I64 x;\n{}1;", "x=".repeat(20_000)));
    assert!(diags.iter().any(|(id, ..)| *id == DiagId::NestingTooDeep));
    // Deep anonymous-union nesting (5 000).
    let diags = parse_run(&format!(
        "class C {{ {}{}}};",
        "union{".repeat(5_000),
        "}".repeat(5_000)
    ));
    assert!(diags.iter().any(|(id, ..)| *id == DiagId::NestingTooDeep));
    // Deep prefix-power chain (30 000): rejected gracefully (the chain is
    // not a valid expression; the pre-corrective build overflowed instead
    // of reporting).
    let diags = parse_run(&format!("I64 x = {};", "`".repeat(30_000)));
    assert!(!diags.is_empty(), "power chain must report gracefully");
    // Nested `#if` (20 000).
    let diags = lex_run(&format!(
        "#if 1\n{}#endif\n{}",
        "#if 1\n".repeat(20_000),
        "#endif\n".repeat(20_001)
    ));
    assert!(diags.iter().any(|(id, ..)| *id == DiagId::NestingTooDeep));
}

/// The depth counter unwinds on every return path: a run of deep-but-legal
/// inputs must not accumulate depth across statements or directives. If
/// `nest_leave` were missed on any path, later inputs would trip the limit
/// spuriously.
#[test]
fn counters_unwind_between_inputs() {
    // Many sequential deeply nested statements in one parse run.
    let stmt = format!("I64 v = {}0;", "- ".repeat(60));
    let diags = parse_run(&format!("{}I64 x = 1;", stmt.repeat(200)));
    assert!(
        diags.is_empty(),
        "sequential deep statements must not accumulate: {:?}",
        diags
    );
    // Deep-but-legal followed by flat code in the same run.
    let diags = parse_run(&format!(
        "I64 a = {}1;\nI64 b = 2;\nwhile(1){{break;}}",
        "- ".repeat(60)
    ));
    assert!(diags.is_empty(), "{:?}", diags);
    // Many sequential conditional directives, each deeply nested.
    let dir = format!("#if {}1{}\n1\n#endif\n", "(".repeat(40), ")".repeat(40));
    let diags = lex_run(&dir.repeat(50));
    assert!(diags.is_empty(), "{:?}", diags);
}

/// Long *flat* expressions: the binary-operator levels parse iteratively
/// (no parser recursion per term), but each fold wrap deepens the AST by
/// one — so a flat chain is bounded by the *structural-depth* guard
/// (`AstDepthExceeded`), not by the recursion guard. Below the AST limit
/// (`CompilerOptions::max_ast_depth`, default 512) a 400-term sum
/// compiles cleanly; past it the chain terminates with the C-class
/// diagnostic. The lexer's constant-expression lane builds no AST, so its
/// flat 5 000-term sum stays clean.
#[test]
fn flat_expressions_are_ast_depth_bounded() {
    let diags = parse_run(&format!("I64 x = {}1;", "1+".repeat(400)));
    assert!(diags.is_empty(), "parser below the AST limit: {:?}", diags);
    let diags = parse_run(&format!("I64 x = {}1;", "1+".repeat(1_000)));
    let d = diags
        .iter()
        .find(|(id, ..)| *id == DiagId::AstDepthExceeded)
        .unwrap_or_else(|| panic!("flat 1 000: {:?}", diags));
    assert_eq!(d.2, Severity::Error);
    assert_eq!(d.3, DiagnosticClass::Compiler);
    match (&d.1[0], &d.1[1]) {
        (Arg::Text(ctx), Arg::Int(limit)) => {
            assert_eq!(ctx, "binary");
            assert_eq!(*limit, 512);
        }
        other => panic!("unexpected args {:?}", other),
    }
    // The constant-expression lane folds to values without building an
    // AST: flat chains there are unaffected by the structural-depth guard.
    let diags = lex_run(&format!("#if {}1\n1\n#endif", "1+".repeat(5_000)));
    assert!(diags.is_empty(), "lexer: {:?}", diags);
}
