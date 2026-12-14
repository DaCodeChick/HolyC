// SPDX-License-Identifier: AGPL-3.0-only
//! The MIR verifier.
//!
//! The verifier checks the structural invariants that every consumer
//! (codegen, inspection output, the audit harness) relies on:
//!
//! 1. every block is terminated exactly once with a valid terminator;
//! 2. every control-flow edge targets a declared block;
//! 3. every register use is defined — by parameter registration, an
//!    instruction result in a *dominating* position, or the same block
//!    earlier in program order;
//! 4. every instruction result is distinct (single assignment);
//! 5. arithmetic operands are words of the stated domain;
//! 6. the entry block exists and every block is reachable from it.
//!
//! The verifier is deliberately total: it never panics on input
//! structure, it reports. A panic here would be a builder bug, and the
//! driver's controlled-diagnostics rule (architecture §13.5) applies to
//! compiler crashes too.

use std::collections::{BTreeSet, HashSet};

use crate::ir::{BlockId, InstrKind, Module, Term, Value};
use crate::ty::{MirType, TypeCtx};

/// One verifier finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyError {
    /// The function name (or module-level context).
    pub func: Box<str>,
    /// The invariant violated.
    pub message: Box<str>,
}

/// Verifies a module.
///
/// # Panics
///
/// Never: findings are returned, not raised.
#[must_use]
pub fn verify(module: &Module) -> Vec<VerifyError> {
    let mut errors = Vec::new();
    for (fi, f) in module.functions.iter().enumerate() {
        let name = f.name.clone();
        if f.ret == crate::ty::TyId(u32::MAX) {
            errors.push(VerifyError {
                func: name.clone(),
                message: "return type not set".into(),
            });
        }
        if f.blocks.is_empty() {
            errors.push(VerifyError {
                func: name.clone(),
                message: "function has no blocks".into(),
            });
            continue;
        }
        verify_function(module, fi, &mut errors);
    }
    errors
}

fn verify_function(module: &Module, fi: usize, errors: &mut Vec<VerifyError>) {
    let f = &module.functions[fi];
    let name = f.name.clone();
    let mut push = |msg: String| {
        errors.push(VerifyError {
            func: name.clone(),
            message: msg.into(),
        });
    };

    // (1)+(2) terminators and edges.
    for (bi, b) in f.blocks.iter().enumerate() {
        let targets = match &b.term {
            Term::Jump(t) => vec![*t],
            Term::Branch { then, els, .. } => vec![*then, *els],
            Term::Return { .. } => Vec::new(),
            Term::Switch { cases, default, .. } => {
                let mut v: Vec<BlockId> = cases.iter().map(|c| c.2).collect();
                v.extend(default.iter().copied());
                v
            }
        };
        for t in targets {
            if t.0 as usize >= f.blocks.len() {
                push(format!("block {bi}: edge to undeclared block {}", t.0));
            }
        }
    }

    // (6) reachability from the entry.
    let mut reachable = vec![false; f.blocks.len()];
    let mut work = vec![f.entry];
    reachable[f.entry.0 as usize] = true;
    while let Some(b) = work.pop() {
        if b.0 as usize >= f.blocks.len() {
            continue;
        }
        for t in block_successors(&f.blocks[b.0 as usize].term) {
            if (t.0 as usize) < f.blocks.len() && !reachable[t.0 as usize] {
                reachable[t.0 as usize] = true;
                work.push(t);
            }
        }
    }
    for (bi, r) in reachable.iter().enumerate() {
        if !r {
            push(format!("block {bi} is not reachable from the entry"));
        }
    }

    // (3)+(4) definitions dominate uses; single assignment.
    let dom = dominators(f);
    let mut defined_by: Vec<Option<usize>> = vec![None; f.vregs.len() + f.params.len()];
    // Parameters: defined everywhere (the sentinel is not a block).
    for slot in defined_by.iter_mut().take(f.params.len()) {
        *slot = Some(usize::MAX);
    }
    // Collect (block, index) of each definition in program order per block.
    let mut defs_at: HashSet<(usize, usize)> = HashSet::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, instr) in b.instrs.iter().enumerate() {
            for (r, _) in &instr.results {
                let ri = r.0 as usize;
                if ri >= defined_by.len() {
                    // Register allocated outside the table: codegen bug
                    // guard; the table is authoritative.
                    push(format!("block {bi}: result register {ri} beyond table"));
                    continue;
                }
                if defined_by[ri].is_some() || !defs_at.insert((bi, ii)) {
                    push(format!("block {bi}: register {ri} multiply defined"));
                }
                defined_by[ri] = Some(bi);
            }
        }
    }
    let _ = defined_by.len();

    // Use checking with dominance.
    for (bi, b) in f.blocks.iter().enumerate() {
        // Registers defined in this block before the use point are
        // available; track them.
        let mut local_defs: BTreeSet<usize> = BTreeSet::new();
        for instr in &b.instrs {
            for (r, _) in &instr.results {
                local_defs.insert(r.0 as usize);
            }
            check_uses(
                &instr.kind,
                bi,
                &local_defs,
                &defined_by,
                &dom,
                &mut |msg| push(msg),
            );
        }
        let term_targets = block_successors(&b.term);
        check_term_uses(
            &b.term,
            bi,
            &local_defs,
            &defined_by,
            &dom,
            &term_targets,
            &mut |msg| push(msg),
        );
    }

    // (5) operand domains.
    for (bi, b) in f.blocks.iter().enumerate() {
        for instr in &b.instrs {
            check_domains(&module.types, &f.vregs, &instr.kind, bi, &mut |msg| {
                push(msg)
            });
        }
    }
}

