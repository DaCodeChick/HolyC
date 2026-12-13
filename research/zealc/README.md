# ZealC vs HolyC — Comparative Research Index

**Status:** complete research pass **plus audit & closure pass** (2026-12-12) —
no experimental verification (no compiler was executed; every expectation below
is Source-derived or Inferred and tagged as such). The audit re-verified the
cornerstone claims mechanically, corrected 12 items (incl. one fabricated
citation), closed U1/U4/U5/U6/U8/U9 and partially closed U3/U7/U10 — see
`AUDIT.md`.

**Date of pass:** research session of 2026-12-12 (host clock), covering
repository states current at that time.

## Authoritative reference repositories (read-only, unmodified)

| Repo | Revision | Content date | Tree state |
|---|---|---|---|
| `~/Documents/GitHub/TempleOS` | `c26482bb6ad3f80106d28504ec5db3c6a360732c` | V5.03 Nightly; `Doc/ChgLog.DD` ends 03/21/17 | clean (`git status --short` = 0) |
| `~/Documents/GitHub/ZealOS` | `15c29eb0c8d1b121ca15d1eca483342b0a2fbffe` | `src/Doc/ChangeLog.DD` last entry v2.03, 03/22/23 | clean (`git status --short` = 0) |

ZealOS HEAD is a merge commit dated 2026-12-08 (repository import clock); the last
*ChangeLog* entry is 03/22/23 (v2.03). The audit pass verified (U6 resolved) that
the only commit touching `src/Compiler/` after the ChangeLog horizon is
`d0fbd492` (2023-11-12), a cp437 encoding fix of one `BackLib.ZC` line — no
semantic compiler drift between the ChangeLog and HEAD.

## Relationship to the HolyC research

This directory **references, not duplicates**, the HolyC baseline:

- HolyC corpus: `../holyc/` (15 docs + 3 appendices + `AUDIT.md`).
- HolyC conformance specification: `../holyc/conformance/` (requirement IDs
  `HC-LEX-*`, `HC-TYP-*`, `HC-EXP-*`, `HC-STM-*`, `HC-FUN-*`, `HC-ERR-*`,
  `HC-ARC-*`, `HC-STR-*`; test cases T1–T23).

Where a HolyC fact is unchanged in ZealC, this research states the negative result
and points at the `HC-*` requirement instead of re-deriving it.

## Methodology

1. **Structural diffing.** Every compiler file pair (TempleOS `Compiler/*.HC` ↔
   ZealOS `src/Compiler/*.ZC`) was comment-stripped, whitespace-collapsed, run
   through a rename map (Prs*→Parse*, Que*→Queue*, MemCpy→MemCopy, *_cnt→*_count,
   CCmpCtrl→CCompCtrl, …), tokenized, and compared as unified opcode streams. Only
   `[insert]`/`[delete]` hunks were treated as candidate real changes; `replace`
   hunks were checked to be pure renames. (Tooling lived in `/tmp/norm2.py`, not
   preserved in either repo.)
2. **Table comparison.** `KEYWORD`/`ASM_KEYWORD`/`OPCODE` tables (`OpCodes.DD`),
   `TK_*`, `RT_*`, `IET_*`, `CCF_*`, `DOCT_*`, `PREC_*`, `binary_ops`,
   `internal_types_table`, `ST_ARG_TYPES`, `OPTf_*`, `PRTF_*`/`PRINTF_*`,
   `char_bmp_*` were compared as sorted sets and as name→value maps.
3. **Diagnostic catalogs.** All `LexExcept` message strings were extracted from
   both trees (82 unique messages each) and compared after abbreviation
   normalization.
4. **Provenance.** Every candidate difference was cross-checked against dated
   entries in `ZealOS/src/Doc/ChangeLog.DD` (1047 lines; newest-first) to assign
   an era (TempleOS / ZenithOS / ZealOS) — see `01-lineage-and-renames.md`.
5. **Caveats learned the hard way:** `grep -oE "TK_[A-Z_0-9]+"` matches inside
   longer symbols (`REGG_STK_TMP` contains `TK_TMP`); TempleOS files contain
   non-UTF8/CP437 bytes (use `LC_ALL=C`, `xxd`); trailing-whitespace and sort-order
   differences cause spurious diffs.

## Evidence standard

- **Verified** — reproducible mechanical comparison of both trees (diff/comm/
  hexdump), method stated inline. Nothing in this project is *experimentally*
  verified: no HolyC/CosmiC/ZealC compiler was run.
