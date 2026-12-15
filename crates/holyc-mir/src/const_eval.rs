// SPDX-License-Identifier: AGPL-3.0-only
//! The compile-time evaluation engine.
//!
//! # Role in the pipeline
//!
//! M2 folds the documented constant subset at analysis time and records
//! everything it cannot fold as a [`Deferred`] obligation. This engine
//! resolves the residual obligations with the *compile-time expression
//! subset* — the documented language-observable evaluation lane
//! (`docs/01` §5.2: global initializers, case ranges/labels, array
//! sizes, constant `sizeof`/`offset`, default arguments):
//!
//! - **Evaluated** — a compile-time value exists;
//! - **Unresolved** — the expression references something that is not a
//!   compile-time fact (a function call, a runtime value, a string
//!   where a number is required). Not an error: the reference compiler
//!   is permissive; the obligation simply stays open;
//! - **Erroneous** — the expression is well-formed but the constant is
//!   invalid (division by zero, an out-of-range shift, a cyclic
//!   dependency). Diagnosed; never fabricated.
//!
//! The three-way distinction is load-bearing: consumers (lowering) must
//! never treat *unresolved* as *zero*, and must never expose an
//! *erroneous* or *unresolved* layout fact as a concrete number.
//!
//! # What the engine does **not** do
//!
//! - **No function calls are executed.** A call at a constant position
//!   is unresolved (the reference compiles defaults as code invoked via
//!   `Call()` — an execution-lane behavior the compile-time lane does
//!   not reproduce; recorded decision).
//! - **No type resolution.** The engine consumes the analysis's resolved
//!   identities; it never re-derives a type from a declarator (there is
//!   exactly one semantic analyzer). Cast-shaped expressions fold in the
//!   analyzer; a cast the engine meets on a residual path stays
//!   unresolved rather than sprouting a second type resolver.
//! - **No unbounded evaluation.** Evaluation is bounded by a step
//!   budget, a recursion depth limit, and a cycle detector over both
//!   expression identities and global-initializer chains. Exhaustion
//!   yields *unresolved* (the guard fired), never a panic.
//!
//! # Arithmetic rules
//!
//! The engine mirrors the analyzer's documented folding rules
//! (`sema::constfold`): integer operations wrap; `/`, `%` by zero and
//! out-of-range shifts are erroneous; integer `Pow` folds only for small
//! non-negative exponents; float operations are IEEE-754 double. The
//! rules are restated here (the analyzer's fold tables are
//! crate-internal) and must stay in sync with `sema/constfold.rs`.

use std::collections::HashMap;

use holyc_frontend::parser::ast::{BinOp, Expr, ExprLit, UnOp};
use holyc_frontend::sema::{Analysis, Deferred, float_const};

use crate::ir::Const;

/// The outcome of one compile-time evaluation attempt.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The compile-time value.
    Evaluated(Const),
    /// The expression references something that is not a compile-time
    /// fact (or a guard fired). Not an error.
    Unresolved,
    /// The expression is a well-formed but invalid constant (division by
    /// zero, out-of-range shift, cyclic dependency, …).
    Erroneous,
}

impl Outcome {
    /// The evaluated value, if any.
    #[must_use]
    pub const fn value(&self) -> Option<Const> {
        match self {
            Self::Evaluated(c) => Some(*c),
            Self::Unresolved | Self::Erroneous => None,
        }
    }

    /// Whether the outcome is a definite evaluation failure.
    #[must_use]
    pub const fn is_erroneous(&self) -> bool {
        matches!(self, Self::Erroneous)
    }
}

/// The engine's results for one analysis.
///
/// Expression outcomes are keyed by the borrowed expression's address —
/// the same identity convention the semantic table uses for
/// address→identity lookup (valid while the analysis's unit borrow is
/// alive, which spans the whole lowering).
#[derive(Debug, Default)]
pub struct Results {
    exprs: HashMap<usize, Outcome>,
    globals: HashMap<usize, Outcome>,
}

impl Results {
    /// The outcome for one deferred expression (by AST address).
    #[must_use]
    pub fn expr(&self, e: &Expr) -> Option<&Outcome> {
        self.exprs.get(&(e as *const Expr as usize))
    }

    /// The initializer outcome for one global (by analysis global-table
    /// index). Globals without a recorded obligation were either folded
    /// at analysis time (consume `init_const`) or have no initializer.
    #[must_use]
    pub fn global(&self, global_idx: usize) -> Option<&Outcome> {
        self.globals.get(&global_idx)
    }

    /// All recorded expression outcomes (inspection and tests).
    #[must_use]
    pub fn exprs(&self) -> &HashMap<usize, Outcome> {
        &self.exprs
    }
}

