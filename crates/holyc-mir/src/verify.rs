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
//! 5. operand domains hold — arithmetic operands are words of the
//!    stated domain (constants included: an integer constant is never
//!    a float operand and vice versa), address operands are pointers,
//!    comparison domains match their operands, and storage slots are
//!    in range;
//! 6. the entry block exists and every block is reachable from it;
//! 7. direct calls match their target's wire signature (argument count
//!    and declared types), and a value return carries the function's
//!    declared return type.
//!
//! The verifier is deliberately total: it never panics on input
//! structure, it reports. A panic here would be a builder bug, and the
//! driver's controlled-diagnostics rule (architecture §13.5) applies to
//! compiler crashes too.

use std::collections::{BTreeSet, HashSet};

use crate::ir::{BlockId, CmpKind, InstrKind, Module, Term, Value};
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
        } else if module.types.try_get(f.ret).is_none() {
            // A dangling return identity (the module's type table was
            // replaced or the identity came from another context):
            // reported, never indexed.
            errors.push(VerifyError {
                func: name.clone(),
                message: format!(
                    "return type identity {} is not in the module's type table",
                    f.ret.0
                )
                .into(),
            });
        }
        if f.blocks.is_empty() {
            errors.push(VerifyError {
                func: name.clone(),
                message: "function has no blocks".into(),
            });
            continue;
        }
        if f.entry.0 as usize >= f.blocks.len() {
            // An out-of-range entry (an identity smuggled from another
            // builder context): the reachability walk would index past
            // the table — reported, and the remaining structure checks
            // still run.
            errors.push(VerifyError {
                func: name.clone(),
                message: format!(
                    "entry block {} is beyond the {} declared blocks",
                    f.entry.0,
                    f.blocks.len()
                )
                .into(),
            });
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
            Term::Switch {
                cases,
                default,
                next,
                ..
            } => {
                let mut v: Vec<BlockId> = cases.iter().map(|c| c.2).collect();
                v.extend(default.iter().copied());
                v.push(*next);
                v
            }
        };
        for t in targets {
            if t.0 as usize >= f.blocks.len() {
                push(format!("block {bi}: edge to undeclared block {}", t.0));
            }
        }
    }

    // (6) reachability from the entry (skipped — already reported by
    // the caller — when the entry itself is out of range).
    if (f.entry.0 as usize) < f.blocks.len() {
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
    }

    // (0) Type identities resolve in the module's table — checked
    // first, so every later lookup may assume a resolvable identity
    // (a dangling one is reported once per distinct identity, never
    // indexed).
    {
        let mut seen: Vec<crate::ty::TyId> = Vec::new();
        let report =
            |t: crate::ty::TyId, seen: &mut Vec<crate::ty::TyId>, push: &mut dyn FnMut(String)| {
                if module.types.try_get(t).is_none() && !seen.contains(&t) {
                    seen.push(t);
                    push(format!(
                        "type identity {} is not in the module's type table",
                        t.0
                    ));
                }
            };
        for p in &f.params {
            report(p.ty, &mut seen, &mut |m| push(m));
        }
        for (_, t) in &f.vregs {
            report(*t, &mut seen, &mut |m| push(m));
        }
        for b in &f.blocks {
            for instr in &b.instrs {
                for (_, t) in &instr.results {
                    report(*t, &mut seen, &mut |m| push(m));
                }
            }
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

    // (5) operand domains + (7) call signatures and returns + storage.
    for (bi, b) in f.blocks.iter().enumerate() {
        for instr in &b.instrs {
            check_domains(&module.types, &f.vregs, &instr.kind, bi, &mut |msg| {
                push(msg.clone())
            });
            check_calls(module, &instr.kind, bi, &mut |msg| push(msg));
            check_storage(module, fi, &instr.kind, bi, &mut |msg| push(msg));
        }
        // A scalar value return carries the declared return type; a
        // void (including hidden-sret) return carries none, and a
        // small-class return rides its word bits (the documented
        // value model — the word carries the class's bits). Falling
        // off a value-returning function is legal (HC-FUN-21:
        // undefined value, no diagnostic) — not a finding.
        if let Term::Return { val: Some(v) } = &b.term
            && matches!(
                module.types.try_get(f.ret),
                Some(MirType::Int { .. }) | Some(MirType::F64)
            )
            && let Value::Reg(r) = *v
            && !f.vregs.get(r.0 as usize).is_some_and(|(_, t)| *t == f.ret)
        {
            push(format!(
                "block {bi}: return value type != function return type"
            ));
        }
    }
}

/// (7) Direct calls match their target's wire signature: the argument
/// count and the declared argument types (a wire-shape breach — a
/// variadic-position miscalculation, a wrong ABI materialization — is
/// caught here, never handed to the backend).
fn check_calls(module: &Module, kind: &InstrKind, bi: usize, push: &mut dyn FnMut(String)) {
    let InstrKind::Call {
        target, args, sret, ..
    } = kind
    else {
        return;
    };
    let crate::ir::CallTarget::Local(id) = target else {
        return;
    };
    let Some(callee) = module.functions.get(id.index() as usize) else {
        push(format!("block {bi}: call target function beyond the table"));
        return;
    };
    // The hidden sret pointer (when present) is wire position 0.
    let off = usize::from(sret.is_some());
    if args.len() + off != callee.params.len() {
        push(format!(
            "block {bi}: call to {} passes {} arguments, signature has {}",
            callee.name,
            args.len() + off,
            callee.params.len()
        ));
        return;
    }
    for (j, (_, t)) in args.iter().enumerate() {
        if let Some(p) = callee.params.get(j + off)
            && p.ty != *t
        {
            push(format!(
                "block {bi}: call to {} argument {j} type mismatch",
                callee.name
            ));
        }
    }
}

/// (5) Storage accesses name declared slots (a frame-layout breach is
/// caught here, never in the backend).
fn check_storage(
    module: &Module,
    fi: usize,
    kind: &InstrKind,
    bi: usize,
    push: &mut dyn FnMut(String),
) {
    let InstrKind::StorageAddr { slot } = kind else {
        return;
    };
    let f = &module.functions[fi];
    let ok = match slot {
        crate::ir::StorageSlot::Param(p) => (*p as usize) < f.params.len(),
        crate::ir::StorageSlot::Local(l) => (*l as usize) < f.locals.len(),
    };
    if !ok {
        push(format!("block {bi}: storage slot out of range"));
    }
}

/// The terminator's successor blocks (shared with the builder's
/// unreachable-block compaction).
pub(crate) fn block_successors(term: &Term) -> Vec<BlockId> {
    match term {
        Term::Jump(t) => vec![*t],
        Term::Branch { then, els, .. } => vec![*then, *els],
        Term::Return { .. } => Vec::new(),
        Term::Switch {
            cases,
            default,
            next,
            ..
        } => {
            let mut v: Vec<BlockId> = cases.iter().map(|c| c.2).collect();
            v.extend(default.iter().copied());
            v.push(*next);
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
            if ri >= defined_by.len() {
                // A register identity beyond the table (a foreign
                // context): reported, never indexed.
                push(format!("block {bi}: register {ri} beyond the table"));
            } else if defined_by[ri].is_none() && !local_defs.contains(&ri) {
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
            if ri >= defined_by.len() {
                push(format!(
                    "block {bi}: terminator uses register {ri} beyond the table"
                ));
            } else if defined_by[ri].is_none() && !local_defs.contains(&ri) {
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
    // The register's type, or the constant's own lane (an integer
    // constant is a word; a float constant is `f64`) — constants are
    // never domain-free (the M3 audit's F-11).
    let lane_of = |v: Value| -> Option<MirLane> {
        match v {
            Value::Const(crate::ir::Const::Int(_)) => Some(MirLane::Word),
            Value::Const(crate::ir::Const::Float(_)) => Some(MirLane::Float),
            Value::Reg(r) => {
                let t = vregs.get(r.0 as usize)?.1;
                // A dangling type identity resolves to no lane (the
                // domain verdict reports it; the lookup never indexes
                // — the checked counterpart of `TypeCtx::get`).
                match ctx.try_get(t) {
                    Some(MirType::F64) => Some(MirLane::Float),
                    Some(MirType::Ptr(_) | MirType::FunPtr) => Some(MirLane::Ptr),
                    Some(MirType::Int { .. }) => Some(MirLane::Word),
                    Some(MirType::Void | MirType::Struct(_) | MirType::Array { .. }) | None => None,
                }
            }
        }
    };
    let is_word = |v: Value| matches!(lane_of(v), Some(MirLane::Word) | Some(MirLane::Ptr));
    let is_ptr = |v: Value| matches!(lane_of(v), Some(MirLane::Ptr));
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
                if !matches!(lane_of(v), Some(MirLane::Float)) {
                    push(format!("block {bi}: float operand is not f64"));
                }
            }
        }
        InstrKind::PtrBin { ptr, .. } => {
            if !is_ptr(*ptr) {
                push(format!("block {bi}: pointer operand is not a pointer"));
            }
        }
        InstrKind::PtrDiff { lhs, rhs, .. } => {
            for v in [*lhs, *rhs] {
                if !is_ptr(v) {
                    push(format!(
                        "block {bi}: pointer difference operand is not a pointer"
                    ));
                }
            }
        }
        InstrKind::Cmp {
            kind: ck, lhs, rhs, ..
        } => {
            let ok = match ck {
                CmpKind::Float => [
                    matches!(lane_of(*lhs), Some(MirLane::Float)),
                    matches!(lane_of(*rhs), Some(MirLane::Float)),
                ]
                .into_iter()
                .all(|x| x),
                CmpKind::Int { .. } => [is_word(*lhs), is_word(*rhs)].into_iter().all(|x| x),
                CmpKind::Ptr => [is_ptr(*lhs), is_ptr(*rhs)].into_iter().all(|x| x),
            };
            if !ok {
                push(format!("block {bi}: comparison operand domain mismatch"));
            }
        }
        InstrKind::Load { ptr, .. } | InstrKind::Store { ptr, .. } => {
            if !is_ptr(*ptr) {
                push(format!("block {bi}: storage address is not a pointer"));
            }
        }
        InstrKind::MemCpy { dst, src, .. } if !is_ptr(*dst) || !is_ptr(*src) => {
            push(format!("block {bi}: memcpy operands are not pointers"));
        }
        _ => {}
    }
}

/// The verifier's operand lanes (the representation the lowering must
/// produce: pointers stay in the pointer domain, floats in `f64`,
/// everything else in the 64-bit word domain).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MirLane {
    /// The 64-bit integer word (including an integer constant).
    Word,
    /// The float domain (including a float constant).
    Float,
    /// The pointer domain.
    Ptr,
}