- **Source-derived** — read directly from cited source/doc lines.
- **Inferred** — reasoned from source facts, not directly demonstrated.
- **Unresolved** — insufficient or contradictory evidence (`07-unresolved.md`).
- Test-case expectations in `06-test-cases.md` are Source-derived or Inferred only;
  x86-64-dependent expectations carry ⚠.

## File index

| File | Content |
|---|---|
| `01-lineage-and-renames.md` | Fork provenance (TempleOS→ZenithOS/CosmiC→ZealOS/ZealC), era attribution, complete rename maps, verified structural 0-diff (negative results), identical-table proofs |
| `02-language-differences.md` | Genuine language/compiler-behavior differences (ZC-DIFF-01…16): pointer-star limit, lexer options, `PopCount`, diagnostics, `throw()` logging, plus the core-language invariance findings |
| `03-inline-asm-opcodes.md` | Integrated-assembler changes (ZC-INS-*): XMM/SSE support, 3-operand encoding, `CInst` widening, mnemonic renames, `BINFILE`→`BINLOAD`, SSE encoding quirks, CPU/OS prerequisites |
| `04-module-format-and-runtime.md` | AOT module format (`TOSB`→`ZXE`), file-extension/compression changes, kernel-API renames, `%o` format, `set_bits_table`/`BCnt` removal (ZC-MOD-*, ZC-RT-*) |
| `05-conformance-impact.md` | Requirement-by-requirement mapping of `HC-*` conformance requirements to ZealC status (UNCHANGED / CHANGED / CONDITIONAL / ZealC-only / removed), new `ZC-*` requirements |
| `06-test-cases.md` | Minimal comparative test cases TZ-01…TZ-22 with expected results for both languages, citations, evidence tags, ⚠ arch flags |
| `07-unresolved.md` | U1…U10 with post-audit status (RESOLVED / PARTIALLY RESOLVED / OPEN), resolving evidence, and next verification steps |
| `AUDIT.md` | Audit & closure pass report: method, verification results, 12 corrections (A-1…A-12), 10 additions (N-1…N-10), remaining uncertainties, HolyC-corpus changes, retractions |

## Top conclusions (detail + citations in the files above)

1. **The core language is semantically identical.** `ParseExp`, `ParseStatement`,
   `ParseVar`, `ParseLib`, all back ends (`BackA/B/C/FA/FB/Lib`), `OptPass5`,
   `OptPass6`, `CMisc`, `CHash`, `AsmLib`, `AsmResolve`, `LexLib`, `OptLib`,
   `Templates`, `StreamExePrint`, and the kernel module loader `KLoad` produce
   **zero** structural diff hunks after rename
   normalization (Verified by diff; `01` §4). The compiler control block
   `CCmpCtrl`↔`CCompCtrl` is field-for-field identical modulo renames (audit
   pass). No short-circuit `&&`/`||`/`^^`, no
   ternary, no `continue`, packed classes, postfix typecasting, `do..while;`,
   switch/sub-switch `start:`/`end:` syntax etc. all carry over unchanged
   (`HC-EXP-*`, `HC-STM-*`,
   `HC-FUN-*` remain in force for ZealC).
2. **Token/keyword tables are identical.** 44 `TK_*` (names *and* values), 48
   `KEYWORD` entries, 25 `ASM_KEYWORD` entries (sole delta: `BINFILE`→`BINLOAD`,
   id 88), `RT_*`, `PREC_*`, `binary_ops`, `internal_types_table`, `ST_ARG_TYPES`,
   whitespace char bitmaps — all identical (Verified by set/value comparison; `01` §5).
3. **One type-system limit changed:** `PTR_STARS_NUM` 4→3 (`TempleOS/Kernel/KernelA.HH`:775 ↔
   `ZealOS/src/Kernel/KernelA.HH`:949; ChangeLog 11/02/22). Four or more `*` in a
   declarator is an error in ZealC, was legal in HolyC (ZC-DIFF-01).
4. **One new lexer option is enforced:** `OPTf_DECIMAL_ONLY` (KernelA.HH:1728;
   ChangeLog 03/19/20, Zenith era) gates hex/binary literals at `Lex.ZC`:620.
   `OPTf_NO_FLOATS` (KernelA.HH:1730) is **declared but never referenced** — dead
   option (ZC-DIFF-03/04). `OPTf_*` values were also renumbered (internal ABI).
