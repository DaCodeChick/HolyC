// SPDX-License-Identifier: AGPL-3.0-only
//! Compiler-provided constants and intrinsics.
//!
//! # Built-in float constants
//!
//! The five documented constant names (`pi`, `log2_10`, `log2_e`,
//! `log10_2`, `loge_2`) are compiler-provided F64 values. The reference
//! injects them from its backend constant table; the bit patterns below
//! are the F64 (IEEE-754 binary64) values the kernel headers use for the
//! same names. The reference's x87 ten-byte folding is a code-generation
//! detail (advisory fixture territory), not a language fact — sema sees
//! plain F64.
//!
//! # Intrinsics
//!
//! The `_intern`-bound family is split in two layers:
//!
//! - **Pure conversions** — `ToBool`, `ToF64`, `ToI64`. Their results are
//!   pure functions of operand values; any target can implement them.
//!   (Origin resolved at M2: the reference declares them `public
//!   _intern IC_TO_*` in its kernel headers — compiler-bound
//!   intrinsics, not library functions.)
//! - **Flag-dependent** — `Carry`, `GetRBP`, `GetRFlags`, `SetRFlags`.
//!   These observe machine state (the condition codes / frame pointer)
//!   and lower exclusively through architecture-specific mechanisms
//!   ([`Intrinsic::is_flag_dependent`]); sema records their identity and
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

/// The signature of a compiler intrinsic: parameter list and return
/// type, described by width and signedness (the sema type identities are
/// resolved by the analyzer against the built-in table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntrinsicSig {
    /// Parameters in declaration order.
    pub params: &'static [IntrinsicParam],
    /// Return width in bytes.
    pub ret_size: u32,
    /// Return signedness.
    pub ret_signedness: Signedness,
    /// Whether the intrinsic is variadic (none are; kept for uniformity
    /// with user signatures).
    pub variadic: bool,
}

/// The intrinsic signature table, keyed by the analyzer's
/// [`super::Intrinsic`] identities. Widths/signedness use the built-in
/// scalar table's classes: `I64`-family = 8/signed, `F64` = 8/float,
/// `Bool` = 1/signed, `U8 *` = 8/signed (pointer semantics follow
/// `RT_PTR == RT_I64`), `U0` = 0/no-value.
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
            ret_size: 1,
            ret_signedness: Signedness::Signed,
            variadic: false,
        },
        ToF64 => IntrinsicSig {
            params: &[I64],
            ret_size: 8,
            ret_signedness: Signedness::Float,
            variadic: false,
        },
        ToI64 => IntrinsicSig {
            params: &[F64P],
            ret_size: 8,
            ret_signedness: Signedness::Signed,
            variadic: false,
        },
        Carry => IntrinsicSig {
            params: &[],
            ret_size: 8,
            ret_signedness: Signedness::Signed,
            variadic: false,
        },
        GetRBP => IntrinsicSig {
            params: &[],
            ret_size: 8,
            ret_signedness: Signedness::Signed,
            variadic: false,
        },
        GetRFlags => IntrinsicSig {
            params: &[],
            ret_size: 8,
            ret_signedness: Signedness::Signed,
            variadic: false,
        },
        SetRFlags => IntrinsicSig {
            params: &[I64],
            ret_size: 0,
            ret_signedness: Signedness::NoValue,
            variadic: false,
        },
    }
}

/// The implicit statement-led call targets.
///
/// A statement-led string is an implicit `Print(fmt, args…)` call and a
/// statement-led char constant an implicit `PutChars(c, args…)` call;
/// the reference requires both symbols to be declared (kernel headers)
/// and diagnoses their absence. This compiler provides them as
/// built-in variadic declarations (`U0 Print(U8 *, ...)` /
/// `U0 PutChars(I64, ...)`): symbol *declarations* only — resolution
/// stays the embedder's job (architecture §6.2), so no OS behavior is
/// smuggled in.
pub const IMPLICIT_PRINT: &str = "Print";
/// The implicit char-led call target name.
pub const IMPLICIT_PUTCHARS: &str = "PutChars";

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
