// SPDX-License-Identifier: AGPL-3.0-only
//! The function builder: block and register allocation with span
//! tracking.
//!
//! The builder is the only sanctioned way to construct a
//! [`MirFunction`]: registers are allocated with their types, blocks
//! are created sealed, and terminators are set exactly once. The
//! verifier (`super::verify`) re-checks the invariants afterwards —
//! the builder makes malformed construction hard, the verifier makes
//! it impossible to miss.

use holyc_frontend::diag::Span;

use crate::ir::{
    Block, BlockId, FuncId, Instr, InstrKind, Local, MirFunction, Param, Term, VRegId, Value,
};
use crate::ty::TyId;
use crate::verify::block_successors;

/// Builds one MIR function.
#[derive(Debug)]
pub struct FnBuilder {
    func: MirFunction,
    next_block: u32,
    /// The block currently receiving instructions.
    cur: BlockId,
    /// Blocks whose terminator is not yet set.
    open: Vec<BlockId>,
}

impl FnBuilder {
    /// Starts a function.
    ///
    /// `param_regs` registers the wire parameters (the lowering
    /// materializes the ABI: sret pointers and variadic vectors are
    /// parameters like any other).
    pub fn new(name: Box<str>, span: Span, export: bool, params: Vec<Param>) -> Self {
        // Parameters occupy the low register numbers (wire order).
        let vregs = params
            .iter()
            .enumerate()
            .map(|(i, p)| (VRegId(i as u32), p.ty))
            .collect();
        let func = MirFunction {
            name,
            span,
            export,
            params,
            // Set by `set_ret` before any emission; the placeholder
            // is a distinguishable value the verifier can flag.
            ret: TyId(u32::MAX),
            locals: Vec::new(),
            vregs,
            blocks: Vec::new(),
            entry: BlockId(0),
        };
        // The entry block exists from the start (block 0).
        let mut func = func;
        func.blocks.push(Block {
            instrs: Vec::new(),
            term: Term::Return { val: None }, // placeholder; set before finish
        });
        Self {
            func,
            next_block: 1,
            cur: BlockId(0),
            open: vec![BlockId(0)],
        }
    }

    /// Sets the return type.
    pub fn set_ret(&mut self, ty: TyId) {
        self.func.ret = ty;
    }

    /// The function under construction.
    #[must_use]
    pub const fn func(&self) -> &MirFunction {
        &self.func
    }

    /// Consumes the builder, returning the function.
    ///
    /// Unreachable blocks are **dropped** and every terminator edge
    /// remapped: the lowering reserves placeholder blocks that no
    /// control-flow edge can reach (a sub-switch porch's first-walk
    /// placeholder, a `label:` never jumped to and never fallen into),
    /// and unreachable code is unobservable — dropping it keeps the
    /// function's semantics while satisfying the verifier's
    /// reachability requirement. Blocks are only dropped when none of
    /// their predecessors survive, so a reachable block's edges are
    /// never rewritten.
    ///
    /// # Panics
    ///
    /// Panics if a block was left without a terminator (the builder
    /// contract: every created block is terminated before `finish`).
    pub fn finish(mut self) -> MirFunction {
        debug_assert!(
            self.open.is_empty(),
            "every block must be terminated before finish"
        );
        self.compact_unreachable();
        self.func
    }

    /// Drops unreachable blocks and remaps the surviving terminators'
    /// edges (see [`FnBuilder::finish`]).
    fn compact_unreachable(&mut self) {
        let count = self.func.blocks.len();
        // Reachability from the entry over terminator edges; edges to
        // out-of-range blocks are ignored here (the verifier reports
        // them — lowering never produces one).
        let mut reachable = vec![false; count];
        let mut work = vec![BlockId(0)];
        reachable[0] = true;
        while let Some(b) = work.pop() {
            for t in block_successors(&self.func.blocks[b.0 as usize].term) {
                let ix = t.0 as usize;
                if ix < count && !reachable[ix] {
                    reachable[ix] = true;
                    work.push(t);
                }
            }
        }
        if reachable.iter().all(|r| *r) {
            return; // the common shape: nothing to do
        }
        // Old index → new index (dropped blocks map to themselves; no
        // surviving edge targets one, so the value is never read).
        let mut map = vec![0u32; count];
        let mut kept = Vec::with_capacity(count);
        for (old, block) in self.func.blocks.drain(..).enumerate() {
            if !reachable[old] {
                continue;
            }
            map[old] = kept.len() as u32;
            kept.push(block);
        }
        self.func.blocks = kept;
        for block in &mut self.func.blocks {
            block.term = match std::mem::replace(&mut block.term, Term::Return { val: None }) {
                Term::Jump(t) => Term::Jump(BlockId(map[t.0 as usize])),
                Term::Branch { cond, then, els } => Term::Branch {
                    cond,
                    then: BlockId(map[then.0 as usize]),
                    els: BlockId(map[els.0 as usize]),
                },
                Term::Switch {
                    val,
                    mut cases,
                    default,
                    next,
                } => {
                    for c in &mut cases {
                        c.2 = BlockId(map[c.2.0 as usize]);
                    }
                    Term::Switch {
                        val,
                        cases,
                        default: default.map(|d| BlockId(map[d.0 as usize])),
                        next: BlockId(map[next.0 as usize]),
                    }
                }
                r => r,
            };
        }
    }

