// SPDX-License-Identifier: AGPL-3.0-only
//! M2 semantic-output tests: the resolved-identity tables M3 consumes.
//!
//! These assert the semantic representation (expression identities,
//! value categories, conversions, call targets, member identities,
//! scope/local provenance, deferred obligations) — independent of the
//! diagnostics-only tests in `sema.rs`.

use holyc_frontend::dialect::{CompileMode, CompilerOptions, Dialect};
use holyc_frontend::lexer::Lexer;
use holyc_frontend::parser::Parser;
use holyc_frontend::sema::{
    self, CallTarget, ClassLayoutState, Const, ConvKind, Deferred, DimState, ExprSemId, Intrinsic,
    ValueCategory,
};

/// Parses, analyzes, and hands both the analysis and the parsed unit to
/// `f` (the unit's AST is needed for expression-identity lookups).
fn with_unit<T>(
    src: &str,
    f: impl FnOnce(&sema::Analysis, &holyc_frontend::parser::ast::Unit) -> T,
) -> T {
    let mut lx = Lexer::new(CompilerOptions::new(Dialect::HolyC, CompileMode::Jit));
    lx.push_str_source("t.hc", src);
    let unit = {
        let mut p = Parser::new(&mut lx);
        p.parse_unit()
    };
    let an = sema::analyze(&unit, &mut lx);
    f(&an, &unit)
}

