// SPDX-License-Identifier: AGPL-3.0-only
//! Corpus smoke tests — the M1 exit criterion "AST covers every
//! `Demo/*.HC`-shaped snippet in the corpus" (`docs/04-roadmap.md`).
//!
//! Per the roadmap these fixtures are **original rewrites**: they exercise
//! the same syntax *shapes* as the `Demo/*.HC` reference programs but are
//! written for this repository (the TempleOS tree is a read-only reference,
//! and its sources are not redistributed here). Each test cites the Demo
//! concept it mirrors. A snippet must parse **clean** (no diagnostics) for
//! the gate to hold.
//!
//! Known corpus feature outside M1's non-Doc scope: `Demo/MsgLoop.HC`
//! embeds a DolDoc `$LK,"…",A="…"$` link *inside* a string literal. The
//! reference's plain-mode lexer terminates that string at the first inner
//! `"`, so the snippet only makes sense in DolDoc (`.DD`) mode, which is
//! deferred; it is therefore not mirrored here. (Top-level `$…$` links are
//! skipped by the lexer — covered in `lex_golden.rs`.)

use holyc_frontend::dialect::CompilerOptions;
use holyc_frontend::lexer::Lexer;
use holyc_frontend::parser::Parser;
use holyc_frontend::parser::ast::Stmt;

/// Parse `src` and assert it yields no diagnostics and does not fail.
/// Returns the parsed unit for further shape assertions.
fn parse_clean(name: &str, src: &str) -> holyc_frontend::parser::ast::Unit {
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source(name, src);
    let mut p = Parser::new(&mut lx);
    let u = p.parse_unit();
    let failed = p.failed();
    drop(p);
    let diags: Vec<String> = lx
        .diagnostics()
        .iter()
        .map(|d| d.id.formatted(d.class))
        .collect();
    assert!(
        diags.is_empty() && !failed,
        "{name}: expected a clean parse, got diags={diags:?} failed={failed}"
    );
    u
}

/// `Demo/NullCase.HC` — a `switch` with null `case:` labels inside a `for`
/// loop, string-literal statements, `break`, and a top-level call.
#[test]
fn null_case_switch() {
    let src = "\
U0 ShowRank(I64 i)
{
  I64 k;
  for (k=0; k<6; k++)
    switch (k) {
      case: \"Cadet\\n\";   break;
      case: \"Ensign\\n\";  break;
      case: \"Lieutenant\\n\"; break;
      case 10: \"Commodore\\n\"; break;
      case: \"Admiral\\n\"; break;
    }
}

ShowRank(3);
";
    let u = parse_clean("NullCase-shape", src);
    assert_eq!(u.stmts.len(), 2);
    assert!(matches!(u.stmts[0], Stmt::FunDecl(_)));
    assert!(matches!(u.stmts[1], Stmt::Expr { .. }));
}

/// `Demo/Exceptions.HC` — `try`/`catch`, `throw(...)` (an ordinary call),
/// char-constant and string statements, adjacent-string concatenation,
/// `->` member access and pointer fields.
#[test]
fn try_catch_and_throw() {
    let src = "\
Bool Ask(I64 n)
{
  \"%d \",n;
  return TRUE;
}

U0 Inner()
{
  \"inner\\n\";
  if (Ask(1)) throw('Point1');
}

U0 Outer()
{
  \"outer\\n\"
  \"handling %c\\n\",Fs->except_ch;
  try {
    Inner;
    if (Ask(2)) throw('Point2');
  } catch {
    \"caught\\n\";
    Fs->catch_except=TRUE;
  }
}

Outer;
";
    let u = parse_clean("Exceptions-shape", src);
    assert_eq!(u.stmts.len(), 4);
}