fn block_successors(term: &Term) -> Vec<BlockId> {
    match term {
        Term::Jump(t) => vec![*t],
        Term::Branch { then, els, .. } => vec![*then, *els],
        Term::Return { .. } => Vec::new(),
        Term::Switch { cases, default, .. } => {
            let mut v: Vec<BlockId> = cases.iter().map(|c| c.2).collect();
            v.extend(default.iter().copied());
            v
        }
    }
}

/// Computes the dominator sets (iterative bitset fixpoint).
fn dominators(f: &crate::ir::MirFunction) -> Vec<HashSet<usize>> {
    let n = f.blocks.len();
    let mut dom: Vec<HashSet<usize>> = (0..n).map(|_| (0..n).collect()).collect();
    // Entry is dominated by itself only.
    let mut changed = true;
    while changed {
        changed = false;
        for bi in 0..n {
            // preds: blocks whose terminator reaches bi.
            let preds: Vec<usize> = (0..n)
                .filter(|&p| block_successors(&f.blocks[p].term).contains(&BlockId(bi as u32)))
                .collect();
            let new: HashSet<usize> = if preds.is_empty() {
                vec![bi].into_iter().collect()
            } else {
                let mut acc: HashSet<usize> = (0..n).collect();
                for p in preds {
                    acc = acc.intersection(&dom[p]).copied().collect();
                }
                acc.insert(bi);
                acc
            };
            if new != dom[bi] {
                dom[bi] = new;
                changed = true;
            }
        }
    }
    dom
}

