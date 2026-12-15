// SPDX-License-Identifier: AGPL-3.0-only
//! The compile-time constant folder.
//!
//! M2 folds the *documented constant subset*: literals, the unary and
//! binary operator set (with the language's 64-bit wrapping evaluation
//! semantics), postfix casts, `sizeof`/`offset` over resolved layouts,
//! and `defined`. The folder powers array dimensions, `$$=` member
//! offsets, switch case labels, and constant-initializer recording.
//!
//! # What is deliberately *not* folded
//!
//! The reference evaluates arbitrary "constant" expressions by compiling
//! and *executing* them at compile time (`LexExpressionI64`). M2 has no
//! execution engine; an expression outside the constant subset folds to
//! `None` ("not a compile-time constant") and the consumer applies its
//! documented permissive rule (unspecified array dimension accepted;
//! non-constant switch case skipped from range/duplicate checking;
//! non-constant `$$=` offset ignored). The M3 const-eval engine
//! subsumes this folder.
//!
//! Integer arithmetic wraps (matching 64-bit machine evaluation);
//! division by zero and out-of-range shift counts fold to `None` rather
//! than trapping.

use crate::parser::ast::{AssignOp, BinOp, UnOp};

/// A folded compile-time constant value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Const {
    /// Integer constant (I64 semantics, wrapping).
    Int(i64),
    /// Floating constant (F64 semantics).
    Float(f64),
}

impl Const {
    /// Truthiness per HolyC: zero / 0.0 is false, everything else true.
    #[must_use]
    pub fn truthy(&self) -> bool {
        match self {
            Self::Int(i) => *i != 0,
            Self::Float(f) => *f != 0.0,
        }
    }

    /// The constant as an integer (floats truncate toward zero, the
    /// language's documented float→int conversion).
    #[must_use]
    pub fn as_int(&self) -> i64 {
        match self {
            Self::Int(i) => *i,
            Self::Float(f) => *f as i64,
        }
    }

    /// The constant as a float.
    #[must_use]
    pub fn as_float(&self) -> f64 {
        match self {
            Self::Int(i) => *i as f64,
            Self::Float(f) => *f,
        }
    }
}

/// Folds one binary operator on two integer constants (wrapping 64-bit
/// semantics). Returns `None` for division/modulo by zero. Shift counts
/// fold with the machine mask (the low six bits): the constant lane and
/// the runtime lane agree by construction — the reference compiler's own
/// constant folder applies its masked machine shift (`OptPass012.HC`).
#[must_use]
pub fn fold_int_bin(op: BinOp, a: i64, b: i64) -> Option<i64> {
    let r = match op {
        BinOp::Add => a.wrapping_add(b),
        BinOp::Sub => a.wrapping_sub(b),
        BinOp::Mul => a.wrapping_mul(b),
        BinOp::Div => {
            if b == 0 {
                return None;
            }
            a.wrapping_div(b)
        }
        BinOp::Mod => {
            if b == 0 {
                return None;
            }
            a.wrapping_rem(b)
        }
        BinOp::BitAnd => a & b,
        BinOp::Or => a | b,
        BinOp::Xor => a ^ b,
        BinOp::Shl => a.wrapping_shl((b as u64 & 63) as u32),
        BinOp::Shr => a.wrapping_shr((b as u64 & 63) as u32),
        BinOp::Pow => {
            // Integer power: only small non-negative exponents fold; the
            // operator is right-associative float-first in the language.
            if !(0..=64).contains(&b) {
                return None;
            }
            let mut acc = 1i64;
            for _ in 0..b {
                acc = acc.wrapping_mul(a);
            }
            acc
        }
        // Comparisons and boolean operators yield truth values; the
        // analyzer folds them where the operand types demand it.
        BinOp::EquEqu => i64::from(a == b),
        BinOp::NotEqu => i64::from(a != b),
        BinOp::Less => i64::from(a < b),
        BinOp::Greater => i64::from(a > b),
        BinOp::LessEqu => i64::from(a <= b),
        BinOp::GreaterEqu => i64::from(a >= b),
        BinOp::AndAnd => i64::from(a != 0 && b != 0),
        BinOp::OrOr => i64::from(a != 0 || b != 0),
        // The XOR of the operands' truth bits (the reference runtime
        // lane, `BackB.HC` `ICXorXor`) — coherent with the runtime's
        // logical `^^`.
        BinOp::XorXor => i64::from((a != 0) ^ (b != 0)),
    };
    Some(r)
}

/// Folds one assignment operator given the stored value and the right
/// operand (the `op=` desugaring, HC-EXP-18).
#[must_use]
pub fn fold_assign(op: AssignOp, a: i64, b: i64) -> Option<i64> {
    let bin = match op {
        AssignOp::Equ => return Some(b),
        AssignOp::Add => BinOp::Add,
        AssignOp::Sub => BinOp::Sub,
        AssignOp::Mul => BinOp::Mul,
        AssignOp::Div => BinOp::Div,
        AssignOp::Mod => BinOp::Mod,
        AssignOp::BitAnd => BinOp::BitAnd,
        AssignOp::Or => BinOp::Or,
        AssignOp::Xor => BinOp::Xor,
        AssignOp::Shl => BinOp::Shl,
        AssignOp::Shr => BinOp::Shr,
    };
    fold_int_bin(bin, a, b)
}

/// Folds one unary operator on an integer constant.
#[must_use]
pub fn fold_int_un(op: UnOp, a: i64) -> Option<i64> {
    match op {
        UnOp::Not => Some(i64::from(a == 0)),
        UnOp::Plus => Some(a),
        UnOp::Neg => Some(a.wrapping_neg()),
        UnOp::BCompl => Some(!a),
        // `*`, `&`, and the inc/dec forms are not value operators for
        // constant folding.
        UnOp::Deref | UnOp::Addr | UnOp::PreInc | UnOp::PreDec => None,
    }
}

/// Numeric conversion of a folded constant across a cast's type widths
/// (the language's float↔int conversion is "normal C"; same-width casts
/// reinterpret bits). `to_float` selects the direction; `to_size`/
/// `from_size` are the operand and target widths in bytes.
#[must_use]
pub fn fold_cast(c: Const, to_size: u32, to_float: bool) -> Const {
    match (c, to_float) {
        (Const::Int(i), false) => {
            // Integer → integer: truncate to the target width, keeping
            // the target's signedness out of the value model (evaluation
            // is 64-bit; storage truncation is a store-time fact M3
            // applies). The folded constant keeps the full value.
            let _ = to_size;
            Const::Int(i)
        }
        (Const::Int(i), true) => Const::Float(i as f64),
        (Const::Float(f), false) => Const::Int(f as i64),
        (Const::Float(f), true) => Const::Float(f),
    }
}
