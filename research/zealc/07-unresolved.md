# 07 — Unresolved Findings and Open Questions

Items where the evidence is insufficient, contradictory, or ends short of proof.
Each entry: what is known, what is missing, and the next verification step.
(Previously open items resolved during this pass are listed in §R for traceability.)

## U1 — `PopCount()` end-to-end trigger path  [Inferred]

**Known:** the `_intern` declaration binds `PopCount` to `IC_POPCNT`
(`ZealOS/src/Kernel/KernelB.HH`:18); `PRS0__INTERN` sets the hash entry's
`exe_addr` to the IC code (`ParseStatement.ZC`:273–278); the back ends emit
`POPCNT` for `IC_POPCNT` (`OptPass789A.ZC`:943–947); constant folding exists
(`OptPass012.ZC`:1165–1175). There is **no** parser-specific `PopCount` handling
(Verified: zero references in `ParseExp.ZC`/`ParseLib.ZC`).
**Missing:** a direct trace of the call-site codegen proving that a source call
`PopCount(x)` compiles to `ICAdd(IC_POPCNT)` rather than a normal call — the
`_intern` mechanism is standard HolyC (documented in `../holyc/`), but the
call-site emission for internal functions was not re-read line-by-line this pass.
**Next step:** read the call-expression path in `ParseExp.ZC` (function-call
handling for `Ff_INTERNAL` symbols) and the corresponding `BackA/BackB` IC-call
emission; or execute the compiler on a one-line test (TZ-02).

## U2 — Redundant REX byte in `IC_POPCNT` emission  [Inferred]

**Known:** emission is `ICU16(tmpi, 0xF348); ICU32(tmpi, 0xC0B80F48);`
(`OptPass789A.ZC`:945–946, comment "POPCNT U64 RAX, U64 RAX"); `ICU16/ICU32`
store little-endian natively (`BackLib.ZC`:35–50, identical in both trees).
Decoding: bytes `48 F3` + `48 0F B8 C0` = `REX.W F3 REX.W POPCNT RAX,RAX` —
functionally POPCNT with F3 prefix and REX.W, but with a redundant leading REX.W
and non-canonical prefix order (canonical: `F3 48 0F B8 C0`). Compare the
adjacent `IC_BSR` case (`OptPass789A.ZC`:936–941) which uses a single clean
`ICU32(0xC0BD0F48)`.
**Missing:** hardware confirmation that the redundant prefix decodes identically
on all target CPUs (it should — prefixes are cumulative and the last REX before
the opcode is effective — but this is architectural reasoning, not measurement).
**Next step:** disassemble/execute on real hardware, or check whether the
ZealOS assembler's own UAsm output for `POPCNT` uses the canonical form (a
mismatch would confirm the quirk).

## U3 — SSE un-assembler "Current bugs" at HEAD  [Unresolved]

**Known:** ChangeLog.DD:187 (10/07/21) documents, as of integration time:
(a) un-assembling SSE instructions using non-128-bit vars incorrectly reports
U128; (b) `MOVHLPS`/`MOVLHPS` 2nd operand *defined* as `XMM128` to hack ModrM
order (should be XMM XMM); (c) `MOVSD` name clash → `MOVSD_SSE`
(`OpCodes.DD`:280 — still present at HEAD, so (c) stands). The ChangeLog's last
entry is 03/22/23 but HEAD is a later merge (`01` §1).
**Missing:** whether (a)/(b) were fixed in commits after 10/07/21 without
ChangeLog entries. The `UAsm.ZC` diff shows `sse_check_jump` and 128-bit
reporting paths were touched, but no before/after behavioral test exists here.
**Next step:** targeted read of `UAsm.ZC` MOVHLPS/MOVLHPS operand-type
definitions and the U128 reporting path against the ChangeLog description; or
run the un-assembler on encoded SSE instructions (needs a working compiler).

## U4 — Runtime prerequisites for SSE/POPCNT execution  [Inferred]

**Known:** ZealOS sets `CR4.OSFXSR` (+ `CR0.EM/MP/NE`, `FNINIT`) at boot
(`KStart64.ZC`:4–15); TempleOS sets neither (`KStart64.HC`:43–46). No CPUID
feature check or runtime dispatch for SSE/POPCNT was found in either kernel
(Verified by absence-grep in boot/init paths; not an exhaustive proof).
**Missing:** (i) confirmation that no CPUID gating exists anywhere; (ii) whether
`POPCNT` (SSE4.2-era) executes correctly on CPUs with only FXSAVE/XRSTOR
enabled — OSFXSR governs SSE state saving, not the POPCNT instruction itself;
(iii) what happens on a ZealOS system booted on pre-SSE4.2 hardware.
**Next step:** grep ZealOS for CPUID usage around kernel init; consult x86
documentation for POPCNT #UD conditions when OSFXSR is set but the CPU lacks
POPCNT.

## U5 — HolyC behavior for unimplemented format characters  [Unresolved by design]

**Known:** neither tree's format switch has a `default:` label
(`StrPrint.HC`:323+, `StrPrint.ZC`:389+; Verified by grep), so HolyC `%o` (and
any unknown code) matches no case.
**Missing:** the source does not define the output; the compiled behavior of a
case-less HolyC `switch` fall-through in this position was not traced through
the back end.
**Next step:** trace `switch` compilation without a matching case/default in
`PrsSwitch`/`BackB` (jump-table bounds behavior), or execute. Until then, TZ-09
must not assert HolyC output for `%o`.

