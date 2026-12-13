// SPDX-License-Identifier: AGPL-3.0-only
//! Target data layout and the capability table (D10, `docs/01` §8.1).
//!
//! # Principle: target facts are data, never `cfg`
//!
//! Nothing in this module — and nothing downstream that consumes it — may
//! branch on `cfg!(target_pointer_width)`, `cfg!(target_endian)`, or
//! host-architecture assumptions. Pointer width and endianness are
//! **derived from the target triple** ([`TargetInfo`]); ISA-level
//! capabilities come from the **capability table** ([`Capabilities`]),
//! which is seeded exclusively with facts experimentally verified at M0
//! (`research/notes/backend-verification.md`, 2026-12-12).
//!
//! The table is a whitelist: an architecture absent from it gets
//! conservatively empty capabilities, so an unverified target can never
//! silently gain a feature.

use target_lexicon::{Architecture, Endianness as LexEndianness, Triple};
use thiserror::Error;

/// Parsing/lookup failure for target triples.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum TargetError {
    /// The string is not a valid target triple.
    #[error("invalid target triple: {0}")]
    InvalidTriple(String),
    /// The triple's architecture has no entry in the capability table.
    #[error("architecture not in the capability table: {0}")]
    UnknownArchitecture(String),
}

/// Byte order of a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Endianness {
    /// Least-significant byte first.
    Little,
    /// Most-significant byte first.
    Big,
}

/// Instruction-set family, normalized from a triple.
///
/// Variants exist only where the M0-verified backend supports them or the
/// triple parses to a known family; adding a variant is a data change, not
/// a codegen rewrite (backend-swap headroom, `docs/01` §13.8 item 14).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Arch {
    /// x86-64 / AMD64.
    X86_64,
    /// ARM 64-bit (AArch64).
    AArch64,
    /// RISC-V 64-bit.
    Riscv64,
    /// IBM s390x (big-endian).
    S390x,
    /// Any other 64-bit architecture the triple parser recognizes.
    Other64(Box<str>),
    /// A 32-bit or otherwise non-64-bit architecture.
    ///
    /// Cranelift 0.138.1 does not implement 32-bit targets (M0-verified);
    /// the variant exists so the *representation* does not preclude them
    /// (requirement: no hardcoded pointer-width assumptions).
    Other32(Box<str>),
}

impl Arch {
    /// Normalizes a [`target_lexicon::Architecture`] into an [`Arch`].
    fn from_lex(arch: &Architecture, pointer_width: Option<u16>) -> Arch {
        match arch {
            Architecture::X86_64 | Architecture::X86_64h => Arch::X86_64,
            Architecture::Aarch64(_) => Arch::AArch64,
            Architecture::Riscv64(_) => Arch::Riscv64,
            Architecture::S390x => Arch::S390x,
            other => match pointer_width {
                Some(64) => Arch::Other64(other.to_string().into_boxed_str()),
                _ => Arch::Other32(other.to_string().into_boxed_str()),
            },
        }
    }
}

/// A compilation target: triple-derived data layout facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetInfo {
    triple: Triple,
    arch: Arch,
    endianness: Endianness,
    /// Pointer width in bits, read from the triple at parse time;
    /// `0` when the triple does not report one (never guessed).
    pointer_width: u16,
}

impl TargetInfo {
    /// Parses a target triple (e.g. `x86_64-unknown-linux-gnu`).
    ///
    /// Pointer width and endianness are read from the triple itself; no
    /// host or default assumptions are applied.
    ///
    /// # Errors
    ///
    /// [`TargetError::InvalidTriple`] if the string is not a valid triple.
    pub fn parse(triple: &str) -> Result<Self, TargetError> {
        let t: Triple = triple
            .parse()
            .map_err(|_| TargetError::InvalidTriple(triple.to_string()))?;
        let endianness = match t.endianness() {
            Ok(LexEndianness::Little) => Endianness::Little,
            Ok(LexEndianness::Big) => Endianness::Big,
            // `Triple::endianness` only errors for unrecognized targets;
            // those cannot produce a layout, so they are invalid here too.
            Err(()) => return Err(TargetError::InvalidTriple(triple.to_string())),
        };
        let pointer_width = match t.pointer_width() {
            Ok(w) => u16::from(w.bits()),
            Err(()) => 0,
        };
        let arch = Arch::from_lex(&t.architecture, Some(pointer_width));
        Ok(Self {
            triple: t,
            arch,
            endianness,
            pointer_width,
        })
    }

