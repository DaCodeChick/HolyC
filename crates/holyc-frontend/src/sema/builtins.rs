// SPDX-License-Identifier: AGPL-3.0-only
//! Compiler-provided constants and intrinsics.
//!
//! # Built-in float constants
//!
//! The five documented constant names (`pi`, `log2_10`, `log2_e`,
//! `log10_2`, `loge_2`) are compiler-provided F64 values; the bit
//! patterns below are the F64 (IEEE-754 binary64) values used for the
//! same names in kernel-style HolyC. Extended-precision (x87 ten-byte)
//! folding is a code-generation detail (advisory fixture territory), not
//! a language fact — sema sees plain F64.
//!
//! # Intrinsics
//!
//! The `_intern`-bound family is split in two layers:
//!
//! - **Pure conversions** — `ToBool`, `ToF64`, `ToI64`. Their results are
//!   pure functions of operand values; any target can implement them.
//!   They are compiler-bound intrinsics, not library functions.
//! - **Flag-dependent** — `Carry`, `GetRBP`, `GetRFlags`, `SetRFlags`.
//!   These observe machine state (the condition codes / frame pointer)
//!   and lower exclusively through architecture-specific mechanisms
//!   (the `Intrinsic::is_flag_dependent` predicate); sema records their identity and
//!   signatures only, with no instruction-set assumption.
//!
//! Signatures use the language's built-in type names; the parameter
//! names carry no semantic weight.

use super::ty::Signedness;

/// One documented built-in float constant: name and F64 bit pattern.
pub struct BuiltinFloatConst {
    /// The source spelling.
    pub name: &'static str,
    /// The F64 value (from its IEEE-754 binary64 bit pattern).
    pub value: f64,
}

/// The built-in float-constant table (F25).
pub const BUILTIN_FLOAT_CONSTS: &[BuiltinFloatConst] = &[
    BuiltinFloatConst {
        name: "pi",
        value: f64::from_bits(0x4009_21FB_5444_2D18),
    },
    BuiltinFloatConst {
        name: "log2_10",
        value: f64::from_bits(0x400A_934F_0979_A371),
    },
    BuiltinFloatConst {
        name: "log2_e",
        value: f64::from_bits(0x3FF7_1547_652B_82FE),
    },
    BuiltinFloatConst {
        name: "log10_2",
        value: f64::from_bits(0x3FD3_4413_509F_79FF),
    },
    BuiltinFloatConst {
        name: "loge_2",
        value: f64::from_bits(0x3FE6_2E42_FEFA_39EF),
    },
];

/// Looks up a built-in float constant by name.
#[must_use]
pub fn float_const(name: &str) -> Option<f64> {
    BUILTIN_FLOAT_CONSTS
        .iter()
        .find(|c| c.name == name)
        .map(|c| c.value)
}

/// One parameter of an intrinsic signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntrinsicParam {
    /// Parameter width in bytes (documentation value).
    pub size: u32,
    /// Parameter signedness.
    pub signedness: Signedness,
}

/// The return kind of an intrinsic: a scalar (width + signedness,
/// resolved against the built-in table by the analyzer) or a pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetKind {
    /// A scalar return of the given width and signedness class.
    Scalar {
        /// Return width in bytes.
        size: u32,
        /// Signedness class.
        signedness: Signedness,
    },
    /// A `U8 *` return — the frame-pointer value. Pointers follow
    /// `RT_PTR == RT_I64` (8 bytes, signed); the pointee is the byte
    /// type, so the result is a genuine pointer, not a same-width
    /// integer substitute.
    PtrU8,
}

/// The signature of a compiler intrinsic: parameter list and return
/// kind (the sema type identities are resolved by the analyzer against
/// the built-in table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntrinsicSig {
    /// Parameters in declaration order.
    pub params: &'static [IntrinsicParam],
    /// The return kind.
    pub ret: RetKind,
    /// Whether the intrinsic is variadic (none are; kept for uniformity
    /// with user signatures).
    pub variadic: bool,
}

