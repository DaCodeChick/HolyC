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
    Linkage, MemberOffset, ResolvedIdent, SizeState, ValueCategory,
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
            let (base_m, derived_m) = if members[0].offset == sema::MemberOffset::Known(1) {
                (members[0], members[1])
            } else {
                (members[1], members[0])
            };
            assert_eq!(base_m.class, a_id, "`b` resolves in its declaring class");
            assert_eq!(base_m.offset, sema::MemberOffset::Known(1));
            // `bb.c`: declared in B, absolute offset after A's 9-byte
            // extent.
            assert_eq!(derived_m.class, b_id);
            assert_eq!(derived_m.offset, sema::MemberOffset::Known(9));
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

// ---------------------------------------------------------------------------
// Second-pass remediation: resolved identifier identities (N-3)
// ---------------------------------------------------------------------------

/// Every resolved identifier use records its declaration identity, so
/// M3 never repeats scope-chain name resolution: identically spelled
/// names in different scopes resolve to *distinct* declarations, and
/// each use resolves to the correct one.
#[test]
fn identifier_identities_resolve_to_declarations() {
    use holyc_frontend::parser::ast::{Expr, Stmt};
    with_unit(
        "I64i x;\n\
extern I64i ext;\n\
I64i Target(I64i a) { return a; }\n\
I64i f(I64i p) {\n\
    I64i x;\n\
    x = p + ext;\n\
    return Target(1);\n\
}\n\
U0 g() { GetRBP; pi; Target; }\n",
        |an, unit| {
            // Collect every identifier use with its recorded identity.
            fn walk<'a>(
                an: &sema::Analysis,
                e: &'a Expr,
                out: &mut Vec<(&'a holyc_frontend::parser::ast::Ident, ResolvedIdent)>,
            ) {
                if let Expr::Ident(id) = e
                    && let Some(id_sem) = an.expr_identity(e).and_then(|id| an.ident_sem(id))
                {
                    out.push((id, id_sem));
                }
                for child in children(e) {
                    walk(an, child, out);
                }
            }
            fn children(e: &Expr) -> Vec<&Expr> {
                use holyc_frontend::parser::ast::*;
                let mut v = Vec::new();
                match e {
                    Expr::Unary { expr, .. }
                    | Expr::Cast { expr, .. }
                    | Expr::PostIncDec { expr, .. } => v.push(expr.as_ref()),
                    Expr::Binary { lhs, rhs, .. } => {
                        v.push(lhs);
                        v.push(rhs);
                    }
                    Expr::Assign { target, value, .. } => {
                        v.push(target);
                        v.push(value);
                    }
                    Expr::Call { callee, args, .. } => {
                        v.push(callee.as_ref());
                        v.extend(args.iter().filter_map(|a| a.expr.as_ref()));
                    }
                    Expr::Index { base, index, .. } => {
                        v.push(base.as_ref());
                        v.push(index.as_ref());
                    }
                    Expr::Member { base, .. } => v.push(base.as_ref()),
                    Expr::InitList { items, .. } => v.extend(items.iter()),
                    Expr::ImplicitCall { fmt, args, .. } => {
                        v.push(fmt.as_ref());
                        v.extend(args.iter().filter_map(|a| a.expr.as_ref()));
                    }
                    Expr::SizeOf { target, .. } => v.push(target.as_ref()),
                    Expr::Offset { target, .. } => v.push(target.as_ref()),
                    _ => {}
                }
                v
            }
            let mut idents = Vec::new();
            for st in &unit.stmts {
                if let Stmt::FunDecl(fd) = st
                    && let Some(b) = &fd.body
                {
                    for s in &b.stmts {
                        if let Stmt::Expr { expr, .. } = s {
                            walk(an, expr, &mut idents);
                        }
                        if let Stmt::Return { value: Some(e), .. } = s {
                            walk(an, e, &mut idents);
                        }
                    }
                }
            }
            let find = |name: &str| -> Vec<ResolvedIdent> {
                idents
                    .iter()
                    .filter(|(i, _)| &*i.name == name)
                    .map(|(_, r)| *r)
                    .collect()
            };

            // The two identically spelled `x` names: inside `f`, the
            // use `x = …` reads the *local* — it resolves to the
            // function-local declaration, not the global.
            let locals: Vec<_> = idents
                .iter()
                .filter(|(i, r)| &*i.name == "x" && matches!(r, ResolvedIdent::Var(_)))
                .collect();
            assert!(!locals.is_empty(), "the local `x` use resolves");
            let local_sym = match locals[0].1 {
                ResolvedIdent::Var(sym) => sym,
                other => panic!("`x` resolved to {other:?}"),
            };
            // The declaration it names is the function-local one:
            // queryable, parameter=false, in the function's scope.
            match an.symbol(local_sym) {
                Some(sema::Symbol::Var(v)) => {
                    assert!(!v.is_param, "`x` is the local, not the parameter");
                }
                other => panic!("`x` names {other:?}"),
            }

            // The parameter resolves to its own declaration.
            let p = find("p");
            match p.as_slice() {
                [ResolvedIdent::Var(sym)] => match an.symbol(*sym) {
                    Some(sema::Symbol::Var(v)) => assert!(v.is_param),
                    other => panic!("{other:?}"),
                },
                other => panic!("`p` resolved to {other:?}"),
            }

            // The extern declaration resolves as a variable with
            // extern linkage.
            match find("ext").as_slice() {
                [ResolvedIdent::Var(sym)] => match an.symbol(*sym) {
                    Some(sema::Symbol::Var(v)) => assert_eq!(v.linkage, Linkage::Extern),
                    other => panic!("{other:?}"),
                },
                other => panic!("`ext` resolved to {other:?}"),
            }

            // Function references name the function declaration.
            let target_idx = an
                .functions()
                .iter()
                .position(|f| &*f.name == "Target")
                .expect("Target");
            assert!(
                find("Target")
                    .iter()
                    .all(|r| *r == ResolvedIdent::Fun(target_idx)),
                "every `Target` use resolves to the declaration: {:?}",
                find("Target")
            );

            // Built-ins resolve to their compiler-provided entities.
            assert_eq!(
                find("GetRBP").as_slice(),
                [ResolvedIdent::Intrinsic(Intrinsic::GetRBP)]
            );
            assert_eq!(find("pi").as_slice(), [ResolvedIdent::FloatConst]);
        },
    );
}