    /// The parsed triple.
    #[must_use]
    pub const fn triple(&self) -> &Triple {
        &self.triple
    }

    /// Normalized architecture family.
    #[must_use]
    pub const fn arch(&self) -> &Arch {
        &self.arch
    }

    /// Pointer width in bits, derived from the triple.
    ///
    /// Returns `0` when the triple itself reports no pointer width — the
    /// width is never guessed from the host or from architecture names.
    #[must_use]
    pub const fn pointer_width(&self) -> u16 {
        self.pointer_width
    }

    /// Byte order, derived from the triple.
    #[must_use]
    pub const fn endianness(&self) -> Endianness {
        self.endianness
    }

    /// The capabilities of this target's architecture (D10 table).
    #[must_use]
    pub fn capabilities(&self) -> Capabilities {
        Capabilities::for_arch(&self.arch)
    }
}

/// How `popcnt` reaches machine code on a target.
///
/// Variants record the M0-verified lowering reality
/// (`research/notes/backend-verification.md` §4.10); the enum exists so
/// `bytes`-class conformance tests can assert the observable sequence
/// class per target rather than a single universal instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PopcntLowering {
    /// A dedicated `POPCT`/`popcnt` instruction at baseline
    /// (none verified at M0; kept for future feature-gated x86-64 `+sse4.2`).
    NativeInstruction,
    /// A vector-register sequence (verified: aarch64 `fmov/cnt/addv/umov`).
    VectorSequence,
    /// A scalar SWAR sequence (verified: x86-64 baseline without `sse4.2`).
    SoftwareSequence,
    /// No verified lowering; must produce a T-class diagnostic if used.
    Unknown,
}

/// Per-architecture capability flags (D10: data, not `cfg`).
///
/// Every `true` field cites M0 verification or a corpus requirement;
/// anything unverified stays `false`/`Unknown` (whitelist principle).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Capabilities {
    /// Inline `asm{}` islands are supported (F11: x86-64 only — the asm
    /// language is x86-specific by design, `docs/01` F11/D6).
    pub asm_islands: bool,
    /// Flag-model builtins (`Carry`/`GetRFlags`) lower via flag-adjacent
    /// fusion islands (F24/D15; x86-64 only — no public Cranelift flag
    /// route exists on any target, M0-verified §4.9).
    pub flag_builtins: bool,
    /// Verified `popcnt` lowering class for this architecture.
    pub popcnt: PopcntLowering,
    /// Frame pointers are preserved in generated prologues (required by
    /// islands/EH; verified controllable via
    /// `preserve_frame_pointers`, M0-verified §4.4 — true for every
    /// architecture the verified backend supports).
    pub frame_pointers: bool,
}

