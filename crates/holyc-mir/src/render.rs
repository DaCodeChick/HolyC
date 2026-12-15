// SPDX-License-Identifier: AGPL-3.0-only
//! Deterministic inspection output for MIR.
//!
//! The rendering exists for three sanctioned consumers: the
//! deterministic output selftest, human inspection during development,
//! and the `--dump-mir`-class driver diagnostics. The format is
//! stable and total: it never panics on any [`Module`] and sorts
//! nothing implicitly (function, block, and instruction order are the
//! module's own order — the lowering is deterministic, so the output
//! is deterministic).

use std::fmt::Write as _;

use crate::ir::{
    BlockId, CallTarget, CmpKind, Const, ConvOp, FlagOp, FloatBinOp, Instr, InstrKind, IntBinOp,
    Module, PtrBinOp, Term, Value,
};

/// Renders a module to stable inspection text.
#[must_use]
pub fn render(module: &Module) -> String {
    let mut out = String::new();
    render_types(module, &mut out);
    render_globals(module, &mut out);
    render_externs(module, &mut out);
    for (i, f) in module.functions.iter().enumerate() {
        let _ = writeln!(out, "function {i} {}", f.name);
        if f.export {
            let _ = writeln!(out, "  export");
        }
        let _ = write!(out, "  params: ");
        for (j, p) in f.params.iter().enumerate() {
            if j > 0 {
                let _ = write!(out, ", ");
            }
            let _ = write!(out, "{}: {}", p.name, module.types.render(p.ty));
        }
        let _ = writeln!(out);
        let _ = writeln!(out, "  ret: {}", module.types.render(f.ret));
        for l in &f.locals {
            let _ = writeln!(out, "  local {}: {}", l.name, module.types.render(l.ty));
        }
        for (bi, b) in f.blocks.iter().enumerate() {
            let _ = writeln!(out, "block {bi}:");
            for instr in &b.instrs {
                render_instr(module, instr, &mut out);
            }
            render_term(&b.term, module, &mut out);
        }
    }
    out
}

fn render_types(module: &Module, out: &mut String) {
    let _ = writeln!(out, "; types");
    for l in module.types.layouts() {
        let _ = writeln!(
            out,
            "struct {} size={}",
            if l.name.is_empty() {
                "<anon>"
            } else {
                &*l.name
            },
            l.size
        );
        for fld in &l.fields {
            let _ = writeln!(
                out,
                "  field {} @{}: {}",
                fld.name,
                fld.offset,
                module.types.render(fld.ty)
            );
        }
    }
}

fn render_globals(module: &Module, out: &mut String) {
    let _ = writeln!(out, "; globals");
    for g in &module.globals {
        let _ = write!(out, "global {} : {}", g.name, module.types.render(g.ty));
        if g.export {
            let _ = write!(out, " [export]");
        }
        match &g.init {
            crate::ir::GlobalInit::Zero => {
                let _ = write!(out, " = zero");
            }
            crate::ir::GlobalInit::Int(i) => {
                let _ = write!(out, " = {i}");
            }
            crate::ir::GlobalInit::Float(f) => {
                let _ = write!(out, " = {f:?}f64");
            }
            crate::ir::GlobalInit::Words(w) => {
                let _ = write!(out, " = {} word(s)", w.len());
            }
            crate::ir::GlobalInit::Bytes(b) => {
                let _ = write!(out, " = {} byte(s)", b.len());
            }
        }
        let _ = writeln!(out);
    }
}

fn render_externs(module: &Module, out: &mut String) {
    let _ = writeln!(out, "; externs");
    for e in &module.externs {
        let _ = writeln!(out, "extern {}", e.name);
    }
}

fn render_value(v: Value) -> String {
    match v {
        Value::Reg(r) => format!("%v{}", r.index()),
        Value::Const(Const::Int(i)) => format!("{i}"),
        Value::Const(Const::Float(f)) => format!("{f:?}f64"),
    }
}

fn render_results(instr: &Instr) -> String {
    if instr.results.is_empty() {
        String::new()
    } else {
        let mut s = String::new();
        for (r, _) in &instr.results {
            let _ = write!(s, "%v{} = ", r.index());
        }
        s
    }
}