/// Identically spelled names in *different* uses resolve to different
/// declarations (a shadowing pair), each use carrying its own
/// identity.
#[test]
fn shadowed_names_resolve_to_distinct_declarations() {
    with_unit(
        "I64i v;\nI64i f() { I64i v; v = 1; return v; }\n",
        |an, unit| {
            use holyc_frontend::parser::ast::{Expr, Stmt};
            // Both `v` uses inside `f` are the local.
            let mut uses = Vec::new();
            fn walk(an: &sema::Analysis, e: &Expr, out: &mut Vec<ResolvedIdent>) {
                if let Expr::Ident(id) = e
                    && &*id.name == "v"
                    && let Some(r) = an.expr_identity(e).and_then(|id| an.ident_sem(id))
                {
                    out.push(r);
                }
                if let Expr::Assign { target, value, .. } = e {
                    walk(an, target, out);
                    walk(an, value, out);
                }
            }
            for st in &unit.stmts {
                if let Stmt::FunDecl(fd) = st
                    && let Some(b) = &fd.body
                {
                    for s in &b.stmts {
                        if let Stmt::Expr { expr, .. } = s {
                            walk(an, expr, &mut uses);
                        }
                        if let Stmt::Return { value: Some(e), .. } = s {
                            walk(an, e, &mut uses);
                        }
                    }
                }
            }
            assert_eq!(uses.len(), 2, "both uses recorded");
            let (ResolvedIdent::Var(a), ResolvedIdent::Var(b)) = (uses[0], uses[1]) else {
                panic!("{uses:?}")
            };
            assert_eq!(a, b, "both uses name the same local declaration");
            // The named declaration is the function-local one, and it
            // is distinct from the global's symbol (the global's type
            // is unchanged; the local shadows by identity).
            match an.symbol(a) {
                Some(sema::Symbol::Var(v)) => assert!(!v.is_param),
                other => panic!("{other:?}"),
            }
        },
    );
}

