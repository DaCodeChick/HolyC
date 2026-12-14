// SPDX-License-Identifier: AGPL-3.0-only
//! Parser snapshot suite — one fixture per documented grammar quirk, each
//! citing its corpus ID (`research/holyc/conformance/0{2,3,4,5}-*.md`).
//!
//! A "snapshot" here is a source fixture plus the asserted AST shape (clean
//! parses) or the asserted diagnostic identities (rejected parses). Diagnostics
//! are the typed [`holyc_frontend::diag::DiagId`] conditions.

use holyc_frontend::diag::DiagId;
use holyc_frontend::dialect::CompilerOptions;
use holyc_frontend::lexer::Lexer;
use holyc_frontend::parser::Parser;
use holyc_frontend::parser::ast::{
    AssignOp, BinOp, Bind, ClassMember, Expr, ExprLit, PostOp, Stmt, SwitchItem, UnOp,
};

/// Parse `src`; panics on any diagnostic (for clean-parse fixtures).
fn unit_of(src: &str) -> holyc_frontend::parser::ast::Unit {
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("snap.hc", src);
    let mut p = Parser::new(&mut lx);
    let u = p.parse_unit();
    let failed = p.failed();
    drop(p);
    let diags: Vec<String> = lx.diagnostics().iter().map(|d| d.id.formatted()).collect();
    assert!(
        diags.is_empty(),
        "expected clean parse of {src:?}, got {diags:?}"
    );
    assert!(!failed);
    u
}

/// Parse `src`; returns the diagnostic IDs and the parse-failure flag.
fn errs_of(src: &str) -> (Vec<DiagId>, bool) {
    let mut lx = Lexer::new(CompilerOptions::default());
    lx.push_str_source("snap.hc", src);
    let mut p = Parser::new(&mut lx);
    let _ = p.parse_unit();
    let failed = p.failed();
    drop(p);
    let ids: Vec<_> = lx.diagnostics().iter().map(|d| d.id).collect();
    (ids, failed)
}

fn one(u: &holyc_frontend::parser::ast::Unit) -> &Stmt {
    assert_eq!(u.stmts.len(), 1, "expected exactly one statement");
    &u.stmts[0]
}

// ---------------------------------------------------------------------------
// HC-STM-01 — statement forms; no `continue`.
// ---------------------------------------------------------------------------

#[test]
fn hc_stm_01_no_continue_keyword() {
    // HC-STM-01: there is no `continue` keyword; it is an ordinary
    // identifier (expression statement at M1).
    let u = unit_of("U0 F() { continue; }");
    let Stmt::FunDecl(f) = one(&u) else { panic!() };
    let body = f.body.as_ref().unwrap();
    assert!(matches!(&body.stmts[0], Stmt::Expr { .. }));
}

// ---------------------------------------------------------------------------
// HC-STM-02 — single-statement bodies.
// ---------------------------------------------------------------------------

#[test]
fn hc_stm_02_single_statement_bodies() {
    // HC-STM-02: if/while/for bodies are single statements (no brace
    // requirement); a `;` body is an empty expression statement.
    let u = unit_of("if (a) b=1; else b=2;");
    let Stmt::If { els, .. } = one(&u) else {
        panic!()
    };
    assert!(els.is_some());
    let u = unit_of("while (a);");
    let Stmt::While { body, .. } = one(&u) else {
        panic!()
    };
    // The `;` body is an empty block at M1 (no distinct empty-stmt node).
    assert!(matches!(&**body, Stmt::Block(b) if b.stmts.is_empty()));
}

// ---------------------------------------------------------------------------
// HC-STM-03 — do..while trailing semicolon.
// ---------------------------------------------------------------------------

#[test]
fn hc_stm_03_do_while_requires_semicolon() {
    // HC-STM-03: `do ... while (expr);` — the trailing `;` is required
    // (`Compiler/PrsStmt.HC`:525–526).
    let u = unit_of("U0 F() { do a=1; while (b); }");
    let Stmt::FunDecl(f) = one(&u) else { panic!() };
    let body = f.body.as_ref().unwrap();
    assert!(matches!(&body.stmts[0], Stmt::DoWhile { .. }));
    // Missing trailing `;` → "Missing ';' at".
    let (ids, failed) = errs_of("U0 F() { do a=1; while (b) }");
    assert!(failed);
    assert!(ids.contains(&DiagId::MissingSemi));
}

// ---------------------------------------------------------------------------
// HC-STM-04 — for sections.
// ---------------------------------------------------------------------------