5. **One new compiler intrinsic:** `PopCount(I64)` → `IC_POPCNT` (0xB9) → `POPCNT`
   instruction (`KernelB.HH`:18; `CompilerA.HH`:237; `OptPass789A.ZC`:943–947;
   ChangeLog 02/19/20, Zenith 1.0 era), replacing `BCnt()`/`set_bits_table`
   (the ChangeLog's "BCount" misspells `BCnt`, `KernelC.HH`:9; both are removed
   from the ZealOS kernel; `rev_bits_table` survives). Trigger path fully traced
   (U1 resolved, Source-derived): `_intern` binding → template-gate exclusion
   (`ParseExp.ZC`:476) → direct `ICAdd` emission (`ParseExp.ZC`:644–645).
   No in-tree caller exists; no CPUID gating exists for SSE/POPCNT (U4
   resolved).
6. **The integrated assembler gained real XMM/SSE support** — opcode table
   325→572 entries, XMM8–XMM15 registers, 16-byte XMM operand sizing
   (`ParseAsmArg`), third-operand encoding, `size_arg_mask[16]`, documented
   XMM0–XMM7/RAX–RDI restriction for 0x66/F2/F3-prefixed SSE opcodes, and a
   `MOVSD_SSE` name-clash workaround (`03`; ChangeLog 10/07/21, 10/18/21).
   Four 16-bit mnemonics were renamed in the Zenith 1.0 era:
   `PUSHAW/POPAW/PUSHFW/POPFW` → `PUSHA/POPA/PUSHF/POPF` (OpCodes.DD;
   ChangeLog 02/19/20) — the only opcode *name* removals in the diff (Verified).
7. **AOT format renamed:** `CBinFile`/`'TOSB'`/`.BIN` → `CZXE`/`'ZXE'`/`.ZXE`
   (identical 32-byte layout); compression suffixes dropped everywhere
   (`.HC.Z`→`.ZC`, `.DD.Z`→`.DD`, `.PRJ.Z`→`.PRJ`, `.MAP.Z`→`.MAP`)
   (ChangeLog 01/28/22; `04`).
8. **Diagnostics:** the same 82 `LexExcept` error *conditions* exist in both
   trees (Verified 1:1 after abbreviation normalization); ZealC wording is
   expanded ("fun"→"function", "cnt"→"count", …) and two warnings gained
   file:line links (`#assert`, parentheses). `ICClassPut` no longer hangs on a
   malformed class pointer (`CExcept.HC`:117–126 → `CExcept.ZC`:136–158).
9. **`CH_SHIFT_SPACE` (0x1F) handling removed:** TempleOS rewrites 0x1F→space in
   every character the lexer returns (`Lex.HC`:255–256) and prints it raw in one
   escape path (`StrPrint.HC`:99); ZealOS has zero occurrences (Verified by grep).
   Observably affects raw 0x1F bytes inside string literals and escape rendering
   (ZC-DIFF-05).
10. **Provenance matters for attribution:** most renames (`Prs*`→`Parse*`,
    `HolyC`→`CosmiC`, `.HC`→`.CC`, `Que*`→`Queue*`, …) are **ZenithOS-era**
    (pre-07/01/21), documented in the cumulative rename list at
    `ChangeLog.DD`:600–648; `CosmiC`→`ZealC`, `.CC`→`.ZC`, `ZXE`, SSE, and the
    star-limit change are **ZealOS-era** (`01` §2–3). `POPCNT`, the push/pop
    mnemonic renames, `OPTf_DECIMAL_ONLY`, and XMM8–15 are Zenith-era too.
    The authoritative machine-readable rename map is
    `ZealOS/src/System/Utils/ConversionScript.ZC`.

## Caveats

- Both repositories are research snapshots. The audit pass resolved U6 (no
  semantic compiler commits after the ChangeLog horizon except a one-line
  cp437 encoding fix) and pinned the ZealOS-era fork/rename events to git
  commits (`2743cf6a`, `827f4d16`, `3a33e6ba`); the pre-2020-02-15 Zenith fork
  base remains undeterminable (U7 residual). Open items and their residuals are
  tabulated in `07-unresolved.md` and `AUDIT.md` §5.
- The `ZealC.DD`:3 framing claim ("Little to no functionality is removed…") is
  quoted and evaluated against the evidence in `01` §6 — several small removals
  do exist (mnemonics, `BINFILE`, `CH_SHIFT_SPACE` handling, `set_bits_table`,
  `BCnt`).
- Nothing here proposes implementation strategies; this is research only.