impl Capabilities {
    /// Empty (all-false/Unknown) capabilities — the conservative default
    /// for any architecture not in the verified table.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            asm_islands: false,
            flag_builtins: false,
            popcnt: PopcntLowering::Unknown,
            frame_pointers: false,
        }
    }

    /// The capability-table row for `arch`.
    ///
    /// # Table (M0, 2026-12-12)
    ///
    /// | Arch | islands | flag builtins | popcnt | frame pointers |
    /// |------|---------|---------------|--------|----------------|
    /// | x86-64 | yes (F11/D6) | yes (D15) | SoftwareSequence (§4.10) | yes (§4.4) |
    /// | AArch64 | no (F11 arch separation) | no (§4.9) | VectorSequence (§4.10) | yes (§4.4) |
    /// | everything else | no | no | Unknown | no |
    ///
    /// Section references are to `research/notes/backend-verification.md`.
    #[must_use]
    pub const fn for_arch(arch: &Arch) -> Self {
        match arch {
            Arch::X86_64 => Self {
                asm_islands: true,
                flag_builtins: true,
                popcnt: PopcntLowering::SoftwareSequence,
                frame_pointers: true,
            },
            Arch::AArch64 => Self {
                asm_islands: false,
                flag_builtins: false,
                popcnt: PopcntLowering::VectorSequence,
                frame_pointers: true,
            },
            // Riscv64/S390x/Other*: backend support is unverified or out of
            // scope; conservative empty row (whitelist principle).
            _ => Self::none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_x86_64() {
        let t = TargetInfo::parse("x86_64-unknown-linux-gnu").unwrap();
        assert_eq!(t.arch(), &Arch::X86_64);
        assert_eq!(t.pointer_width(), 64);
        assert_eq!(t.endianness(), Endianness::Little);
    }

    #[test]
    fn parse_aarch64_darwin() {
        let t = TargetInfo::parse("aarch64-apple-darwin").unwrap();
        assert_eq!(t.arch(), &Arch::AArch64);
        assert_eq!(t.pointer_width(), 64);
        assert_eq!(t.endianness(), Endianness::Little);
    }

    #[test]
    fn parse_s390x_is_big_endian() {
        let t = TargetInfo::parse("s390x-unknown-linux-gnu").unwrap();
        assert_eq!(t.arch(), &Arch::S390x);
        assert_eq!(t.endianness(), Endianness::Big);
    }

    #[test]
    fn thirty_two_bit_represents_without_backend() {
        // The representation must not preclude 32-bit targets even though
        // Cranelift 0.138.1 does not implement them (M0-verified §4.11).
        let t = TargetInfo::parse("i686-unknown-linux-gnu").unwrap();
        assert_eq!(t.pointer_width(), 32);
        assert!(matches!(t.arch(), Arch::Other32(_)));
        assert_eq!(t.capabilities(), Capabilities::none());
    }

    #[test]
    fn invalid_triples_rejected() {
        assert!(matches!(
            TargetInfo::parse("not a triple"),
            Err(TargetError::InvalidTriple(_))
        ));
        assert!(TargetInfo::parse("").is_err());
    }

    #[test]
    fn capability_table_is_whitelist() {
        let x = TargetInfo::parse("x86_64-unknown-linux-gnu").unwrap();
        let c = x.capabilities();
        assert!(c.asm_islands && c.flag_builtins && c.frame_pointers);
        assert_eq!(c.popcnt, PopcntLowering::SoftwareSequence);

        let a = TargetInfo::parse("aarch64-unknown-linux-gnu").unwrap();
        let c = a.capabilities();
        assert!(!c.asm_islands && !c.flag_builtins);
        assert_eq!(c.popcnt, PopcntLowering::VectorSequence);

        let r = TargetInfo::parse("riscv64gc-unknown-linux-gnu").unwrap();
        assert_eq!(r.capabilities(), Capabilities::none());
    }

    #[test]
    fn no_host_or_cfg_assumptions_in_source() {
        // Guard the D10 principle at the source level: the non-test part of
        // this module must not branch on compile-time target facts. Comments
        // (which discuss the prohibition) and this test module itself are
        // excluded from the scan.
        let src = include_str!("target.rs");
        let body = src.split("#[cfg(test)]").next().unwrap_or(src);
        for (n, line) in body.lines().enumerate() {
            let t = line.trim_start();
            if t.starts_with("//") {
                continue;
            }
            for forbidden in [
                "cfg!(target_",
                "cfg(target_pointer_width",
                "cfg(target_endian",
            ] {
                assert!(
                    !t.contains(forbidden),
                    "line {}: source must not contain {forbidden:?}",
                    n + 1
                );
            }
        }
    }
}