#[test]
fn hc_stm_04_for_sections() {
    // HC-STM-04: three sections; each may be empty (`for (;;)`).
    let u = unit_of("for (;;);");
    let Stmt::For {
        init,
        cond,
        update,
        body,
        ..
    } = one(&u)
    else {
        panic!()
    };
    assert!(init.is_none() && cond.is_none() && update.is_none());
    assert!(matches!(&**body, Stmt::Block(b) if b.stmts.is_empty()));
    let u = unit_of("for (i=0; i<4; i++) x;");
    let Stmt::For {
        init, cond, update, ..
    } = one(&u)
    else {
        panic!()
    };
    assert!(init.is_some() && cond.is_some() && update.is_some());
}

// ---------------------------------------------------------------------------
// HC-STM-05/05a/06/10 — switch forms.
// ---------------------------------------------------------------------------

#[test]
fn hc_stm_05_switch_forms() {
    // HC-STM-05: `switch (expr) { case C: ... default: ... }`; HC-STM-10:
    // `default:` is optional.
    let u = unit_of("U0 F(I64 x) { switch (x) { case 1: a=1; } }");
    let Stmt::FunDecl(f) = one(&u) else { panic!() };
    let body = f.body.as_ref().unwrap();
    let Stmt::Switch(sw) = &body.stmts[0] else {
        panic!()
    };
    assert!(!sw.nobound);
    assert!(matches!(&sw.items[0], SwitchItem::Case { hi: None, .. }));
    // Unbound form `switch [expr]`.
    let u = unit_of("U0 F(I64 x) { switch [x] { case 1: a=1; } }");
    let Stmt::FunDecl(f) = one(&u) else { panic!() };
    let body = f.body.as_ref().unwrap();
    let Stmt::Switch(sw) = &body.stmts[0] else {
        panic!()
    };
    assert!(sw.nobound);
}

#[test]
fn hc_stm_05a_start_end_subswitch() {
    // HC-STM-05a: `start:` opens a sub-switch group, `end:` closes it;
    // a missing `end:` raises "Missing 'end' at" (ID 22).
    let u = unit_of("U0 F(I64 x) { switch (x) { start: a=1; end: case 1: b=2; } }");
    let Stmt::FunDecl(f) = one(&u) else { panic!() };
    let body = f.body.as_ref().unwrap();
    let Stmt::Switch(sw) = &body.stmts[0] else {
        panic!()
    };
    assert!(matches!(&sw.items[0], SwitchItem::Start { .. }));
    assert!(matches!(&sw.items[1], SwitchItem::End { .. }));
    let (ids, failed) = errs_of("U0 F(I64 x) { switch (x) { start: a=1; } }");
    assert!(failed);
    assert!(ids.contains(&DiagId::MissingSwitchEnd));
}

#[test]
fn hc_stm_06_case_labels() {
    // HC-STM-06: `case <const>:`, the `...` range form, and the bare
    // `case:` (null case). The `..` two-dot form is NOT accepted between
    // case values (the switch requires TK_ELLIPSIS, `PrsStmt.HC`:697).
    let u = unit_of(
        "U0 F(I64 x) { switch (x) { case: c=0; case 1: a=1; case 2...5: b=2; default: d=3; } }",
    );
    let Stmt::FunDecl(f) = one(&u) else { panic!() };
    let body = f.body.as_ref().unwrap();
    let Stmt::Switch(sw) = &body.stmts[0] else {
        panic!()
    };
    assert!(matches!(&sw.items[0], SwitchItem::NullCase { .. }));
    assert!(matches!(&sw.items[1], SwitchItem::Case { hi: None, .. }));
    assert!(matches!(&sw.items[2], SwitchItem::Case { hi: Some(_), .. }));
    assert!(matches!(&sw.items[3], SwitchItem::Default { .. }));
    // `case 1..5:` → the DOT_DOT token hits "Expecting ':' at" (ID 45).
    let (ids, failed) = errs_of("U0 F(I64 x) { switch (x) { case 1..5: a=1; } }");
    assert!(failed);
    assert!(ids.contains(&DiagId::ExpectedColon));
}

// ---------------------------------------------------------------------------
// HC-STM-12 — try/catch.
// ---------------------------------------------------------------------------

#[test]
fn hc_stm_12_try_catch() {
    // HC-STM-12: both blocks required; a missing `catch` raises
    // "Missing 'catch' at" (ID 23).
    let u = unit_of("U0 F() { try { a=1; } catch { b=2; } }");
    let Stmt::FunDecl(f) = one(&u) else { panic!() };
    let body = f.body.as_ref().unwrap();
    assert!(matches!(&body.stmts[0], Stmt::Try { .. }));
    let (ids, failed) = errs_of("U0 F() { try { a=1; } }");
    assert!(failed);
    assert!(ids.contains(&DiagId::MissingCatch));
}