/// Evaluation guards (resource bounds — the engine never runs away).
const MAX_STEPS: u64 = 100_000;
const MAX_DEPTH: u32 = 96;

/// The evaluator state.
struct Engine<'a> {
    steps: u64,
    depth: u32,
    /// Expression addresses currently being evaluated (cycle detector).
    visiting: Vec<usize>,
    /// Global names currently being evaluated (initializer cycles).
    visiting_globals: Vec<Box<str>>,
    results: Results,
    /// Memoized global constant values (name → outcome).
    global_cache: HashMap<Box<str>, Outcome>,
    /// The deferred obligations (borrowed), for global-name lookup of
    /// initializer expressions.
    _marker: std::marker::PhantomData<&'a ()>,
}

impl Engine<'_> {
    fn step(&mut self) -> bool {
        self.steps += 1;
        self.steps <= MAX_STEPS
    }

    /// Evaluates one expression against the analysis.
    fn eval(&mut self, a: &mut Analysis<'_>, e: &Expr) -> Outcome {
        if !self.step() || self.depth >= MAX_DEPTH {
            // Guard fired: unresolved, never a panic.
            return Outcome::Unresolved;
        }
        let addr = e as *const Expr as usize;
        if self.visiting.contains(&addr) {
            // Expression cycle (only reachable through cyclic global
            // initializers): erroneous.
            return Outcome::Erroneous;
        }
        self.visiting.push(addr);
        self.depth += 1;
        let r = self.eval_inner(a, e);
        self.depth -= 1;
        self.visiting.retain(|&x| x != addr);
        r
    }

    fn eval_inner(&mut self, a: &mut Analysis<'_>, e: &Expr) -> Outcome {
        match e {
            Expr::Lit(lit) => match lit {
                ExprLit::Int(n) => Outcome::Evaluated(Const::Int(*n)),
                ExprLit::Char(n) => Outcome::Evaluated(Const::Int(*n)),
                ExprLit::Float(f) => Outcome::Evaluated(Const::Float(*f)),
                // A string is not a compile-time *number*; string
                // initializers are handled by the lowering's data
                // section directly.
                ExprLit::Str(_) => Outcome::Unresolved,
            },
            // `$$` is a position value, not a compile-time constant.
            Expr::Dollar { .. } => Outcome::Unresolved,
            Expr::Ident(id) => self.eval_ident(a, &id.name),
            Expr::Defined { name, .. } => {
                let present = name.as_ref().is_some_and(|n| {
                    a.class(&n.name).is_some()
                        || a.function(&n.name).is_some()
                        || a.globals().iter().any(|g| g.name == n.name)
                        || float_const(&n.name).is_some()
                });
                Outcome::Evaluated(Const::Int(i64::from(present)))
            }
            Expr::SizeOf { target, stars, .. } => {
                let mut path = Vec::new();
                match self.sizeof_path_root(target, &mut path) {
                    Some(root) => match a.sizeof_path(&root, &path, *stars) {
                        Some(n) => Outcome::Evaluated(Const::Int(n)),
                        None => Outcome::Unresolved,
                    },
                    None => Outcome::Unresolved,
                }
            }
            Expr::Offset { target, .. } => {
                let mut path = Vec::new();
                match self.sizeof_path_root(target, &mut path) {
                    Some(root) if !path.is_empty() => match a.offset_path(&root, &path) {
                        Some(n) => Outcome::Evaluated(Const::Int(n)),
                        None => Outcome::Unresolved,
                    },
                    _ => Outcome::Unresolved,
                }
            }
            Expr::Unary { op, expr, .. } => {
                let v = self.eval(a, expr);
                self.unary(*op, v)
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                // HC-EXP-16a: the language's logical operators are
                // non-short-circuit; the compile-time lane evaluates
                // both operands unconditionally as well.
                let l = self.eval(a, lhs);
                let r = self.eval(a, rhs);
                match (l, r) {
                    (Outcome::Erroneous, _) | (_, Outcome::Erroneous) => Outcome::Erroneous,
                    (Outcome::Unresolved, _) | (_, Outcome::Unresolved) => Outcome::Unresolved,
                    (Outcome::Evaluated(l), Outcome::Evaluated(r)) => {
                        self.binary(*op, l, r).unwrap_or(Outcome::Erroneous)
                    }
                }
            }
            // Calls are not executed at compile time (recorded
            // decision); casts need the analyzer's type resolver (the
            // engine has none by design); assignment/inc-dec/member/
            // index/address shapes are not compile-time values here.
            _ => Outcome::Unresolved,
        }
    }

    /// An identifier as a compile-time constant: a compiler float
    /// constant or a global constant (recursively evaluated, cached,
    /// cycle-guarded).
    fn eval_ident(&mut self, a: &mut Analysis<'_>, name: &str) -> Outcome {
        if let Some(f) = float_const(name) {
            return Outcome::Evaluated(Const::Float(f));
        }
        let gi = match a.globals().iter().position(|g| &*g.name == name) {
            Some(i) => i,
            None => return Outcome::Unresolved,
        };
        if let Some(cached) = self.global_cache.get(name).cloned() {
            return cached;
        }
        // Folded at analysis time: the table is authoritative.
        if let Some(c) = a.global(gi).and_then(|g| g.init_const) {
            let out = Outcome::Evaluated(to_ir_const(c));
            self.global_cache.insert(name.into(), out.clone());
            return out;
        }
        if self.visiting_globals.iter().any(|n| &**n == name) {
            // Cyclic global initializer chain.
            let out = Outcome::Erroneous;
            self.global_cache.insert(name.into(), out.clone());
            return out;
        }
        // Deferred obligation: evaluate its initializer expression.
        let Some(init) = a.global(gi).and_then(|g| g.init) else {
            return Outcome::Unresolved; // no initializer: not a constant
        };
        self.visiting_globals.push(name.into());
        let out = self.eval(a, init);
        self.visiting_globals.retain(|n| &**n != name);
        self.global_cache.insert(name.into(), out.clone());
        out
    }

    /// The `sizeof`/`offset` path root (the base identifier name).
    fn sizeof_path_root(&self, t: &Expr, path: &mut Vec<String>) -> Option<Box<str>> {
        match t {
            Expr::Ident(id) => Some(id.name.clone()),
            Expr::Member { base, name, .. } => {
                path.push(name.name.to_string());
                self.sizeof_path_root(base, path)
            }
            _ => None,
        }
    }

    /// One unary operation (the analyzer's documented rules).
    fn unary(&self, op: UnOp, v: Outcome) -> Outcome {
        let Outcome::Evaluated(c) = v else {
            return v;
        };
        match (op, c) {
            (UnOp::Not, c) => Outcome::Evaluated(Const::Int(i64::from(!c.truthy()))),
            (UnOp::Plus, c) => Outcome::Evaluated(c),
            (UnOp::Neg, Const::Int(i)) => Outcome::Evaluated(Const::Int(i.wrapping_neg())),
            (UnOp::Neg, Const::Float(f)) => Outcome::Evaluated(Const::Float(-f)),
            (UnOp::BCompl, Const::Int(i)) => Outcome::Evaluated(Const::Int(!i)),
            // `*`, `&`, inc/dec are not value operators here.
            _ => Outcome::Unresolved,
        }
    }

    /// One binary operation (mirrors `sema::constfold` — keep in sync).
    fn binary(&self, op: BinOp, l: Const, r: Const) -> Option<Outcome> {
        let int = |a: i64, b: i64| -> Option<i64> {
            Some(match op {
                BinOp::Add => a.wrapping_add(b),
                BinOp::Sub => a.wrapping_sub(b),
                BinOp::Mul => a.wrapping_mul(b),
                BinOp::Div | BinOp::Mod if b == 0 => return None,
                BinOp::Div => a.wrapping_div(b),
                BinOp::Mod => a.wrapping_rem(b),
                BinOp::BitAnd => a & b,
                BinOp::Or => a | b,
                BinOp::Xor => a ^ b,
                // The machine mask (the low six bits): the constant
                // lane folds exactly what the runtime lanes compute
                // (the reference's own constant folder applies its
                // masked machine shift — the M3 audit's F-19).
                BinOp::Shl => a.wrapping_shl((b as u64 & 63) as u32),
                BinOp::Shr => a.wrapping_shr((b as u64 & 63) as u32),
                BinOp::Pow if !(0..=64).contains(&b) => return None,
                BinOp::Pow => {
                    let mut acc = 1i64;
                    for _ in 0..b {
                        acc = acc.wrapping_mul(a);
                    }
                    acc
                }
                BinOp::EquEqu => i64::from(a == b),
                BinOp::NotEqu => i64::from(a != b),
                BinOp::Less => i64::from(a < b),
                BinOp::Greater => i64::from(a > b),
                BinOp::LessEqu => i64::from(a <= b),
                BinOp::GreaterEqu => i64::from(a >= b),
                BinOp::AndAnd => i64::from(a != 0 && b != 0),
                BinOp::OrOr => i64::from(a != 0 || b != 0),
                // The XOR of the truth bits — coherent with the
                // runtime's logical `^^` (the reference runtime lane;
                // the M3 audit's F-01).
                BinOp::XorXor => i64::from((a != 0) ^ (b != 0)),
            })
        };
        let float = |a: f64, b: f64| -> Option<f64> {
            Some(match op {
                BinOp::Add => a + b,
                BinOp::Sub => a - b,
                BinOp::Mul => a * b,
                BinOp::Div => a / b,
                BinOp::Pow => a.powf(b),
                _ => return None,
            })
        };
        match (l, r) {
            (Const::Int(a), Const::Int(b)) => int(a, b).map(Const::Int).map(Outcome::Evaluated),
            (Const::Float(a), Const::Float(b)) => {
                float(a, b).map(Const::Float).map(Outcome::Evaluated)
            }
            (Const::Int(a), Const::Float(b)) => {
                float(a as f64, b).map(Const::Float).map(Outcome::Evaluated)
            }
            (Const::Float(a), Const::Int(b)) => {
                float(a, b as f64).map(Const::Float).map(Outcome::Evaluated)
            }
        }
    }
}