/// The intrinsic signature table, keyed by the analyzer's
/// [`super::Intrinsic`] identities. Widths/signedness use the built-in
/// scalar table's classes: `I64`-family = 8/signed, `F64` = 8/float,
/// `Bool` = 1/signed, `U0` = 0/no-value; `GetRBP` returns a `U8 *`
/// pointer ([`RetKind::PtrU8`], pointer semantics follow `RT_PTR ==
/// RT_I64`).
#[must_use]
pub const fn intrinsic_sig(i: super::Intrinsic) -> IntrinsicSig {
    use super::Intrinsic::*;
    const I64: IntrinsicParam = IntrinsicParam {
        size: 8,
        signedness: Signedness::Signed,
    };
    const F64P: IntrinsicParam = IntrinsicParam {
        size: 8,
        signedness: Signedness::Float,
    };
    match i {
        ToBool => IntrinsicSig {
            params: &[I64],
            ret: RetKind::Scalar {
                size: 1,
                signedness: Signedness::Signed,
            },
            variadic: false,
        },
        ToF64 => IntrinsicSig {
            params: &[I64],
            ret: RetKind::Scalar {
                size: 8,
                signedness: Signedness::Float,
            },
            variadic: false,
        },
        ToI64 => IntrinsicSig {
            params: &[F64P],
            ret: RetKind::Scalar {
                size: 8,
                signedness: Signedness::Signed,
            },
            variadic: false,
        },
        Carry => IntrinsicSig {
            params: &[],
            ret: RetKind::Scalar {
                size: 8,
                signedness: Signedness::Signed,
            },
            variadic: false,
        },
        GetRBP => IntrinsicSig {
            params: &[],
            ret: RetKind::PtrU8,
            variadic: false,
        },
        GetRFlags => IntrinsicSig {
            params: &[],
            ret: RetKind::Scalar {
                size: 8,
                signedness: Signedness::Signed,
            },
            variadic: false,
        },
        SetRFlags => IntrinsicSig {
            params: &[I64],
            ret: RetKind::Scalar {
                size: 0,
                signedness: Signedness::NoValue,
            },
            variadic: false,
        },
    }
}

/// The implicit statement-led call targets.
///
/// A statement-led string is an implicit `Print(fmt, args…)` call and a
/// statement-led char constant an implicit `PutChars(c, args…)` call;
/// the language requires both symbols to be declared and diagnoses
/// their absence. This compiler provides them as
/// built-in variadic declarations (`U0 Print(U8 *, ...)` /
/// `U0 PutChars(I64, ...)`): symbol *declarations* only — resolution
/// stays the embedder's job (architecture §6.2), so no OS behavior is
/// smuggled in.
pub const IMPLICIT_PRINT: &str = "Print";
/// The implicit char-led call target name.
pub const IMPLICIT_PUTCHARS: &str = "PutChars";

/// The exception `throw` surface (M4; the reference's `U0 throw(I64)`):
/// raises the payload to the innermost installed protected region.
pub const IMPLICIT_THROW: &str = "throw";

/// The payload accessor `ExceptCh()` (M4): the running exception's
/// character payload (0 when no exception is in flight).
pub const IMPLICIT_EXCEPT_CH: &str = "ExceptCh";

/// The caller-chain accessor `Caller(I64)` (M4; the reference's
/// `U8 *Caller(I64 num)`): the return address `num` frames up the
/// frame-pointer chain (0 when the chain ends).
pub const IMPLICIT_CALLER: &str = "Caller";

#[cfg(test)]
mod tests {
    use super::*;

    /// The float-constant table matches the documented five, and the
    /// bit patterns decode to the expected approximations.
    #[test]
    fn float_consts() {
        assert_eq!(BUILTIN_FLOAT_CONSTS.len(), 5);
        assert!((float_const("pi").unwrap() - std::f64::consts::PI).abs() < 1e-15);
        assert!((float_const("log2_10").unwrap() - 10.0f64.log2()).abs() < 1e-12);
        assert!((float_const("log2_e").unwrap() - (1.0 / std::f64::consts::LN_2)).abs() < 1e-12);
        assert!((float_const("log10_2").unwrap() - 2.0f64.log10()).abs() < 1e-12);
        assert!((float_const("loge_2").unwrap() - std::f64::consts::LN_2).abs() < 1e-12);
    }

    /// Intrinsic signatures are total over the intrinsic family.
    #[test]
    fn intrinsic_sigs_total() {
        use super::super::Intrinsic::*;
        for i in [ToBool, ToF64, ToI64, Carry, GetRBP, GetRFlags, SetRFlags] {
            let s = intrinsic_sig(i);
            assert!(!s.variadic);
        }
        assert!(Carry.is_flag_dependent());
        assert!(!ToI64.is_flag_dependent());
    }
}