fn render_instr(module: &Module, instr: &Instr, out: &mut String) {
    let _ = write!(out, "  {}", render_results(instr));
    match &instr.kind {
        InstrKind::IntBin {
            op,
            signed,
            lhs,
            rhs,
        } => {
            let _ = write!(
                out,
                "{} {} {}  ; {}",
                render_value(*lhs),
                int_bin_ch(*op),
                render_value(*rhs),
                if *signed { "signed" } else { "unsigned" }
            );
        }
        InstrKind::FloatBin { op, lhs, rhs } => {
            let _ = write!(
                out,
                "{} {} {}",
                render_value(*lhs),
                float_bin_ch(*op),
                render_value(*rhs)
            );
        }
        InstrKind::PtrBin { op, ptr, off } => {
            let _ = write!(
                out,
                "{} {} {}",
                render_value(*ptr),
                ptr_bin_ch(*op),
                render_value(*off)
            );
        }
        InstrKind::PtrDiff {
            lhs,
            rhs,
            elem_size,
        } => {
            let _ = write!(
                out,
                "ptrdiff {}, {} / {elem_size}",
                render_value(*lhs),
                render_value(*rhs)
            );
        }
        InstrKind::Cmp { op, kind, lhs, rhs } => {
            let k = match kind {
                CmpKind::Int { signed } => {
                    if *signed {
                        "cmp.s"
                    } else {
                        "cmp.u"
                    }
                }
                CmpKind::Float => "cmp.f",
                CmpKind::Ptr => "cmp.ptr",
            };
            let _ = write!(
                out,
                "{k} {} {} {}",
                cmp_ch(*op),
                render_value(*lhs),
                render_value(*rhs)
            );
        }
        InstrKind::Conv { op, val } => {
            let _ = write!(out, "{} {}", conv_name(*op), render_value(*val));
        }
        InstrKind::Load { ptr, ty } => {
            let _ = write!(
                out,
                "load [{}] : {}",
                render_value(*ptr),
                module.types.render(*ty)
            );
        }
        InstrKind::Store { ptr, val, ty } => {
            let _ = write!(
                out,
                "store [{}] <- {} : {}",
                render_value(*ptr),
                render_value(*val),
                module.types.render(*ty)
            );
        }
        InstrKind::MemCpy { dst, src, size } => {
            let _ = write!(
                out,
                "memcpy {}, {} / {size}",
                render_value(*dst),
                render_value(*src)
            );
        }
        InstrKind::Call { target, args, sret } => {
            let t = match target {
                CallTarget::Local(f) => format!("fn#{}", f.index()),
                CallTarget::Extern(n, true) => format!("@{n} (variadic)"),
                CallTarget::Extern(n, false) => format!("@{n}"),
            };
            let _ = write!(out, "call {t}(");
            for (j, (a, ty)) in args.iter().enumerate() {
                if j > 0 {
                    let _ = write!(out, ", ");
                }
                let _ = write!(out, "{}: {}", render_value(*a), module.types.render(*ty));
            }
            let _ = write!(out, ")");
            if let Some(s) = sret {
                let _ = write!(out, " sret={}", render_value(*s));
            }
        }
        InstrKind::IndirectCall { fp, args, sret } => {
            let _ = write!(out, "icall {}(", render_value(*fp));
            for (j, (a, ty)) in args.iter().enumerate() {
                if j > 0 {
                    let _ = write!(out, ", ");
                }
                let _ = write!(out, "{}: {}", render_value(*a), module.types.render(*ty));
            }
            let _ = write!(out, ")");
            if let Some(s) = sret {
                let _ = write!(out, " sret={}", render_value(*s));
            }
        }
        InstrKind::PatchPoint => {
            let _ = write!(out, "patchpoint");
        }
        InstrKind::FlagOp { op, arg } => {
            let _ = write!(out, "flagop {}", flag_name(*op));
            if let Some(a) = arg {
                let _ = write!(out, " {}", render_value(*a));
            }
        }
        // Address materializations: the storage/global identity.
        InstrKind::StorageAddr { slot } => {
            let _ = write!(out, "addr {slot:?}");
        }
        InstrKind::GlobalAddr { index } => {
            let name = module
                .globals
                .get(*index)
                .map(|g| g.name.as_ref())
                .unwrap_or("?");
            let _ = write!(out, "addr global {name}");
        }
        InstrKind::FuncAddr { target } => {
            let _ = write!(out, "addr func ");
            render_call_target(target, module, out);
        }
    }
    let _ = writeln!(out);
}