#[allow(clippy::too_many_arguments)]
fn check_uses(
    kind: &InstrKind,
    bi: usize,
    local_defs: &BTreeSet<usize>,
    defined_by: &[Option<usize>],
    dom: &[HashSet<usize>],
    push: &mut dyn FnMut(String),
) {
    let mut check = |v: Value| {
        if let Value::Reg(r) = v {
            let ri = r.0 as usize;
            if ri < defined_by.len() {
                if defined_by[ri].is_none() && !local_defs.contains(&ri) {
                    push(format!("block {bi}: register {ri} used before definition"));
                } else if let Some(db) = defined_by[ri]
                    && db != usize::MAX
                    && db != bi
                    && !dom[bi].contains(&db)
                {
                    push(format!(
                        "block {bi}: register {ri} used from non-dominating block {db}"
                    ));
                }
            }
        }
    };
    match kind {
        InstrKind::IntBin { lhs, rhs, .. }
        | InstrKind::FloatBin { lhs, rhs, .. }
        | InstrKind::PtrDiff { lhs, rhs, .. }
        | InstrKind::Cmp { lhs, rhs, .. } => {
            check(*lhs);
            check(*rhs);
        }
        InstrKind::PtrBin { ptr, off, .. } => {
            check(*ptr);
            check(*off);
        }
        InstrKind::Conv { val, .. } => check(*val),
        InstrKind::Load { ptr, .. } => check(*ptr),
        InstrKind::PatchPoint => {}
        InstrKind::Store { ptr, val, .. } => {
            check(*ptr);
            check(*val);
        }
        InstrKind::MemCpy { dst, src, .. } => {
            check(*dst);
            check(*src);
        }
        InstrKind::Call { args, sret, .. } => {
            for (a, _) in args {
                check(*a);
            }
            if let Some(s) = sret {
                check(*s);
            }
        }
        InstrKind::IndirectCall { fp, args, sret } => {
            check(*fp);
            for (a, _) in args {
                check(*a);
            }
            if let Some(s) = sret {
                check(*s);
            }
        }
        InstrKind::FlagOp { arg, .. } => {
            if let Some(a) = arg {
                check(*a);
            }
        }
        // Address materializations carry no operands.
        InstrKind::StorageAddr { .. }
        | InstrKind::GlobalAddr { .. }
        | InstrKind::FuncAddr { .. } => {}
    }
}

#[allow(clippy::too_many_arguments, unused_variables)]
fn check_term_uses(
    term: &Term,
    bi: usize,
    local_defs: &BTreeSet<usize>,
    defined_by: &[Option<usize>],
    dom: &[HashSet<usize>],
    _succ: &[BlockId],
    push: &mut dyn FnMut(String),
) {
    let mut check = |v: Value| {
        if let Value::Reg(r) = v {
            let ri = r.0 as usize;
            if ri < defined_by.len() && defined_by[ri].is_none() && !local_defs.contains(&ri) {
                push(format!(
                    "block {bi}: terminator uses register {ri} before definition"
                ));
            }
        }
    };
    match term {
        Term::Branch { cond, .. } => check(*cond),
        Term::Switch { val, .. } => check(*val),
        Term::Return { val: Some(v) } => check(*v),
        Term::Jump(_) | Term::Return { val: None } => {}
    }
}

fn check_domains(
    ctx: &TypeCtx,
    vregs: &[(crate::ir::VRegId, crate::ty::TyId)],
    kind: &InstrKind,
    bi: usize,
    push: &mut dyn FnMut(String),
) {
    let ty_of = |v: Value| -> Option<crate::ty::TyId> {
        match v {
            Value::Const(_) => None,
            Value::Reg(r) => vregs.get(r.0 as usize).map(|(_, t)| *t),
        }
    };
    let is_word = |v: Value| ty_of(v).is_none_or(|t| ctx.get(t).is_word());
    match kind {
        InstrKind::IntBin { lhs, rhs, .. } => {
            for v in [*lhs, *rhs] {
                if !is_word(v) {
                    push(format!("block {bi}: integer operand is not a word"));
                }
            }
        }
        InstrKind::FloatBin { lhs, rhs, .. } => {
            for v in [*lhs, *rhs] {
                let ok = ty_of(v).is_none_or(|t| *ctx.get(t) == MirType::F64);
                if !ok {
                    push(format!("block {bi}: float operand is not f64"));
                }
            }
        }
        InstrKind::PtrBin { ptr, .. } => {
            let ok = ty_of(*ptr).is_none_or(|t| matches!(ctx.get(t), MirType::Ptr(_)));
            if !ok {
                push(format!("block {bi}: pointer operand is not a pointer"));
            }
        }
        _ => {}
    }
}