// ---------------------------------------------------------------------------
// HC-STM-16 — lock.
// ---------------------------------------------------------------------------

#[test]
fn hc_stm_16_lock() {
    // HC-STM-16: `lock{...}` (a single statement; braces not required).
    let u = unit_of("U0 F() { lock a=1; }");
    let Stmt::FunDecl(f) = one(&u) else { panic!() };
    let body = f.body.as_ref().unwrap();
    assert!(matches!(&body.stmts[0], Stmt::Lock { .. }));
}

// ---------------------------------------------------------------------------
// HC-STM-17 — asm blocks (parse-only capture).
// ---------------------------------------------------------------------------

#[test]
fn hc_stm_17_asm_blocks() {
    // HC-STM-17: in-function and global asm blocks parse; the token capture
    // is raw (M4).
    let u = unit_of("U0 F() { asm { MOV RAX, 1; } }");
    let Stmt::FunDecl(f) = one(&u) else { panic!() };
    let body = f.body.as_ref().unwrap();
    assert!(matches!(&body.stmts[0], Stmt::Asm(_)));
    let u = unit_of("asm { NOP; }");
    assert!(matches!(one(&u), Stmt::Asm(_)));
}

// ---------------------------------------------------------------------------
// HC-STM-18 — extern-family guards.
// ---------------------------------------------------------------------------

#[test]
fn hc_stm_18_extern_not_allowed_in_fun() {
    // HC-STM-18: `extern` inside a function raises "Not allowed in fun"
    // (ID 30, `Compiler/PrsStmt.HC`:994–995).
    let (ids, failed) = errs_of("U0 F() { extern I64 G(); }");
    assert!(failed);
    assert!(ids.contains(&DiagId::NotAllowedInFun));
}

#[test]
fn hc_stm_19a_underscore_extern_import() {
    // HC-STM-19a: `_extern`/`_import` bind a system sym; the target must
    // start with `_` (M1 checks the shape and reports
    // [`holyc_frontend::diag::DiagId::ExpectedSystemSymbol`] otherwise —
    // M2 validates the sym itself).
    let u = unit_of("_extern _Sys I64 Foo();");
    let Stmt::Extern(e) = one(&u) else { panic!() };
    let Bind::UnderscoreExtern(id) = &e.bind else {
        panic!("expected `_extern` binding with target, got {:?}", e.bind)
    };
    assert_eq!(&*id.name, "_Sys");
}

// ---------------------------------------------------------------------------
// HC-STM-20 — interleaved declarations.
// ---------------------------------------------------------------------------

#[test]
fn hc_stm_20_interleaved_declarations() {
    // HC-STM-20: declarations may appear interleaved with statements.
    let u = unit_of("U0 F() { I64 a; a=1; I64 b; b=2; }");
    let Stmt::FunDecl(f) = one(&u) else { panic!() };
    let body = f.body.as_ref().unwrap();
    assert_eq!(body.stmts.len(), 4);
    assert!(matches!(&body.stmts[0], Stmt::VarDecl(_)));
    assert!(matches!(&body.stmts[1], Stmt::Expr { .. }));
}

// ---------------------------------------------------------------------------
// HC-STM-22 — top-level statements.
// ---------------------------------------------------------------------------

#[test]
fn hc_stm_22_top_level_statements() {
    // HC-STM-22: top-level statements are parsed and collected (execution
    // lands in M3).
    let u = unit_of("I64 x;\nx=42;\nPrint(\"hi\");");
    assert_eq!(u.stmts.len(), 3);
    assert!(matches!(u.stmts[0], Stmt::VarDecl(_)));
    assert!(matches!(u.stmts[1], Stmt::Expr { .. }));
}

// ---------------------------------------------------------------------------
// HC-EXP-01/02/03/04 — precedence and associativity.
// ---------------------------------------------------------------------------

