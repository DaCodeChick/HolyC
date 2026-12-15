// SPDX-License-Identifier: AGPL-3.0-only
//! Identity-asserting trigger tests for diagnostic conditions whose
//! only coverage would otherwise be an emitter site.
//!
//! Every registered condition must either have a trigger test that
//! asserts its *identity* (this file, `sema.rs`, the M1 parser/lexer
//! suites, or a conformance manifest) or a recorded responsible
//! milestone (`tests/diag_matrix.rs` enforces the partition). The
//! conditions here are the syntactic/directive cases not otherwise
//! identity-asserted: each source provokes exactly the catalogued
//! condition, and the assertion checks the variant identity, never the
//! message wording.

use holyc_frontend::diag::{DiagId, Diagnostic};
use holyc_frontend::dialect::{CompileMode, CompilerOptions, Dialect};
use holyc_frontend::lexer::Lexer;
use holyc_frontend::parser::Parser;

/// Parses+analyzes `src` and returns the emitted diagnostic IDs.
fn ids_of(src: &str) -> Vec<DiagId> {
    let mut lx = Lexer::new(CompilerOptions::new(Dialect::HolyC, CompileMode::Jit));
    lx.push_str_source("t.hc", src);
    let unit = {
        let mut p = Parser::new(&mut lx);
        p.parse_unit()
    };
    let mut an = holyc_frontend::sema::analyze(&unit, &mut lx);
    let _ = &mut an;
    lx.diagnostics().iter().map(|d| d.id).collect()
}

/// The diagnostics of one lexer-only source (directives; no parse).
fn lex_ids_of(src: &str) -> Vec<DiagId> {
    let mut lx = Lexer::new(CompilerOptions::new(Dialect::HolyC, CompileMode::Jit));
    lx.push_str_source("t.hc", src);
    let _: Vec<holyc_frontend::lexer::Token> = lx.token_names().collect();
    lx.diagnostics().iter().map(|d| d.id).collect()
}

/// Asserts `id` is among the diagnostics of `src` (cascade noise from a
/// deliberately malformed source is tolerated; the identity is not).
fn assert_emits(src: &str, id: DiagId) {
    let ds = ids_of(src);
    assert!(ds.contains(&id), "{src:?} must emit {id:?}, got {ds:?}");
}

/// The syntactic and directive conditions, each with a source that
/// provokes exactly the catalogued condition.
#[test]
fn parser_and_directive_condition_triggers() {
    // HC-D043: `no_warn` name list without an identifier.
    assert_emits("no_warn 5;", DiagId::ExpectedComma);
    // HC-D046: `if` without its condition parentheses.
    assert_emits("if x; y;", DiagId::ExpectedLParen);
    // HC-D047: `goto` target is not an identifier.
    assert_emits("U0 f() { goto 5; }", DiagId::ExpectedIdentifier);
    // HC-D048: array dimension without its closing bracket.
    assert_emits("I64i x[2;", DiagId::MissingRBrack);
    // HC-D049: `asm` without its brace block.
    assert_emits("asm 5;", DiagId::ExpectedLBrace);
    // HC-D050: `asm {` never closes.
    assert_emits("asm {", DiagId::MissingRBrace);
    // HC-D051: EOF inside a parameter list.
    assert_emits("U0 g(I64i a, ", DiagId::ExpectedRParen);
    // HC-D052: constant-expression lane with a missing operand.
    assert_emits("#if 1 +;", DiagId::MissingExpression);
    // HC-D053: `do` without its `while`.
    assert_emits("do x=1; until (x);", DiagId::MissingWhile);
    // HC-D054: member offset without `=`.
    assert_emits("class A { $$ 4 U8 b; };", DiagId::ExpectedEquals);
    // HC-D055: `switch` without its header.
    assert_emits("U0 f() { switch x { } }", DiagId::ExpectedSwitchHeader);
    // HC-D056: function-pointer declarator without `*`.
    assert_emits("U0 g(I64i (fp)) { return 0; }", DiagId::ExpectedStar);
    // HC-D063: `sizeof` operand is neither a type nor a class name.
    assert_emits("sizeof(1+2);", DiagId::SizeOfOperandNotType);
    // HC-D064: `.` in a sizeof/offset path with no member name.
    assert_emits("sizeof(A.);", DiagId::SizeOfMemberMissing);
    // HC-D015: more than one base class.
    assert_emits(
        "class A { U8 a; }; class B { U8 b; }; class C : A, B { U8 c; };",
        DiagId::MultipleBaseClasses,
    );
    // HC-D008: member of undefined size (unspecified-dimension array).
    assert_emits("class A { U8 b[]; };", DiagId::SizeUndefined);
    // HC-C008: layout size computation overflow.
    assert_emits(
        "class A { U8 b[9223372036854775807]; U8 c; };",
        DiagId::ClassLayoutOverflow,
    );
    // HC-C004: `#exe`.
    let ds = lex_ids_of("#exe\n");
    assert!(ds.contains(&DiagId::ExeUnsupported), "{ds:?}");
    // HC-C005: `offset()` in the constant-expression lane.
    let ds = lex_ids_of("#if offset(A.b)\n");
    assert!(ds.contains(&DiagId::ConstOffsetUnsupported), "{ds:?}");
}