/// `Demo/Define.HC` — string statements with comma arguments, `while` with
/// `break`, `return`, and pointer declarations (`U8 *st;`).
#[test]
fn string_stmt_with_args_and_loop() {
    let src = "\
Bool Choose()
{
  Bool res;
  U8 *st;
  I64 i;
  while (TRUE) {
    \"%S %S?\",\"EXIT\",\"YES_NO\";
    st=GetStr;
    i=DefineMatch(st,\"LST\",LMF_IGNORE_CASE);
    if (i>=0) {
      res=i;
      break;
    }
    Free(st);
  }
  return res;
}

Choose;
";
    let u = parse_clean("Define-shape", src);
    assert_eq!(u.stmts.len(), 2);
}

/// `Demo/ClassMeta.HC` — a class with member metadata (`print_str "…"
/// dft_val …`), a function-pointer member, a `lastclass` default argument,
/// a postfix cast of a call, and a `(*fp)(...)` indirect call.
#[test]
fn class_member_metadata_and_funptr() {
    let src = "\
class Rec
{
  I64 age    print_str \"%2d\" dft_val 38;
  I64 rank   print_str \"%1d\" dft_val 6/2 output_fun &RankOut;
  U0 (*dist)(Rec *p);
};

U0 RankOut(I64 i)
{
  \" %z\",i,\"a\\0b\\0c\";
}

U0 Dump(U8 *base,U8 *name=lastclass)
{
  I64 *q;
  U0 (*fp)(I64 i);
  if (!base) return;
  q=base;
  fp=RankOut;
  (*fp)(*q);
  \" val:%5.2f\",q(0)(F64);
}

Rec r1;
Dump(&r1);
";
    let u = parse_clean("ClassMeta-shape", src);
    assert!(matches!(u.stmts[0], Stmt::ClassDecl(_)));
}

/// `Demo/LastClass.HC` — class member arrays (`U8 name[32];`), a recursive
/// self-pointer member, a trailing var list (`} a;`), and a `lastclass`
/// default argument.
#[test]
fn class_member_arrays_and_tail_vars() {
    let src = "\
class Student
{
  Student *next;
  I64 age;
  U8 name[32];
} a;

class School
{
  U8 name[32];
  Student *students;
} s;

I64 i;
";
    let u = parse_clean("LastClass-shape", src);
    assert_eq!(u.stmts.len(), 3);
    assert!(matches!(u.stmts[0], Stmt::ClassDecl(_)));
    assert!(matches!(u.stmts[1], Stmt::ClassDecl(_)));
    assert!(matches!(u.stmts[2], Stmt::VarDecl(_)));
}

/// `Demo/GlblVars.HC` — aggregate initializers, including a nested
/// brace-init list and a dynamic (expression) element.
#[test]
fn aggregate_initializers() {
    let src = "\
class Point
{
  I32 x;
  U8 name[8];
};

Point grid[]={
  {10,\"Name1\"},
  {(tS%10.0)*100,\"Name2\"},
  {30,\"Name3\"}
};

I64 hist[4] = {1,2,3,4};
";
    let u = parse_clean("GlblVars-shape", src);
    assert_eq!(u.stmts.len(), 3);
}

/// `Demo/MagicPairs.HC` — the empty-char variable marker (`'' NAME;`) and
/// mixed expression statements.
#[test]
fn empty_char_marker() {
    let src = "\
U0 Paint()
{
  I64 c;
  '\\n';
  '' CH_SPACE;
  \"row %d\\n\",c;
}

Paint;
";
    let u = parse_clean("MagicPairs-shape", src);
    assert_eq!(u.stmts.len(), 2);
}

/// `Demo/Directives.HC` — the directive family the lexer handles:
/// `#define` string/numeric consts, the `#if` family (`#if`/`#ifaot`/
/// `#ifjit`/`#endif`), `#assert` (parsed, not evaluated at M1) and
/// `#help_index`. (`#include` needs the injectable stream stack and a real
/// file, so it is covered in `lex_golden.rs` rather than here.)
#[test]
fn directives() {
    let src = "\
#define MAX 32
#define NAME \"holyc\"
#if MAX
#define ALT 1
#endif
#assert MAX > 1;
#help_index \"Math\";

I64 v = MAX;
";
    // `#if MAX` (MAX=32) includes the guarded define; `#assert` parses and
    // leaves its `;`; the unit keeps the variable.
    let u = parse_clean("Directives-shape", src);
    assert!(!u.stmts.is_empty());
}

/// Expression-shape coverage mirroring the corpus: precedence, postfix
/// casts, `sizeof`/`offset`, ternary-free conditionals, do/while, labels
/// and `goto`, `lock{}`, and an in-function `asm{}` block.
#[test]
fn expression_and_statement_shapes() {
    let src = "\
class Rec { I64 field; };
U0 Mix(I64 *p,I64 n)
{
  I64 a,b;
  a = n*2+1;
  b = a<<2 | a>>1 & 0xFF;
  a = (b+1)(I64i);
  if (sizeof(I64) == 8) a = offset(Rec.field);
  do {
    a--;
  } while (a > 0);
  lock {
    a = b;
  }
  asm {
    MOV RAX, 1;
  }
top:
  goto top;
  return;
}
";
    // `offset(Rec.field)` needs at least one `.member` level (the
    // reference's `offset(classname.member)`,
    // `research/holyc/03-types-classes-layout.md`:197); unknown type names
    // are accepted at M1 (semantic resolution is M2).
    let _ = parse_clean("expression-shape", src);
}