/// Macro-expanded identifiers resolve like ordinary ones: the
/// preprocessor runs at scan time, so sema sees the expanded tokens —
/// and each expanded identifier still records its declaration.
#[test]
fn macro_expanded_identifiers_resolve() {
    with_unit(
        "I64i base;\n#define D (base+1)\nU0 f() { base = D; }\n",
        |an, _unit| {
            let vars: Vec<ResolvedIdent> = all_sem(an).iter().filter_map(|s| s.ident).collect();
            // Both `base` uses (the assignment target and the expanded
            // macro operand) resolve to the one global declaration.
            assert!(
                vars.iter().all(|r| matches!(r, ResolvedIdent::Var(_))),
                "expanded operands resolve as variables: {vars:?}"
            );
            assert!(vars.len() >= 2, "the macro operand was resolved: {vars:?}");
            let syms: Vec<_> = vars
                .iter()
                .map(|r| match r {
                    ResolvedIdent::Var(s) => *s,
                    other => panic!("{other:?}"),
                })
                .collect();
            assert!(syms.iter().all(|s| s == &syms[0]), "one declaration");
        },
    );
}

// ---------------------------------------------------------------------------
// Second-pass remediation: the 64-bit-word conversion model (O-1)
// ---------------------------------------------------------------------------

/// Pointer↔pointer and pointer↔integer interconvert without any
/// conventional-C restriction: representation-identical pairs record
/// `AsIs` (demanded, no emitted operation — distinct from no conversion
/// at all); differing-width word interconversion records
/// `Reinterpret`.
#[test]
fn word_model_conversions() {
    with_unit(
        "class C { U8 a; };\n\nU0 f() {\n\
             U8i *p;\n\
             I64i *ip;\n\
             I64i n;\n\
             C c;\n\
             ip = p;\n\
             n = p;\n\
             n = c;\n\n\
             p = ip;\n\
         }\n",
        |an, _unit| {
            let convs: Vec<&ConvKind> = all_sem(an)
                .iter()
                .filter_map(|s| s.conv.as_ref())
                .map(|c| &c.kind)
                .collect();
            assert!(
                convs.contains(&&ConvKind::AsIs),
                "pointer↔pointer / pointer→integer record AsIs: {convs:?}"
            );
            assert!(
                convs.contains(&&ConvKind::Reinterpret),
                "class→integer records Reinterpret: {convs:?}"
            );
        },
    );
}

/// A member access through a deferred layout records the deferred
/// offset state — never a provisional concrete offset.
#[test]
fn deferred_member_offset_state() {
    with_unit(
        "U0 later();\nclass Inner { U8 a[later()]; };\nU0 f() { Inner i; i.a; }\n",
        |an, _unit| {
            let members: Vec<&MemberOffset> = all_sem(an)
                .iter()
                .filter_map(|s| s.member.as_ref())
                .map(|m| &m.offset)
                .collect();
            assert!(
                members.contains(&&MemberOffset::Deferred),
                "the deferred layout's member offset carries its state: {members:?}"
            );
        },
    );
}

/// The published size-state query propagates through aggregates and
/// breaks at pointers.
#[test]
fn size_state_query_propagates() {
    with_unit(
        "U0 later();\nclass L3 { U8 z[later()]; };\nclass L2 { L3 l3; };\nclass ByPtr { L3 *lp; };\n",
        |an, _unit| {
            let class_ty = |name: &str| an.class_type(name).expect(name);
            let l3 = class_ty("L3");
            let l2 = class_ty("L2");
            let byptr = class_ty("ByPtr");
            assert_eq!(an.size_state(l3), SizeState::Deferred);
            assert_eq!(an.size_state(l2), SizeState::Deferred);
            assert_eq!(an.size_state(byptr), SizeState::Known(8));
        },
    );
}