/// The `#include` depth guard (self-including file through the reader
/// callback): identity-asserted here as well as in the lexer's unit
/// tests, so the matrix has a workspace-level trigger reference.
#[test]
fn include_depth_trigger() {
    let mut lx = Lexer::new(CompilerOptions::new(Dialect::HolyC, CompileMode::Jit));
    lx.set_file_reader(Box::new(|name: &std::path::Path| {
        if name.to_string_lossy().ends_with("loop.HC") {
            Some(b"#include \"loop\"".to_vec())
        } else {
            None
        }
    }));
    lx.push_str_source("main.hc", "#include \"loop\"\n");
    let ds: Vec<Diagnostic> = lx.diagnostics().to_vec();
    let _: Vec<holyc_frontend::lexer::Token> = lx.token_names().collect();
    assert!(
        lx.diagnostics()
            .iter()
            .any(|d| d.id == DiagId::IncludeDepthExceeded),
        "{ds:?}"
    );
}

/// The `#define` depth guard (self-referential expansion).
#[test]
fn define_depth_trigger() {
    let ds = lex_ids_of("#define R R\nR");
    assert!(ds.contains(&DiagId::DefineDepthExceeded), "{ds:?}");
}

/// HC-D061 (`AssertFailed`): a known-false `#assert` warns; a true or
/// non-constant condition does not.
#[test]
fn assert_failed_trigger() {
    let ds = lex_ids_of("#assert 0;\n");
    assert!(ds.contains(&DiagId::AssertFailed), "{ds:?}");
    // Arithmetic that evaluates to false.
    let ds = lex_ids_of("#assert 1 == 2;\n");
    assert!(ds.contains(&DiagId::AssertFailed), "{ds:?}");
    // A true condition: no warning.
    let ds = lex_ids_of("#assert 1;\n");
    assert!(!ds.contains(&DiagId::AssertFailed), "{ds:?}");
    // A non-constant condition: the engine cannot conclude falsity —
    // no warning (the disposition is documented on the emitter).
    let ds = lex_ids_of("#assert x;\n");
    assert!(!ds.contains(&DiagId::AssertFailed), "{ds:?}");
}

/// HC-D071 (`LocalInitList`): a brace-list initializer on an
/// automatic-storage local is a language rule (brace lists are the
/// static-storage form). A static local takes the same list through
/// the static-storage lane — no diagnostic.
#[test]
fn local_init_list_trigger() {
    assert_emits("U0 f() { I64i a[2]={1,2}; }", DiagId::LocalInitList);
    assert_emits("U0 f() { U8 b[]={'h','i'}; }", DiagId::LocalInitList);
    // A static local keeps the static-storage form: no HC-D071.
    let ds = ids_of("U0 f() { static I64i s[2]={1,2}; }");
    assert!(!ds.contains(&DiagId::LocalInitList), "{ds:?}");
    // A single-expression local initializer is untouched.
    let ds = ids_of("U0 f() { I64i x=5; }");
    assert!(!ds.contains(&DiagId::LocalInitList), "{ds:?}");
}