#[test]
fn hc_exp_01_02_precedence_ordering() {
    // HC-EXP-01/02: `|` binds tighter than `+`; shifts bind tighter than
    // `*` (the reference table, `Compiler/CInit.HC`:287–312).
    // `|` binds tighter than `+`: `a|b+c` groups as `(a|b)+c`.
    let u = unit_of("a|b+c;");
    let Stmt::Expr { expr, .. } = one(&u) else {
        panic!()
    };
    let Expr::Binary { op, lhs, rhs, .. } = expr else {
        panic!()
    };
    assert!(matches!(op, BinOp::Add));
    assert!(matches!(lhs.as_ref(), Expr::Binary { op: BinOp::Or, .. }));
    assert!(matches!(rhs.as_ref(), Expr::Ident(_)));

    // Shifts bind tighter than `*`: `a*b<<c` groups as `a*(b<<c)`.
    let u = unit_of("a*b<<c;");
    let Stmt::Expr { expr, .. } = one(&u) else {
        panic!()
    };
    let Expr::Binary { op, lhs, rhs, .. } = expr else {
        panic!()
    };
    assert!(matches!(op, BinOp::Mul));
    assert!(matches!(lhs.as_ref(), Expr::Ident(_)));
    assert!(matches!(rhs.as_ref(), Expr::Binary { op: BinOp::Shl, .. }));
}

#[test]
fn hc_exp_03_power_right_associative() {
    // HC-EXP-03: `` ` `` is right-associative.
    let u = unit_of("a`b`c;");
    let Stmt::Expr { expr, .. } = one(&u) else {
        panic!()
    };
    let Expr::Binary { op, lhs, rhs, .. } = expr else {
        panic!()
    };
    assert!(matches!(op, BinOp::Pow));
    assert!(matches!(lhs.as_ref(), Expr::Ident(_)));
    assert!(matches!(rhs.as_ref(), Expr::Binary { op: BinOp::Pow, .. }));
}

#[test]
fn hc_exp_04_assignment_right_associative() {
    // HC-EXP-04: assignment operators are right-associative.
    let u = unit_of("a=b=c;");
    let Stmt::Expr { expr, .. } = one(&u) else {
        panic!()
    };
    let Expr::Assign {
        op, target, value, ..
    } = expr
    else {
        panic!()
    };
    assert!(matches!(op, AssignOp::Equ));
    assert!(matches!(
        value.as_ref(),
        Expr::Assign {
            op: AssignOp::Equ,
            ..
        }
    ));
    assert!(matches!(target.as_ref(), Expr::Ident(_)));
}

#[test]
fn hc_exp_05_xor_xor_tier() {
    // HC-EXP-05: `^^` has its own tier between `||` (looser) and `&&`
    // (tighter): the ladder is `||` < `^^` < `&&`, so `a&&b^^c` groups as
    // `(a && b) ^^ c`.
    let u = unit_of("a&&b^^c;");
    let Stmt::Expr { expr, .. } = one(&u) else {
        panic!()
    };
    // Reference ladder: `^^` is looser than `&&` → `a && (b ^^ c)`? No —
    // the ladder is or_or > xor_xor > and_and, so `^^` binds LOOSER than
    // `&&`: `(a && b) ^^ c`.
    let Expr::Binary { op, .. } = expr else {
        panic!()
    };
    assert!(matches!(op, BinOp::XorXor));
}

// ---------------------------------------------------------------------------
// HC-EXP-07 — `$$`.
// ---------------------------------------------------------------------------

#[test]
fn hc_exp_07_dollar_expression() {
    let u = unit_of("a=$$;");
    let Stmt::Expr { expr, .. } = one(&u) else {
        panic!()
    };
    let Expr::Assign { value, .. } = expr else {
        panic!()
    };
    assert!(matches!(value.as_ref(), Expr::Dollar { .. }));
}

// ---------------------------------------------------------------------------
// HC-EXP-08 — no ternary.
// ---------------------------------------------------------------------------

#[test]
fn hc_exp_08_no_ternary() {
    // HC-EXP-08: no conditional operator; `a?b:c` is not a valid
    // expression (M1: the `?` has no operator role → missing-`;` or
    // missing-expression at the statement level).
    let (_, failed) = errs_of("a?b:c;");
    assert!(failed);
}

// ---------------------------------------------------------------------------
// HC-EXP-15 / HC-FUN-17 — variadic calls and declarations.
// ---------------------------------------------------------------------------

#[test]
fn hc_exp_15_variadic() {
    // HC-EXP-15: `...` after a parameter list is the variable-args form.
    let u = unit_of("U0 F(I64 a, ...);");
    let Stmt::FunDecl(f) = one(&u) else { panic!() };
    assert!(f.variadic);
    assert_eq!(f.params.len(), 1);
}

// ---------------------------------------------------------------------------
// HC-EXP-18 — `op=` desugars at the parse level.
// ---------------------------------------------------------------------------