## U6 — ChangeLog lag vs ZealOS HEAD  [Unresolved]

**Known:** all era attributions in `01` §2 rest on ChangeLog entries; the last
entry is 03/22/23 (v2.03) while HEAD is a later merge commit (2026-12-08 repo
clock). Any compiler change committed after 03/22/23 has no ChangeLog provenance.
**Missing:** a commit-range audit of `src/Compiler/` after the last ChangeLog
entry. (The *difference findings* in this research are against HEAD itself, so
they are current; only the *era attribution* and *intent* could be stale.)
**Next step:** `git log --since=2023-03-22 -- src/Compiler/ src/Kernel/KernelA.HH`
in ZealOS and review compiler-touching commits.

## U7 — Exact ZenithOS fork base  [Unresolved]

**Known:** lineage per ChangeLog.DD (:651 separator, :340 fork entry, :575
Zenith 1.0); TempleOS repo content horizon is V5.03 Nightly / ChgLog ends
03/21/17 with "changes after 4/30/17 not documented".
**Missing:** the ZenithOS repository is not available here, so the precise
TempleOS revision ZenithOS forked from — and therefore which differences predate
vs. follow the fork — cannot be pinned beyond ChangeLog self-attribution.
**Next step:** obtain a ZenithOS tree (if publicly archived) and diff against
both references; until then, era labels in `01` §2 are ChangeLog-attributed, not
commit-proven.

## U8 — 0xA9 separator glyph  [Cosmetic, Unresolved]

**Known:** ZealC `throw()` logging separates fields with byte 0xA9
(`KExcept.ZC`:99, Verified by hexdump); HolyC uses ASCII ':'.
**Missing:** which glyph 0xA9 denotes in the TempleOS/ZealOS character set was
not cross-referenced (CP437-family tables suggest Θ, but neither tree's char
mapping was checked this pass).
**Next step:** check the ZealOS character-set table (`Kernel/CharSet*` or font
defines) for 0xA9. No conformance impact beyond exact log-text matching.

## U9 — `BCount()` provenance  [Unresolved]

**Known:** ChangeLog.DD:573 (02/19/20) says `PopCount()` was added "to replace
BCount() and the set_bits_table". `BCount` appears nowhere in the TempleOS repo
(Verified by whole-tree grep); `set_bits_table` does exist there
(`KernelC.HH`:10, `KEnd.HC`:29,33) and is removed in ZealOS.
**Missing:** where `BCount` lived (older TempleOS? Zenith-only code? Adam?).
**Next step:** search historical archives; no impact on the ZealC-side findings
(removal of `set_bits_table` + addition of `PopCount` stands on its own).

## U10 — XMM8–15 acceptance per SSE opcode  [Inferred, partial]

**Known:** the general restriction is documented (0x66/F2/F3-prefixed SSE
opcodes limited to XMM0–7/RAX–RDI; ChangeLog.DD:177; guard at `Asm.ZC`:1024–
1028). Non-prefixed SSE opcodes presumably accept XMM8–15 via REX.R/R0–R7
encoding paths also touched in `Asm.ZC`.
**Missing:** an enumerated per-opcode-class matrix (which of the ~247 added
opcodes accept XMM8–15 in each operand position).
**Next step:** systematic read of `Asm.ZC` REX/R8–R15 selection vs opcode
prefix classes, or empirical assembly tests (TZ-08 extended).

## R — Items resolved during this pass (previously open)

- **`IC_POPCNT` parser emission** — narrowed from "no trigger path found" to
  "standard `_intern` binding; mechanism unchanged; end-to-end claim Inferred"
  (U1 above records the residual gap).
- **`ST_FALSE_TRUE` mystery** — resolved: define list loaded at
  `ZealOS/src/Kernel/KDefine.ZC`:117–119 (`"False\0True"`), consumed by the new
  `%o` case (`StrPrint.ZC`:445).
- **`%b` / `%h?n`-style format additions** — resolved as documentation-only:
  `%b` exists in both trees (`StrPrint.HC`:841 ↔ `StrPrint.ZC`:1052); the
  normalized `StrPrint` diff is a single insertion (`case 'o'`) with zero
  deletions (Verified), so aux-number formatting code is unchanged.
- **`Asm.ZC` `asm_undef_hash` hunk** — resolved as rename + restructure
  (`glbl_asm_undef_hash`→`global_asm_undef_hash`; NULL-ing hoisted out of the
  if/else): semantically identical (`Asm.HC` ↔ `Asm.ZC` bodies compared).
- **`switch` default keyword** — re-confirmed `default` (id 24) in both
  `OpCodes.DD`; `KW_DFT`→`KW_DEFAULT` is macro-internal only (ZC-DIFF-07).
- **HolyC doc-vs-source discrepancies** carried over from `../holyc/AUDIT.md`
  (sizeof levels, `#define` lexical nature, `lock{}`, try/catch noreg, `#exe`
  hash reset, short-circuit booleans) remain valid for ZealC because the
  corresponding parser/lexer paths are 0-diff (`01` §4).