/// Converts an analyzer constant into the MIR constant (the shapes are
/// documented twins; the conversion is total).
const fn to_ir_const(c: holyc_frontend::sema::Const) -> Const {
    match c {
        holyc_frontend::sema::Const::Int(i) => Const::Int(i),
        holyc_frontend::sema::Const::Float(f) => Const::Float(f),
    }
}

/// Runs the compile-time evaluation pass over one analysis's deferred
/// obligations.
///
/// Every obligation's expression is evaluated (bounded, cycle-guarded)
/// and its outcome recorded; the lowering consumes the results and
/// never fabricates a value for an open or erroneous obligation.
pub fn run(analysis: &mut Analysis<'_>) -> Results {
    let mut engine = Engine {
        steps: 0,
        depth: 0,
        visiting: Vec::new(),
        visiting_globals: Vec::new(),
        results: Results::default(),
        global_cache: HashMap::new(),
        _marker: std::marker::PhantomData,
    };
    // Evaluate every deferred obligation's expression, in obligation
    // order (deterministic; identical expressions share outcomes
    // through the caches). The obligation *data* (expression references,
    // global indices) is copied out first so the borrow of the
    // obligation table does not overlap the `&mut` evaluation queries.
    enum Obl<'u> {
        /// A single constant-position expression.
        One(&'u Expr),
        /// A switch's case-label expression list.
        Many(Vec<&'u Expr>),
        /// A global initializer obligation (global index, expression).
        GlobalInit(usize, &'u Expr),
    }
    let obligations: Vec<Obl<'_>> = analysis
        .deferred()
        .iter()
        .map(|d| match d {
            Deferred::ArrayDim { expr, .. }
            | Deferred::MemberOffset { expr, .. }
            | Deferred::ParamDefault { expr, .. } => Obl::One(expr),
            Deferred::SwitchCases { exprs, .. } => Obl::Many(exprs.clone()),
            Deferred::GlobalInit { global, expr } => Obl::GlobalInit(*global, expr),
        })
        .collect();
    for d in &obligations {
        match d {
            Obl::One(expr) => {
                let addr = *expr as *const Expr as usize;
                if !engine.results.exprs.contains_key(&addr) {
                    let out = engine.eval(analysis, expr);
                    engine.results.exprs.insert(addr, out);
                }
            }
            Obl::Many(exprs) => {
                for expr in exprs {
                    let addr = *expr as *const Expr as usize;
                    if !engine.results.exprs.contains_key(&addr) {
                        let out = engine.eval(analysis, expr);
                        engine.results.exprs.insert(addr, out);
                    }
                }
            }
            Obl::GlobalInit(global, expr) => {
                let addr = *expr as *const Expr as usize;
                if !engine.results.exprs.contains_key(&addr) {
                    let out = engine.eval(analysis, expr);
                    engine.results.exprs.insert(addr, out.clone());
                }
                let out = engine
                    .results
                    .exprs
                    .get(&addr)
                    .cloned()
                    .unwrap_or(Outcome::Unresolved);
                engine.results.globals.insert(*global, out);
            }
        }
    }
    // Global initializer outcomes for *folded-at-analysis-time*
    // initializers are not obligations; the lowering reads
    // `init_const` directly for those.
    engine.results
}

/// Evaluates one expression with a fresh engine (no obligation needed).
///
/// The lowering uses this for constant positions that never became M2
/// obligations (e.g. a `static` local's initializer): the same bounded,
/// cycle-guarded evaluator, the same three-way outcome.
pub fn eval(analysis: &mut Analysis<'_>, e: &Expr) -> Outcome {
    let mut engine = Engine {
        steps: 0,
        depth: 0,
        visiting: Vec::new(),
        visiting_globals: Vec::new(),
        results: Results::default(),
        global_cache: HashMap::new(),
        _marker: std::marker::PhantomData,
    };
    engine.eval(analysis, e)
}