#[test]
fn hc_exp_18_op_assign_forms() {
    for (src, op) in [
        ("a+=b;", AssignOp::Add),
        ("a-=b;", AssignOp::Sub),
        ("a*=b;", AssignOp::Mul),
        ("a/=b;", AssignOp::Div),
        ("a%=b;", AssignOp::Mod),
        ("a&=b;", AssignOp::BitAnd),
        ("a|=b;", AssignOp::Or),
        ("a^=b;", AssignOp::Xor),
        ("a<<=b;", AssignOp::Shl),
        ("a>>=b;", AssignOp::Shr),
    ] {
        let u = unit_of(src);
        let Stmt::Expr { expr, .. } = one(&u) else {
            panic!("{src}")
        };
        let Expr::Assign { op: got, .. } = expr else {
            panic!("{src}")
        };
        assert_eq!(*got, op, "{src}");
    }
}

// ---------------------------------------------------------------------------
// HC-FUN-01/02/03 — function syntax, params, default args.
// ---------------------------------------------------------------------------

#[test]
fn hc_fun_03_default_args_and_empty_slots() {
    // HC-FUN-03: default arguments; F23 empty call slots (`Test(,3);`).
    let u = unit_of("U0 Test(I64 a=1, I64 b=2);");
    let Stmt::FunDecl(f) = one(&u) else { panic!() };
    assert!(f.params[0].init.is_some());
    assert!(f.params[1].init.is_some());
    let u = unit_of("Test(,3);");
    let Stmt::Expr { expr, .. } = one(&u) else {
        panic!()
    };
    let Expr::Call { args, .. } = expr else {
        panic!()
    };
    assert_eq!(args.len(), 2);
    assert!(args[0].expr.is_none()); // empty slot
    assert!(args[1].expr.is_some());
}

#[test]
fn hc_fun_02_no_arrays_in_params() {
    // HC-FUN-02: arrays are not allowed in fun args (ID 31,
    // `Compiler/PrsVar.HC`:257).
    let (ids, failed) = errs_of("U0 F(I64 a[4]);");
    assert!(failed);
    assert!(ids.contains(&DiagId::ArrayParameter));
}

// ---------------------------------------------------------------------------
// HC-FUN-18/19 — function pointers.
// ---------------------------------------------------------------------------

#[test]
fn hc_fun_18_function_pointer_declarators() {
    // HC-FUN-18: `Type (*fp)(args)`.
    let u = unit_of("I64 (*fp)(I64 a);");
    let Stmt::VarDecl(v) = one(&u) else { panic!() };
    assert!(matches!(
        &v.ty.base,
        holyc_frontend::parser::ast::TyBase::FunPtr(_)
    ));
    assert_eq!(&*v.name.as_ref().unwrap().name, "fp");
}

// ---------------------------------------------------------------------------
// HC-EXP postfix cast / prefix-cast rejection (ID 10).
// ---------------------------------------------------------------------------

#[test]
fn postfix_cast_only() {
    // `Doc/HolyC.DD`: casting is postfix; the prefix form is rejected.
    let u = unit_of("U0 F() { x=y(I64i); }");
    let Stmt::FunDecl(f) = one(&u) else { panic!() };
    let body = f.body.as_ref().unwrap();
    assert!(matches!(
        &body.stmts[0],
        Stmt::Expr {
            expr: Expr::Assign { value, .. },
            ..
        } if matches!(value.as_ref(), Expr::Cast { .. })
    ));
    // The prefix form `(I64i)y` is rejected ("Use TempleOS postfix
    // typecasting at ", `PrsExp.HC`:728–731).
    let (ids, failed) = errs_of("x=(I64i)y;");
    assert!(failed);
    assert!(ids.contains(&DiagId::PrefixCast));
}

// ---------------------------------------------------------------------------
// HC-STM-19 / labels — duplicate labels are M2; global labels rejected.
// ---------------------------------------------------------------------------

#[test]
fn labels_and_goto() {
    let u = unit_of("U0 F() { top: a=1; goto top; }");
    let Stmt::FunDecl(f) = one(&u) else { panic!() };
    let body = f.body.as_ref().unwrap();
    // The reference keeps labels flat: `top:` is its own statement and
    // `a=1;` follows as a sibling.
    assert!(matches!(&body.stmts[0], Stmt::Label { .. }));
    assert!(matches!(&body.stmts[1], Stmt::Expr { .. }));
    assert!(matches!(&body.stmts[2], Stmt::Goto { .. }));
    // A label at file scope raises "No global labels at " (ID 28).
    let (ids, failed) = errs_of("top: a=1;");
    assert!(failed);
    assert!(ids.contains(&DiagId::LabelAtGlobalScope));
}