fn render_term(term: &Term, module: &Module, out: &mut String) {
    let id = |b: BlockId| format!("^b{}", b.index());
    match term {
        Term::Jump(t) => {
            let _ = writeln!(out, "    jump {}", id(*t));
        }
        Term::Branch { cond, then, els } => {
            let _ = writeln!(
                out,
                "    br {} ? {} : {}",
                render_value(*cond),
                id(*then),
                id(*els)
            );
        }
        Term::Return { val } => match val {
            Some(v) => {
                let _ = writeln!(out, "    ret {}", render_value(*v));
            }
            None => {
                let _ = writeln!(out, "    ret");
            }
        },
        Term::Switch {
            val,
            cases,
            default,
            next,
        } => {
            let _ = write!(out, "    switch {} [", render_value(*val));
            for (i, (lo, hi, b)) in cases.iter().enumerate() {
                if i > 0 {
                    let _ = write!(out, ", ");
                }
                let _ = write!(out, "{lo}..={hi} -> {}", id(*b));
            }
            let _ = write!(out, "]");
            if let Some(d) = default {
                let _ = write!(out, " default {}", id(*d));
            }
            let _ = write!(out, " next {}", id(*next));
            let _ = writeln!(out);
        }
    }
    let _ = module; // module context reserved for type-annotated output
}

/// Renders a call target (shared by calls and function addresses).
fn render_call_target(target: &CallTarget, module: &Module, out: &mut String) {
    match target {
        CallTarget::Local(id) => {
            let name = module
                .functions
                .get(id.index() as usize)
                .map(|f| f.name.as_ref())
                .unwrap_or("?");
            let _ = write!(out, "{name}");
        }
        CallTarget::Extern(name, variadic) => {
            let _ = write!(out, "extern {name}");
            if *variadic {
                let _ = write!(out, " (...)");
            }
        }
    }
}

const fn int_bin_ch(op: IntBinOp) -> &'static str {
    match op {
        IntBinOp::Add => "+",
        IntBinOp::Sub => "-",
        IntBinOp::Mul => "*",
        IntBinOp::Div => "/",
        IntBinOp::Rem => "%",
        IntBinOp::Shl => "<<",
        IntBinOp::Shr => ">>",
        IntBinOp::And => "&",
        IntBinOp::Or => "|",
        IntBinOp::Xor => "^",
    }
}

const fn float_bin_ch(op: FloatBinOp) -> &'static str {
    match op {
        FloatBinOp::Add => "+",
        FloatBinOp::Sub => "-",
        FloatBinOp::Mul => "*",
        FloatBinOp::Div => "/",
        FloatBinOp::Pow => "pow",
    }
}

const fn ptr_bin_ch(op: PtrBinOp) -> &'static str {
    match op {
        PtrBinOp::Add => "+",
        PtrBinOp::Sub => "-",
    }
}

const fn cmp_ch(op: crate::ir::CmpOp) -> &'static str {
    match op {
        crate::ir::CmpOp::Eq => "==",
        crate::ir::CmpOp::Ne => "!=",
        crate::ir::CmpOp::Lt => "<",
        crate::ir::CmpOp::Le => "<=",
        crate::ir::CmpOp::Gt => ">",
        crate::ir::CmpOp::Ge => ">=",
    }
}

const fn conv_name(op: ConvOp) -> &'static str {
    match op {
        ConvOp::Trunc { .. } => "trunc",
        ConvOp::SExt { .. } => "sext",
        ConvOp::ZExt { .. } => "zext",
        ConvOp::Bitcast => "bitcast",
        ConvOp::FToS => "ftos",
        ConvOp::FToU => "ftou",
        ConvOp::STof => "stof",
        ConvOp::UTof => "utof",
    }
}

const fn flag_name(op: FlagOp) -> &'static str {
    match op {
        FlagOp::Carry => "carry",
        FlagOp::GetRFlags => "getrflags",
        FlagOp::SetRFlags => "setrflags",
        FlagOp::GetRBP => "getrbp",
    }
}