    /// Creates a new open block **without switching** to it; returns
    /// its identity.
    ///
    /// The new block is open (its terminator is unset); the caller
    /// emits into the *current* block and `activate`s the new one
    /// explicitly — the control-flow shape the lowering needs
    /// (evaluate the condition in the current block, then branch).
    pub fn new_block(&mut self) -> BlockId {
        let id = BlockId(self.next_block);
        self.next_block += 1;
        self.func.blocks.push(Block {
            instrs: Vec::new(),
            term: Term::Return { val: None }, // placeholder; verifier rejects unset terms
        });
        self.open.push(id);
        id
    }

    /// The current block.
    #[must_use]
    pub const fn cur_block(&self) -> BlockId {
        self.cur
    }

    /// Switches to an existing block (must be open).
    ///
    /// # Panics
    ///
    /// Panics when targeting a non-open or unknown block (builder
    /// invariant).
    pub fn switch_to(&mut self, id: BlockId) {
        debug_assert!(
            self.open.contains(&id),
            "switch target must be an open block"
        );
        self.cur = id;
    }

    /// Closes the current block for instruction emission (it must have
    /// a terminator set). No-op safe: emitting after terminator setting
    /// is a builder-contract violation caught by the verifier.
    pub fn seal(&mut self, id: BlockId) {
        self.open.retain(|&b| b != id);
    }

    /// Allocates a register of the given type.
    pub fn alloc(&mut self, ty: TyId) -> Value {
        let id = VRegId(self.func.vregs.len() as u32);
        self.func.vregs.push((id, ty));
        Value::Reg(id)
    }

    /// Emits an instruction with one result register; returns the value.
    pub fn emit1(&mut self, span: Span, ty: TyId, kind: InstrKind) -> Value {
        let r = self.alloc(ty);
        let reg = r.reg().expect("alloc returns a register");
        self.func.blocks[self.cur.0 as usize].instrs.push(Instr {
            span,
            results: vec![(reg, ty)],
            kind,
        });
        r
    }

    /// Emits an instruction with two result registers; returns them.
    pub fn emit2(&mut self, span: Span, ty1: TyId, ty2: TyId, kind: InstrKind) -> (Value, Value) {
        let r1 = self.alloc(ty1);
        let r2 = self.alloc(ty2);
        let (g1, g2) = (
            r1.reg().expect("alloc returns a register"),
            r2.reg().expect("alloc returns a register"),
        );
        self.func.blocks[self.cur.0 as usize].instrs.push(Instr {
            span,
            results: vec![(g1, ty1), (g2, ty2)],
            kind,
        });
        (r1, r2)
    }

    /// Emits a result-less instruction.
    pub fn emit(&mut self, span: Span, kind: InstrKind) {
        self.func.blocks[self.cur.0 as usize].instrs.push(Instr {
            span,
            results: Vec::new(),
            kind,
        });
    }

    /// Sets the current block's terminator and closes it.
    pub fn terminate(&mut self, term: Term) {
        let block = &mut self.func.blocks[self.cur.0 as usize];
        block.term = term;
        self.seal(self.cur);
    }

    /// Appends a finished block (used to assemble pre-built bodies).
    pub fn push_block(&mut self, block: Block) -> BlockId {
        let id = BlockId(self.next_block);
        self.next_block += 1;
        self.func.blocks.push(block);
        id
    }

    /// Reserves a block identity **without** switching to it and
    /// **without** opening it (label targets: `goto` may jump to a
    /// label whose `label:` statement has not been lowered yet; an
    /// unactivated reserved block must be terminated before `finish`).
    pub fn reserve_block(&mut self) -> BlockId {
        self.push_block(Block {
            instrs: Vec::new(),
            // Placeholder; the activation path replaces it.
            term: Term::Return { val: None },
        })
    }

    /// Switches to a reserved block and opens it for emission (the
    /// `label:` statement activation path).
    ///
    /// # Panics
    ///
    /// Panics when targeting an unknown block (builder invariant).
    pub fn activate(&mut self, id: BlockId) {
        debug_assert!(
            (id.0 as usize) < self.func.blocks.len(),
            "activation target must exist"
        );
        self.cur = id;
        if !self.open.contains(&id) {
            self.open.push(id);
        }
    }

    /// Whether a block still accepts instructions (its terminator is
    /// not yet set).
    #[must_use]
    pub fn is_sealed(&self, id: BlockId) -> bool {
        !self.open.contains(&id)
    }

    /// The index of the current block.
    #[must_use]
    pub const fn cur_index(&self) -> u32 {
        self.cur.0
    }

    /// Declares a local (declared-width storage).
    pub fn add_local(&mut self, name: Box<str>, ty: TyId, span: Span) {
        self.func.locals.push(Local { name, ty, span });
    }
}

/// Registers a function in a module-shaped sink. The lowering owns the
/// module assembly; this helper exists so builders and module
/// registration stay in one vocabulary.
#[must_use]
pub fn register_function(
    functions: &mut Vec<MirFunction>,
    by_name: &mut std::collections::HashMap<Box<str>, FuncId>,
    func: MirFunction,
) -> FuncId {
    let id = FuncId(functions.len() as u32);
    by_name.insert(func.name.clone(), id);
    functions.push(func);
    id
}