// ---------------------------------------------------------------------------
// break context (ID 25) and return context (ID 26).
// ---------------------------------------------------------------------------

#[test]
fn break_and_return_contexts() {
    let u = unit_of("U0 F() { while (a) break; }");
    assert!(matches!(one(&u), Stmt::FunDecl(_)));
    let (ids, failed) = errs_of("break;");
    assert!(failed);
    assert!(ids.contains(&DiagId::BreakNotAllowed));
    let (ids, failed) = errs_of("return;");
    assert!(failed);
    assert!(ids.contains(&DiagId::ReturnValueOutsideFun));
}

// ---------------------------------------------------------------------------
// HC-TYP — class/union shapes.
// ---------------------------------------------------------------------------

#[test]
fn hc_typ_class_union_shapes() {
    // `$$=` member offsets, anonymous unions, trailing var lists.
    let u = unit_of("class C { I64 a; $$=8; union { I64 x; }; } c1;");
    let Stmt::ClassDecl(c) = one(&u) else {
        panic!()
    };
    assert!(matches!(c.members[0], ClassMember::Var(_)));
    assert!(matches!(c.members[1], ClassMember::Offset(_)));
    assert!(matches!(c.members[2], ClassMember::Union(_)));
    assert_eq!(c.tail_vars.len(), 1);
}

// ---------------------------------------------------------------------------
// HC-EXP-14 — calls and empty arg lists.
// ---------------------------------------------------------------------------

#[test]
fn hc_exp_14_call_forms() {
    let u = unit_of("F();F(1);F(,2);");
    assert_eq!(u.stmts.len(), 3);
    // third statement: `F(,2)` — two slots, the first empty.
    let Stmt::Expr {
        expr: Expr::Call { args, .. },
        ..
    } = &u.stmts[2]
    else {
        panic!()
    };
    // `F(,2)`: two slots, the first empty (default-argument call form).
    assert_eq!(args.len(), 2);
    assert!(args[0].expr.is_none());
}

// ---------------------------------------------------------------------------
// Unary operators, including the no-op unary `+` (PrsExp.HC:745).
// ---------------------------------------------------------------------------

#[test]
fn unary_forms() {
    let u = unit_of("a=+b;");
    let Stmt::Expr { expr, .. } = one(&u) else {
        panic!()
    };
    let Expr::Assign { value, .. } = expr else {
        panic!()
    };
    assert!(matches!(value.as_ref(), Expr::Unary { op: UnOp::Plus, .. }));
    let u = unit_of("a=-b;");
    let Stmt::Expr { expr, .. } = one(&u) else {
        panic!()
    };
    let Expr::Assign { value, .. } = expr else {
        panic!()
    };
    assert!(matches!(value.as_ref(), Expr::Unary { op: UnOp::Neg, .. }));
}

// ---------------------------------------------------------------------------
// Postfix ++/--.
// ---------------------------------------------------------------------------

#[test]
fn postfix_inc_dec() {
    let u = unit_of("a++;--b;");
    assert_eq!(u.stmts.len(), 2);
    assert!(matches!(
        &u.stmts[0],
        Stmt::Expr {
            expr: Expr::PostIncDec {
                op: PostOp::Inc,
                ..
            },
            ..
        }
    ));
    // `--b` is the prefix form (`UnOp::PreDec`, `PrsExp.HC`:740s).
    assert!(matches!(
        &u.stmts[1],
        Stmt::Expr {
            expr: Expr::Unary {
                op: UnOp::PreDec,
                ..
            },
            ..
        }
    ));
}

// ---------------------------------------------------------------------------
// HC-LEX-15 parser side — `..` range only in switch (HC-EXP-06).
// ---------------------------------------------------------------------------

#[test]
fn hc_exp_06_dotdot_not_a_general_operator() {
    // HC-EXP-06: `..` is usable only in switch case ranges; elsewhere it
    // is not an expression operator (M1: parse failure).
    let (_, failed) = errs_of("a=1..5;");
    assert!(failed);
}

// ---------------------------------------------------------------------------
// Literals in expression position.
// ---------------------------------------------------------------------------