/// All semantic-table entries in evaluation order.
fn all_sem<'a>(an: &'a sema::Analysis) -> Vec<&'a sema::ExprSem<'a>> {
    (0..an.expr_count())
        .map(|i| {
            an.expr_sem(ExprSemId::from_index(i as u32))
                .expect("index in range")
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Expression identities, types, value categories
// ---------------------------------------------------------------------------

/// Every evaluated expression has a stable identity; identities are not
/// spans; distinct expressions get distinct identities.
#[test]
fn expr_identity_is_stable_and_unique() {
    use holyc_frontend::parser::ast::{Expr, Stmt};
    with_unit("U0 f() { I64i x; x = 1 + 2; }", |an, unit| {
        // Find the `1 + 2` binop in the AST.
        let mut found: Option<&Expr> = None;
        fn walk<'x>(e: &'x Expr, found: &mut Option<&'x Expr>) {
            if let Expr::Binary { lhs, rhs, .. } = e {
                if matches!(**rhs, Expr::Lit(_)) && matches!(**lhs, Expr::Lit(_)) {
                    *found = Some(e);
                }
                walk(lhs, found);
                walk(rhs, found);
            } else if let Expr::Assign { value, .. } = e {
                walk(value, found);
            }
        }
        for s in &unit.stmts {
            if let Stmt::FunDecl(f) = s
                && let Some(b) = &f.body
            {
                for st in &b.stmts {
                    if let Stmt::Expr { expr, .. } = st {
                        walk(expr, &mut found);
                    }
                }
            }
        }
        let e = found.expect("binop in AST");
        let id = an.expr_identity(e).expect("identity for visited expr");
        let sem = an.expr_sem(id).expect("table entry");
        assert!(matches!(sem.konst, Some(Const::Int(3))), "folds to 3");
        assert_eq!(sem.category, ValueCategory::Rvalue);
        // A child literal is a distinct expression with a distinct
        // identity.
        let Expr::Binary { lhs, .. } = e else {
            unreachable!("matched above")
        };
        assert_ne!(an.expr_identity(lhs), Some(id));
    });
}

/// Value categories: locals/indexes are lvalues, computations are
/// rvalues, the reinterpret-cast shape is a type.
#[test]
fn value_categories() {
    with_unit(
        "U0 f() { I64i a[4]; I64i x; x = a[1]; x = U64i(5); }",
        |an, _unit| {
            let all = all_sem(an);
            assert!(
                all.iter().any(|s| s.category == ValueCategory::Lvalue),
                "an lvalue was recorded"
            );
            assert!(
                all.iter().any(|s| s.category == ValueCategory::Rvalue),
                "an rvalue was recorded"
            );
            assert!(
                all.iter().any(|s| s.category == ValueCategory::Type),
                "the cast shape records the Type category"
            );
        },
    );
}

// ---------------------------------------------------------------------------
// Required implicit conversions
// ---------------------------------------------------------------------------

/// Narrowing/widening conversions are recorded at the assignment and
/// `return` use sites.
#[test]
fn conversions_recorded_at_use_sites() {
    with_unit(
        "I8i gv;\nI64i g(I64i p) { return gv; }\nU0 f() { I64i x; I8i y; x = y; g(y); }\n",
        |an, _unit| {
            let extends = all_sem(an)
                .iter()
                .filter(|s| matches!(&s.conv, Some(cv) if cv.kind == ConvKind::Extend))
                .count();
            assert!(
                extends >= 2,
                "assignment and return record the widening (got {extends})"
            );
            // The call argument site records too (I8i → I64i).
            assert!(
                extends >= 3,
                "the call argument site records as well (got {extends})"
            );
        },
    );
}

/// Equal scalar types need no conversion record.
#[test]
fn same_type_needs_no_conversion() {
    with_unit("U0 f() { I64i a; I64i b; a = b; }", |an, _unit| {
        let any_conv = all_sem(an).iter().filter(|s| s.conv.is_some()).count();
        assert_eq!(any_conv, 0);
    });
}

/// A float-to-int assignment records the float/int conversion.
#[test]
fn float_int_conversion_recorded() {
    with_unit("U0 f() { I64i x; F64i d; x = d; }", |an, _unit| {
        assert!(
            all_sem(an)
                .iter()
                .any(|s| matches!(&s.conv, Some(cv) if cv.kind == ConvKind::FloatInt)),
            "the float→int use site is recorded"
        );
    });
}

// ---------------------------------------------------------------------------
// Call targets and default arguments
// ---------------------------------------------------------------------------

/// A declared-function call resolves to its table index; a call that
/// omits defaulted parameters records them; the reinterpret-cast shape
/// records the Cast target.
#[test]
fn call_targets_and_defaults() {
    with_unit(
        "I64i Add(I64i a, I64i b = 7) { return a + b; }\n\
         U0 f() { I64i x; x = Add(1); x = Add(1, 2); x = U64i(3); }\n",
        |an, _unit| {
            let add_idx = an
                .functions()
                .iter()
                .position(|f| &*f.name == "Add")
                .expect("Add declared");
            let calls: Vec<&CallTarget> = all_sem(an)
                .iter()
                .filter_map(|s| s.call.as_ref())
                .map(|c| &c.target)
                .collect();
            assert!(
                calls.contains(&&CallTarget::Cast),
                "the cast shape records CallTarget::Cast"
            );
            let with_defaults: Vec<Vec<usize>> = all_sem(an)
                .iter()
                .filter_map(|s| s.call.as_ref())
                .filter(|c| c.target == CallTarget::Function(add_idx))
                .map(|c| c.defaulted.clone())
                .collect();
            assert!(
                with_defaults.iter().any(|d| *d == vec![1]),
                "the omitted defaulted parameter is recorded: {with_defaults:?}"
            );
            assert!(
                with_defaults.iter().any(|d| d.is_empty()),
                "a full call fills no defaults"
            );
        },
    );
}

/// `GetRBP` returns a `U8 *` pointer type, not a same-width integer.
#[test]
fn getrbp_returns_pointer() {
    with_unit("U0 f() { U8 *p; p = GetRBP(); }", |an, _unit| {
        let all = all_sem(an);
        let sem = all
            .iter()
            .find(|s| {
                matches!(
                    &s.call,
                    Some(c) if c.target == CallTarget::Intrinsic(Intrinsic::GetRBP)
                )
            })
            .expect("the intrinsic call was recorded");
        let rendered = an.render_type(sem.ty);
        assert!(
            rendered.contains('*'),
            "GetRBP's type renders as a pointer: {rendered}"
        );
    });
}

// ---------------------------------------------------------------------------
// Member identities
// ---------------------------------------------------------------------------

/// Member accesses record the owning class, the member index, and the
/// offset — through the base chain.
#[test]
fn member_identity_through_inheritance() {
    with_unit(
        "class A { U8 a; I64i b; };\nclass B : A { I64i c; };\nU0 f() { B bb; bb.b = 1; bb.c = 2; }\n",
        |an, _unit| {
            let members: Vec<sema::MemberSem> =
                all_sem(an).iter().filter_map(|s| s.member).collect();
            assert_eq!(members.len(), 2, "two member accesses");
            let a_id = an.type_store().class_by_name("A").expect("class A");
            let b_id = an.type_store().class_by_name("B").expect("class B");
            // `bb.b`: found in the base class A, offset 1 within A.
            let (base_m, derived_m) = if members[0].offset == 1 {
                (members[0], members[1])
            } else {
                (members[1], members[0])
            };
            assert_eq!(base_m.class, a_id, "`b` resolves in its declaring class");
            assert_eq!(base_m.offset, 1);
            // `bb.c`: declared in B, absolute offset after A's 9-byte
            // extent.
            assert_eq!(derived_m.class, b_id);
            assert_eq!(derived_m.offset, 9);
            let a = an.class("A").expect("class A");
            assert_eq!(&*a.members[base_m.member].name, "b");
            let b = an.class("B").expect("class B");
            assert_eq!(&*b.members[derived_m.member].name, "c");
        },
    );
}

// ---------------------------------------------------------------------------
// Dimensions: known / unspecified / deferred
// ---------------------------------------------------------------------------

/// Array dimensions distinguish known, unspecified, and deferred forms.
#[test]
fn dim_states() {
    with_unit("I64i a[4]; I64i b[]; I64i c[Foo()];", |an, _unit| {
        let types: Vec<_> = an.globals().iter().map(|g| g.ty).collect();
        assert_eq!(an.dim_state(types[0]), DimState::Known(4));
        assert_eq!(an.dim_state(types[1]), DimState::Unspecified);
        match an.dim_state(types[2]) {
            DimState::Deferred(_) => {}
            other => panic!("unresolved dimension: expected Deferred, got {other:?}"),
        }
        assert!(
            an.deferred()
                .iter()
                .any(|d| matches!(d, Deferred::ArrayDim { .. })),
            "an ArrayDim obligation was recorded"
        );
    });
}

// ---------------------------------------------------------------------------
// Deferred obligations: $$= offsets, switch labels, global init, defaults
// ---------------------------------------------------------------------------

/// An unresolved `$$=` marks the layout deferred (never published as
/// final) and records the obligation naming the governed member.
#[test]
fn unresolved_offset_defers_layout() {
    with_unit("class A { $$=Foo(); U8 a; };", |an, _unit| {
        assert_eq!(an.layout_state("A"), Some(ClassLayoutState::Deferred));
        assert!(
            an.deferred()
                .iter()
                .any(|d| matches!(d, Deferred::MemberOffset { member, .. } if &**member == "a")),
            "the offset obligation names the governed member"
        );
    });
}

/// A folded `$$=` chain leaves the layout complete.
#[test]
fn folded_layout_is_complete() {
    with_unit("class A { U8 a; $$=4; U8 b; };", |an, _unit| {
        assert_eq!(an.layout_state("A"), Some(ClassLayoutState::Complete));
        assert_eq!(an.class_size("A"), Some(5));
    });
}

/// A switch with unresolved labels defers wholesale; resolved switches
/// record no obligation.
#[test]
fn switch_deferral() {
    with_unit(
        "U0 f(I64i x) { switch (x) { case Foo(): break; } }",
        |an, _unit| {
            assert!(
                an.deferred()
                    .iter()
                    .any(|d| matches!(d, Deferred::SwitchCases { exprs, .. } if !exprs.is_empty())),
                "the unresolved labels are recorded"
            );
        },
    );
    with_unit(
        "U0 f(I64i x) { switch (x) { case 1: break; case 2: break; } }",
        |an, _unit| {
            assert!(
                !an.deferred()
                    .iter()
                    .any(|d| matches!(d, Deferred::SwitchCases { .. })),
                "a resolved switch records nothing"
            );
        },
    );
}

/// A non-constant global initializer is an identifiable obligation.
#[test]
fn global_init_deferral() {
    with_unit("I64i x = Foo();", |an, _unit| {
        let hits: Vec<usize> = an
            .deferred()
            .iter()
            .filter_map(|d| match d {
                Deferred::GlobalInit { global, .. } => Some(*global),
                _ => None,
            })
            .collect();
        assert_eq!(hits, vec![0], "the global's table index is recorded");
    });
}

/// A non-constant default argument is an identifiable obligation while
/// the parameter still carries its default marker.
#[test]
fn default_arg_deferral() {
    with_unit("I64i f(I64i a = Foo()) { return a; }", |an, _unit| {
        let fi = an
            .functions()
            .iter()
            .position(|f| &*f.name == "f")
            .expect("f declared");
        let f = &an.functions()[fi];
        assert!(f.params[0].has_default, "the default marker survives");
        assert!(f.params[0].default_expr.is_some(), "provenance retained");
        assert!(
            an.deferred()
                .iter()
                .any(|d| matches!(d, Deferred::ParamDefault { fun, param: 0, .. } if *fun == fi)),
            "the obligation records fun and param indices"
        );
    });
}

// ---------------------------------------------------------------------------
// Scope and local provenance
// ---------------------------------------------------------------------------

/// Locals and parameters keep stable symbol identities with scope and
/// function provenance.
#[test]
fn local_and_param_provenance() {
    with_unit("I64i f(I64i a) { I64i b; { I64i c; } }", |an, _unit| {
        let fi = an
            .functions()
            .iter()
            .position(|f| f.has_body)
            .expect("function with a body");
        let decls: Vec<_> = an.local_decls(fi).collect();
        let names: Vec<&str> = decls.iter().map(|d| &*d.name).collect();
        assert_eq!(names, vec!["a", "b", "c"], "declaration order preserved");
        assert_eq!(decls.iter().filter(|d| d.is_param).count(), 1);
        assert!(
            decls.iter().all(|d| an
                .scope_records()
                .get(d.scope.index() as usize)
                .is_some_and(|r| r.fun == Some(fi))),
            "every decl's scope belongs to the function"
        );
        let mut syms: Vec<_> = decls.iter().map(|d| d.sym).collect();
        syms.sort_by_key(|s| format!("{s:?}"));
        syms.dedup();
        assert_eq!(syms.len(), 3, "distinct identities");
    });
}

/// Every declared scope records its parent (the root scope has none).
#[test]
fn scope_chain_parents() {
    with_unit("I64i f() { { { I64i x; } } }", |an, _unit| {
        let recs = an.scope_records();
        assert!(!recs.is_empty());
        assert_eq!(recs[0].parent, None, "the root scope has no parent");
        // Walk one nested chain from the innermost function scope.
        let innermost = recs
            .iter()
            .rposition(|r| r.fun.is_some())
            .expect("a fun scope");
        let mut cur = innermost;
        let mut depth = 0;
        while let Some(p) = recs[cur].parent {
            cur = p.index() as usize;
            depth += 1;
            assert!(depth < recs.len());
        }
        assert!(depth >= 3, "function + two blocks nested");
    });
}