#[test]
fn literal_statements() {
    // Bare string/char statements are implicit Print/PutChars calls: the
    // literal is the format, with no further arguments (`PrsStmt`:1201–1203
    // → `PrsFunCall(cc,NULL,…)`). The Print vs PutChars choice is M2 sema.
    let u = unit_of("\"hi\";");
    let Stmt::Expr { expr, .. } = one(&u) else {
        panic!()
    };
    assert!(matches!(
        expr,
        Expr::ImplicitCall {
            fmt,
            args,
            ..
        } if matches!(**fmt, Expr::Lit(ExprLit::Str(_))) && args.is_empty()
    ));
    let u = unit_of("'c';");
    let Stmt::Expr { expr, .. } = one(&u) else {
        panic!()
    };
    assert!(matches!(
        expr,
        Expr::ImplicitCall {
            fmt,
            args,
            ..
        } if matches!(**fmt, Expr::Lit(ExprLit::Char(_))) && args.is_empty()
    ));
}

// ---------------------------------------------------------------------------
// HC-EXP — implicit Print/PutChars call forms (comma args, `""`/`''`
// variable-format markers, adjacent-string concatenation).
// ---------------------------------------------------------------------------

#[test]
fn implicit_call_comma_args() {
    // `"fmt", a, b;` — the format plus comma-separated arguments.
    let u = unit_of("\"%d %d\",a,b;");
    let Stmt::Expr { expr, .. } = one(&u) else {
        panic!()
    };
    let Expr::ImplicitCall { fmt, args, .. } = expr else {
        panic!()
    };
    assert!(matches!(**fmt, Expr::Lit(ExprLit::Str(_))));
    assert_eq!(args.len(), 2);
    assert!(args[0].expr.is_some() && args[1].expr.is_some());
}

#[test]
fn implicit_call_empty_string_marker() {
    // `"" print_str,*q;` — the empty string is the variable-format marker
    // (`PrsExp.HC`:404–406); `print_str` is the format, `*q` an argument.
    // Note the absent comma between `""` and `print_str`.
    let u = unit_of("\"\" print_str,*q;");
    let Stmt::Expr { expr, .. } = one(&u) else {
        panic!()
    };
    let Expr::ImplicitCall { fmt, args, .. } = expr else {
        panic!()
    };
    assert!(matches!(**fmt, Expr::Ident(_)));
    assert_eq!(args.len(), 1);
}

#[test]
fn implicit_call_empty_char_marker() {
    // `'' CH_SPACE;` — the empty char constant is the variable-char marker
    // (`PrsExp.HC`:396–398); `CH_SPACE` is the format (`Demo/MagicPairs.HC`).
    let u = unit_of("'' CH_SPACE;");
    let Stmt::Expr { expr, .. } = one(&u) else {
        panic!()
    };
    let Expr::ImplicitCall { fmt, args, .. } = expr else {
        panic!()
    };
    assert!(matches!(**fmt, Expr::Ident(_)));
    assert!(args.is_empty());
}

#[test]
fn adjacent_string_concatenation() {
    // `"a" "b"` concatenates into one string token value (`LexExtStr`,
    // `Compiler/LexLib.HC`:248–273); the lexer still emits two tokens.
    let u = unit_of("\"D2 hndlr\\n\" \"Ch:%c\\n\",x;");
    let Stmt::Expr { expr, .. } = one(&u) else {
        panic!()
    };
    let Expr::ImplicitCall { fmt, args, .. } = expr else {
        panic!()
    };
    match &**fmt {
        Expr::Lit(ExprLit::Str(s)) => assert_eq!(&**s, "D2 hndlr\nCh:%c\n"),
        other => panic!("{other:?}"),
    }
    assert_eq!(args.len(), 1);
}

// ---------------------------------------------------------------------------
// HC-TYP-03 — F32/UF32/UF64 are not types (permanent //Not implemented).
// ---------------------------------------------------------------------------

#[test]
fn hc_typ_03_f32_rejected() {
    // `RT_F32`/`RT_UF32` `//Not implemented`, `RT_UF64` `//Fictitious`
    // (`Kernel/KernelA.HH`:1575–1578): they never enter the symbol
    // table, so type position raises "Expecting type at " (ID 35).
    for src in [
        "F32 x;",
        "UF32 z;",
        "UF64 w;",
        "U0 F(F32 a);",
        "class C { F32 m; }",
    ] {
        let (ids, failed) = errs_of(src);
        assert!(failed, "{src}");
        assert!(ids.contains(&DiagId::ExpectedType), "{src}: {ids:?}");
    }
    // A unit-local `class F32 {...}` shadows the rejection (the name then
    // exists in the hash table, as in the reference). The class is declared
    // with a `;` terminator; `F32 x;` is a separate statement.
    let u = unit_of("class F32 { I64 a; };\nF32 x;");
    assert_eq!(u.stmts.len(), 2);
    assert!(matches!(u.stmts[0], Stmt::ClassDecl(_)));
    assert!(matches!(u.stmts[1], Stmt::VarDecl(_)));
}

// ---------------------------------------------------------------------------
// Bit fields are not part of HolyC.
// ---------------------------------------------------------------------------

#[test]
fn bit_fields_rejected() {
    // `I64 x:3;` — the `:` after a declarator is not consumed by the
    // declaration machinery → parse failure (the reference has no bit-field
    // production at all).
    let (_, failed) = errs_of("I64 x:3;");
    assert!(failed);
}

// ---------------------------------------------------------------------------
// `dft` is not a spelling of `default` (HC-STM-05).
// ---------------------------------------------------------------------------

#[test]
fn dft_is_not_default_keyword() {
    // `KW_DFT` is only the C-macro abbreviation for keyword code 24
    // (`Compiler/CompilerA.HH`:263); `dft` lexes as TK_IDENT and inside a
    // switch falls to the reference's `default: PrsStmt(...)` arm — a
    // label statement, NOT a default case (`PrsStmt.HC`:657–659).
    let u = unit_of("U0 F(I64 x) { switch (x) { dft: a=1; default: b=2; } }");
    let Stmt::FunDecl(f) = one(&u) else { panic!() };
    let body = f.body.as_ref().unwrap();
    let Stmt::Switch(sw) = &body.stmts[0] else {
        panic!()
    };
    // Exactly one Default item — from `default:`, not from `dft:`.
    let defaults = sw
        .items
        .iter()
        .filter(|i| matches!(i, SwitchItem::Default { .. }))
        .count();
    assert_eq!(defaults, 1);
    // The `dft:` label lands in a Code item as a label statement.
    assert!(
        sw.items
            .iter()
            .any(|i| matches!(i, SwitchItem::Code { .. }))
    );
}

// ---------------------------------------------------------------------------
// Function-macro `#define` is rejected (catalog ID 60).
// ---------------------------------------------------------------------------

#[test]
fn function_macro_define_rejected() {
    // The reference's `#define` never accepts a parameter list; M1 raises
    // the `[P]` diagnostic 60 at the `(` (`Compiler/Lex.HC` define path).
    let (ids, failed) = errs_of("#define FOO(a) a+1\nI64 y;\n");
    assert!(failed);
    assert!(ids.contains(&DiagId::FunctionMacroDefine));
}

// ---------------------------------------------------------------------------
// Aggregate initializers (`= { … }`) — M1 parses the structure; the
// type-driven layout / IR emission is M2 (`PrsVarInit2`,
// `Compiler/PrsVar.HC`:123–205).
// ---------------------------------------------------------------------------

#[test]
fn aggregate_initializer_list() {
    let u = unit_of("I64 a[3] = {1,2,3};");
    let Stmt::VarDecl(v) = one(&u) else { panic!() };
    match v.init.as_ref() {
        Some(Expr::InitList { items, .. }) => {
            assert_eq!(items.len(), 3);
            assert!(matches!(&items[0], Expr::Lit(ExprLit::Int(1))));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn aggregate_initializer_nested_and_empty() {
    // Nested lists and the empty `{}` both parse.
    let u = unit_of("class T { I64 a; }; T g[] = {{1},{2}};");
    assert_eq!(u.stmts.len(), 2);
    let u = unit_of("I64 a[] = {};");
    let Stmt::VarDecl(v) = one(&u) else { panic!() };
    match v.init.as_ref() {
        Some(Expr::InitList { items, .. }) => assert!(items.is_empty()),
        other => panic!("{other:?}"),
    }
    // Trailing comma is accepted (reference `while (cc->token!='}')`).
    let u = unit_of("I64 a[] = {1,2,};");
    let Stmt::VarDecl(v) = one(&u) else { panic!() };
    match v.init.as_ref() {
        Some(Expr::InitList { items, .. }) => assert_eq!(items.len(), 2),
        other => panic!("{other:?}"),
    }
}

#[test]
fn string_initializer_parses_as_expr() {
    // `U8 name[] = "abc";` — the string is an expression initializer at M1
    // (the type-driven copy-into-char-array is M2).
    let u = unit_of("U8 name[4] = \"abc\";");
    let Stmt::VarDecl(v) = one(&u) else { panic!() };
    assert!(matches!(v.init.as_ref(), Some(Expr::Lit(ExprLit::Str(_)))));
}
