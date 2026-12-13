# 07 — Unresolved Findings and Open Questions

Items where the evidence is insufficient, contradictory, or ends short of proof.
Each entry: what is known, what is missing, and the next verification step.
Items resolved during the **audit & closure pass** (2026-12-12) are marked
**RESOLVED** or **PARTIALLY RESOLVED** with the resolving evidence; items
resolved during the original pass are listed in §R for traceability.

Status summary after the audit pass:

| Item | Status | Resolving evidence (detail below) |
|---|---|---|
| U1 `PopCount` trigger path | **RESOLVED** (Source-derived) | full `_intern` call-site trace: `ParseStatement.ZC`:273–278 → `ParseExp.ZC`:644–645; template-range gate `ParseExp.ZC`:476 excludes `IC_POPCNT` 0xB9 |
| U2 redundant REX in `POPCNT` emission | **OPEN** (Inferred) | unchanged; needs hardware/disassembly |
| U3 SSE un-assembler bugs at HEAD | **PARTIALLY RESOLVED** | (b) `MOVHLPS`/`MOVLHPS` `XMM128` kludge **still present at HEAD** (`OpCodes.DD`:315–316, now with inline `// 2nd arg kludge` comment); (a) U128 misreport still unverified (needs execution) |
| U4 CPUID gating for SSE/POPCNT | **RESOLVED** (Source-derived) | no gating exists: `CPUId` wrapper (`KernelB.HH`:215; `_CPUID::` `KUtils.ZC`:409–425) has exactly two kernel callers — `KMain.ZC`:6 (leaf 1 → cache-line width only) and `MultiProc.ZC`:235–236 (X2APIC check only); `FXSAVE` executes unconditionally |
| U5 case-less `switch` fall-through | **RESOLVED** (Source-derived) | unmatched/no-default target is the label emitted **after the whole switch** (`PrsStmt.HC`:764–765; jump table pre-filled with it, :773; `ICSwitch` JAE/table, `BackC.HC`:649–667); HolyC `%o` silently discards the conversion |
| U6 ChangeLog lag vs HEAD | **RESOLVED** | only commit touching `src/Compiler/` after the last ChangeLog entry (03/22/23) is `d0fbd492` (2023-11-12) "Fix git cp437 encoding errors" — one line of `BackLib.ZC` (a `π` character constant in a log2 helper); no semantic compiler change |
| U7 ZenithOS fork base | **PARTIALLY RESOLVED** | ZealOS git history contains the fork and rename commits (`2743cf6a` 2021-07-01 "Fork ZenithOS --> ZealOS."; `827f4d16`/`3a33e6ba` 2021-12-11 "Rename CosmiC to ZealC…"); but git history starts 2020-02-15 (`f10de825` "First commit. Unzipped all files.", Zenith 1.0 era), so the pre-1.0 TempleOS→ZenithOS base is **not recoverable from git** |
| U8 0xA9 separator glyph | **RESOLVED** (byte-level) | separator is the raw CP437 byte 0xA9 with `20 a9 20` spacing (hexdump `KExcept.ZC`:99); CP437 maps 0xA9 to `⌐` (verified via Python `cp437` codec); the earlier "Θ" guess was wrong; glyph rendering is DocC/font-level and has no conformance impact beyond exact log-text matching. No ChangeLog entry documenting the separator exists (an earlier session note citing "ChangeLog:587" was incorrect and is retracted) |
| U9 `BCount()` provenance | **RESOLVED** | the ChangeLog's "BCount" is a misspelling of **`BCnt`**, which does exist in TempleOS (`KernelC.HH`:9 `public extern I64 BCnt(I64 d);` under `#help_index "Bit"`, with `rev_bits_table`/`set_bits_table` at :10; init `KEnd.HC`:28–33; defined `KGlbls.HC`:12–13; user `Display.HC`:78). Removed in ZealOS along with `set_bits_table`; `rev_bits_table` survives (`KernelC.HH`:13; `KGlobals.ZC`:13; `KMain.ZC`:31–36) |
| U10 XMM8–15 acceptance per opcode | **PARTIALLY RESOLVED** | encoder mechanism found: REX bits are set from register numbers (`reg & 15 > 7` → REX.R/REX.X, `Asm.ZC`:618–620, 651–654, 672–675; REX.B for RM64/M64/R64 at :631) with **no hard 0–7 clamp**; `size_arg_mask[16]` (`AsmInit.ZC`:77; used `Asm.ZC`:268) supplies the XMM-class mask. The per-opcode matrix and field-level REX-bit correctness remain unverified (needs execution or an exhaustive encoder trace) |

## U1 — `PopCount()` end-to-end trigger path  [RESOLVED — Source-derived]

**Resolved by the audit pass.** The complete call-site chain, all line-cited:

1. Declaration: `public _intern IC_POPCNT I64 PopCount(I64 bit_field_val);`
   (`ZealOS/src/Kernel/KernelB.HH`:18).
2. `_intern` binding: the `PRS0__INTERN` case (`ParseStatement.ZC`:273–278)
   sets the hash entry's `exe_addr` to the IC code (`IC_POPCNT` = 0xB9,
   `CompilerA.HH`:237), sets `Ff_INTERNAL`, and clears `Cf_EXTERN`.
3. Template gate: `ParseExp.ZC`:476 admits a symbol into the math-template
   call path only when `IC_SQR <= exe_addr <= IC_ATAN`. The IC codes run
   `IC_SQR_I64` 0xB0 … `IC_ATAN` 0xB8 (`CompilerA.HH`), and `IC_POPCNT` is
   **appended after** `IC_ATAN` (the `intermediate_code_table` entry
   `{IS_1_ARG, 1, IST_NULL, FALSE, TRUE, 0, 0, 0, "POPCNT"}` is last,
   `CInit.ZC`:212, table sized `IC_ICS_NUM`, `CInit.ZC`:26) — so `PopCount`
   does **not** take the template path.
4. Call-site emission: for `Ff_INTERNAL` symbols `ParseExp.ZC`:644–645 emits
   `ICAdd(cc, tmpf->exe_addr, 0, tmpf->return_class)` — i.e. a direct
   `IC_POPCNT` IC, not a call.
5. Code generation: `OptPass789A.ZC`:943–947 emits the POPCNT bytes;
   constant folding at `OptPass012.ZC`:1165–1176.

There is no parser-specific `PopCount` handling (Verified: zero references in
`ParseExp.ZC`/`ParseLib.ZC` beyond the generic mechanism). The chain is
Source-derived end to end; still **not experimentally verified** (TZ-02).

## U2 — Redundant REX byte in `IC_POPCNT` emission  [OPEN — Inferred]

**Known:** emission is `ICU16(tmpi, 0xF348); ICU32(tmpi, 0xC0B80F48);`
(`OptPass789A.ZC`:945–946, comment "POPCNT U64 RAX, U64 RAX"); `ICU16/ICU32`
store little-endian natively (`BackLib.ZC`:35–50, identical in both trees).
Decoding: bytes `48 F3` + `48 0F B8 C0` = `REX.W F3 REX.W POPCNT RAX,RAX` —
functionally POPCNT with F3 prefix and REX.W, but with a redundant leading
REX.W and non-canonical prefix order (canonical: `F3 48 0F B8 C0`). Compare the
adjacent `IC_BSR` case (`OptPass789A.ZC`:936–941) which uses a single clean
`ICU32(0xC0BD0F48)`.

**Missing (unchanged):** hardware confirmation of how the leading `48` decodes
(the effective REX is the one immediately preceding the opcode; whether the
stray leading REX.W is ignored or faults is architectural reasoning, not
measurement). Note also that no in-tree ZealOS code calls `PopCount` (Verified:
whole-`src` grep finds only the declaration `KernelB.HH`:18 and the folder
`OptPass012.ZC`), so the quirk affects only out-of-tree/user code.

**Next step:** disassemble/execute on real hardware, or check whether the
ZealOS assembler's own UAsm output for `POPCNT` uses the canonical form.

## U3 — SSE un-assembler "Current bugs" at HEAD  [PARTIALLY RESOLVED]

**Known:** ChangeLog.DD:187 (10/07/21) documents, as of integration time:
(a) un-assembling SSE instructions using non-128-bit vars incorrectly reports
U128; (b) `MOVHLPS`/`MOVLHPS` 2nd operand *defined* as `XMM128` to hack ModrM
order (should be XMM XMM); (c) `MOVSD` name clash → `MOVSD_SSE`.

**Resolved by the audit pass:** (b) **still stands at HEAD** —
`OPCODE MOVLHPS 0x0F 0x16,/R XMM XMM128; // 2nd arg kludge` and
`OPCODE MOVHLPS 0x0F 0x12,/R XMM XMM128; // 2nd arg kludge`
(`ZealOS/src/Compiler/OpCodes.DD`:315–316; Verified by grep — the kludge was
never fixed, only annotated inline). (c) stands as already recorded
(`OpCodes.DD`:280 `MOVSD_SSE`).

**Missing (unchanged):** whether (a) was fixed — the `UAsm.ZC` diff shows
`sse_check_jump` and 128-bit reporting paths were touched, but no
before/after behavioral test exists; U6's resolution (no semantic compiler
commits after the ChangeLog horizon except an encoding fix) makes it unlikely
that (a) was fixed *silently* after 10/07/21, but the ChangeLog entry itself
predates the last ChangeLog revision, so the bug may already have been fixed
*before* 03/22/23 without an entry.

**Next step:** run the un-assembler on encoded SSE instructions (needs a
working compiler).

## U4 — Runtime prerequisites for SSE/POPCNT execution  [RESOLVED — Source-derived]

**Resolved by the audit pass — there is no CPUID gating anywhere in the ZealOS
kernel:**

- A CPUID wrapper exists: `public _extern _CPUID U0 CPUId(U32 rax,
  CRAXRBXRCXRDX *res);` (`KernelB.HH`:215), asm body `_CPUID::`
  (`KUtils.ZC`:409–425, stores EAX/EBX/ECX/EDX to the result struct).
- Its **only** kernel callers are `KMain.ZC`:6 (`CPUId(0x1, &regs);
  sys_cache_line_width = regs.rbx.u8[1] * 8;` — cache-line geometry, not a
  feature gate) and `MultiProc.ZC`:235–236 (`CPUId(1, &regs); if
  (!(regs.rcx & CPUID_1_ECX_X2APIC))` — X2APIC check only,
  `KernelA.HH`:642).
- The `ST_CPUID_1_EDX_FLAGS`/`ST_CPUID_1_ECX_FLAGS` define lists
  (`KDefine.ZC`:505, 540) are name tables for diagnostics, not gates.
- `FXSAVE` executes **unconditionally** at boot (`KStart64.ZC`:17, after
  `CR4f_OSFXSR` is set, `KernelA.HH`:360/364) and on every context switch
  (`Sched.ZC`:92). No `POPCNT` feature check exists; `IC_POPCNT` emission is
  unconditional in the compiler.
- No in-tree kernel code calls `PopCount` (see U2), so a POPCNT-less CPU only
  faults when user/library code calls the builtin.

**Consequence (Inferred, ⚠):** ZealOS requires FXSAVE-capable hardware to boot
at all (any x86-64-era CPU qualifies); `PopCount` requires SSE4.2/POPCNT-class
hardware; on CPUs lacking it the first execution raises #UD. TempleOS has
neither the boot enablement nor the intrinsic.

## U5 — HolyC behavior for unimplemented format characters  [RESOLVED — Source-derived]

**Resolved by the audit pass — the behavior is well-defined: the conversion is
silently discarded.** Full trace:

1. `PrsSwitch` builds **one** jump table for the whole `switch` (global `lo`/`hi`
   across all case groups), pre-fills every slot with the default label
   (`MemSetI64(jmp_table,lb_dft,range)`, `PrsStmt.HC`:773), and on
   `if (!dft_found)` emits `lb_dft` **after the entire switch body**
   (`PrsStmt.HC`:764–765). Duplicate cases are rejected against the pre-fill
   (`:777–784` "Duplicate case at ").
2. `ICSwitch` (`BackC.HC`:602–758; 0-diff ↔ `BackC.ZC`:696+) emits, for the
   bounded form, `CMP value,hi; JAE lb_dft` (rel8 `0x73` or rel32 `0F 83`,
   :649–667) and a computed jump through the table — empty slots therefore
   transfer control to `lb_dft` exactly like out-of-range values.
3. In `StrPrintJoin` the conversion switch has no `default:` (Verified by grep
   in both trees), so for any character matching no case — HolyC `%o` included
   — control resumes immediately after the switch, inside the format loop; the
   outer loop's literal path (`SPutChar(_dst,ch,_buf)`, `StrPrint.HC`:870–871)
   then handles subsequent characters. The conversion character is consumed
   (`switch (*fmt++)`, :323) but **no output is produced for it, no argument is
   consumed, and no error/throw occurs**.
4. Therefore HolyC `"%o %o\n", 1, 0;` prints `" \n"` (the literal space between
   the two conversions plus the newline). The flag-peek switch
   (`switch (*fmt)`, :272, `default: goto sp_arg;` :317–318) does not consume
   the conversion character before `sp_arg`.

ZealC differs only by the new `case 'o'` (`StrPrint.ZC`:442–446 →
`True`/`False`). Test case TZ-09 updated accordingly. Still Source-derived, not
executed.

## U6 — ChangeLog lag vs ZealOS HEAD  [RESOLVED]

**Resolved by the audit pass.** `git log --since=2023-03-23 -- src/Compiler/`
returns exactly one commit: `d0fbd492` (2023-11-12) "Fix git cp437 encoding
errors" (112 files, 1886/1886 symmetric line changes); within `src/Compiler/`
it touches **only** `BackLib.ZC`, one line: a `π` character constant in a
log2-helper comparison (`-else if (d == ?)` → `+else if (d == π)` — the minus
side is the mojibake git stored). No semantic compiler change exists between
the last ChangeLog entry (03/22/23, v2.03) and HEAD. Era attributions in `01`
§2 therefore carry to HEAD without staleness risk for the compiler.

## U7 — Exact ZenithOS fork base  [PARTIALLY RESOLVED]

**Resolved portion — commit-level provenance for the ZealOS era exists in git:**

- `2743cf6a` (Thu Jul 1 19:53:42 2021 -0400) "Fork ZenithOS --> ZealOS." —
  matches ChangeLog.DD:340 (07/01/21 19:04:09) to the minute-scale.
- `827f4d16` (Sat Dec 11 04:58:01 2021 -0500) "Rename CosmiC to ZealC. Rename
  `IC_HOLYC_TYPECAST` to `IC_POSTFIX_TYPECAST`. Add some compiler
  documentation." and `3a33e6ba` (Sat Dec 11 06:21:22 2021) "Rename CosmiC to
  ZealC. Rename all .CC files to .ZC extension." — match ChangeLog.DD:126–128.
- The ChangeLog's ZenithLog→SysLog rename entry (:351) sits in the same
  fork-era rename list.
- TempleOS repo: 49 commits, oldest `f86e696` "LTCD_060719.ISO" (2006) — an
  ISO-import history; HEAD `c26482b` (2020-02-24).

**Unresolved remainder:** ZealOS git history begins `f10de825` (2020-02-15)
"First commit. Unzipped all files." — the Zenith 1.0 era (release 02/19/20,
ChangeLog.DD:575). Pre-1.0 Zenith history, and therefore the precise TempleOS
revision ZenithOS forked from, is **not recoverable from the available
repositories**. Era labels before 2020-02-15 remain ChangeLog-attributed.

**Next step:** obtain a ZenithOS tree (if publicly archived) and diff against
both references.

## U8 — 0xA9 separator glyph  [RESOLVED — byte-level]

**Resolved by the audit pass.** The separator is the raw byte **0xA9** with
space padding: hexdump of `KExcept.ZC`:99 shows `…Except 20 a9 20 %c 20 a9 20
%p…` (`20 a9 20` = space, 0xA9, space) (Verified by hexdump). CP437 maps
0xA9 to `⌐` (checked with the Python `cp437` codec — the earlier "Θ" guess in
this file was **wrong**; Θ is not 0xA9 in CP437). No tree-specific character
table referencing 0xA9 was found in `ZealOS/src/Kernel/`, so glyph rendering
is DocC/font-level and irrelevant to compiler conformance; the only
conformance-relevant fact is the exact log-text bytes.

**Retraction:** an earlier session note attributed documentation of the 0xA9
separator and a DocC "Pi" glyph to ChangeLog:587. No such entry exists
(Verified: `grep -n "0xA9\|separator\|SysLog\|Pi glyph"` over
`ChangeLog.DD` finds only the ZenithLog→SysLog rename at :351). The 0xA9
separator is purely Source-derived from the format string.

## U9 — `BCount()` provenance  [RESOLVED]

**Resolved by the audit pass.** The ChangeLog.DD:573 entry's "BCount" is a
misspelling of **`BCnt`**, which exists in the TempleOS snapshot:
`public extern I64 BCnt(I64 d);` (`TempleOS/Kernel/KernelC.HH`:9, under
`#help_index "Bit"`), with `rev_bits_table`/`set_bits_table` declared on :10,
defined in `KGlbls.HC`:12–13, initialized in `KEnd.HC`:28–33, and used e.g. in
`Display.HC`:78. (The earlier "whole-tree grep" in this item searched for the
misspelling "BCount" and correctly found nothing — the misspelling, not the
function, is absent.) ZealOS removes `BCnt()` and `set_bits_table` and keeps
`rev_bits_table` (`KernelC.HH`:13; `KGlobals.ZC`:13; init `KMain.ZC`:31–36),
replacing the bit-counting role with the `PopCount` intrinsic (ZC-DIFF-06).
`ZC-RT-01` and `05` §10 corrected accordingly.

## U10 — XMM8–15 acceptance per SSE opcode  [PARTIALLY RESOLVED]

**Resolved portion — the encoder mechanism (Source-derived):**

- REX bits are derived from register **numbers**, with no hard 0–7 clamp:
  `if (tmpa1->reg1 & 15 > 7) cur.REX |= 1;` (REX.R) on the reg-field path
  (`Asm.ZC`:618–620) and on the rm/SIB paths (:651–654, :672–675, the latter
  REX.X for the SIB index); `if (arg1 == ARGT_R64 || arg1 == ARGT_RM64 ||
  arg1 == ARGT_M64) cur.REX |= 8;` (REX.B) at :631; `cur.has_REX` forced for
  register ids ≥ 20 (:621–622 region).
- `cmp.size_arg_mask[16] = 0xF8000000000000` (`AsmInit.ZC`:77) — bits 51–55,
  the `ARGT_XMM`…`ARGT_XMM0` class mask — is consumed at `Asm.ZC`:268
  (`res = cmp.size_arg_mask[arg->size];`) to decide 16-byte XMM-class sizing.
- Acceptance is therefore opcode-table-driven: any opcode defining an `XMM`
  operand accepts XMM0–XMM15 (REX added as needed), except the documented
  0x66/F2/F3 restriction enforced by the SSE kludge guard (`Asm.ZC`:1024–1028;
  ChangeLog.DD:177; ZC-INS-04 / ZC-ASM-04).

**Missing (unchanged):** the enumerated per-opcode-class matrix (~247 added
opcodes × operand positions), and field-level confirmation that every REX bit
assignment in the rm/memory paths is correct (the `ModrM`/REX interaction at
`Asm.ZC`:640–680 was not fully reverse-engineered; a wrong REX.R-vs-REX.B
assignment would only manifest at assembly time).

**Next step:** empirical assembly tests (TZ-08 extended to XMM8–15 across
opcode classes), or a full read of the `AsmMakeArg`/REX encoder.

## R — Items resolved during the original pass (previously open)

- **`IC_POPCNT` parser emission** — narrowed from "no trigger path found" to
  "standard `_intern` binding; mechanism unchanged; end-to-end claim Inferred"
  (the residual gap was closed by U1's resolution in the audit pass).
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

## R2 — Items closed by the audit pass without a U-number

- **`CMain` default-extension hunks** — an intermediate session note read the
  two `CMain` diff hunks as `"PRJ"→"Z"`/`"MAP"→"Z"`; direct source inspection
  shows the tokenizer mis-aligned them. Actual: `ExtDft(filename,"PRJ.Z")` →
  `ExtDefault(filename,"PRJ")` (`CMain.HC`:431 ↔ `CMain.ZC`:505) and
  `"MAP.Z"` → `"MAP"` (:434 ↔ :508) — exactly as `04` ZC-MOD-02 already
  recorded. No corpus change needed.
- **`PutExcept` format** — both trees print **six** `%P` over
  `Fs->except_callers[0..5]`-style arguments (Verified: `grep -o "%P" | wc -l`
  = 6 in `KExcept.HC` and `KExcept.ZC`); an intermediate session note claiming
  "8 `%P`" in ZealOS was wrong and is retracted. The `throw()` log delta is
  function name + separator only (ZC-DIFF-12, corrected).
- **`CCmpCtrl`/`CCompCtrl` struct** — verified field-for-field identical
  modulo renames (`lock_cnt`→`lock_count`, `CAbsCntsI64`→`CAbsCountsI64`,
  `CMemberLst`→`CMemberList`, `error_cnt`/`warning_cnt`→`error_count`/
  `warning_count`, `CPrsStk`→`CParseStack`, `pmt_line`→`prompt_line`); no
  field added, removed, or re-typed (token-level struct diff,
  `KernelA.HH`:2179 ↔ `KernelA.HH`:2351).
- **`OptPass5` / `OptPass6` / `KLoad`** — added to the verified 0-diff set
  (`01` §4): previously never diffed; now Verified zero `[insert]`/`[delete]`
  hunks. The module loader (`KLoad.HC` ↔ `KLoad.ZC`) is 0-diff, reinforcing
  ZC-MOD-01 (only the signature constant/check text differs, via the renamed
  macros).
- **`KernelA.HH` 87-hunk accounting** — every hunk is OS/kernel-API level
  (ACPI/PCI/ATA/ISO9660/mouse/keyboard/block-device/VGA/framebuffer structs
  and defines, compression-flag removals, `OS_OTHER`/`VM_*` abstraction
  removal) or already catalogued (`CInst`/`CAsmArg` third-operand fields,
  `CR0f_*`/`CR4f_*` named bit defines, `CZXE`, `.Z` removals,
  `CH_SHIFT_SPACE` removal, `PRTF_*`→`PRINTF_*`, renames) or cosmetic
  (backslash line-continuation rewraps, string-split artifacts). No additional
  language-level change was found in the header.
- **`#define NONE 0`** added in ZealOS (`KernelA.HH`:24, "for use in default
  arguments") — trivial OS-level define; noted for completeness.
- **`CH_SHIFT_ESC` (0x1C) survives** in ZealOS (`KernelA.HH`:4275) — only
  `CH_SHIFT_SPACE` (0x1F) was removed (ZC-DIFF-05 refinement).
- **`IsDotZ()`/`ToggleZorNotZ()`** were **removed** in ZealOS
  (ChangeLog.DD:510; they exist in TempleOS at `KernelC.HH`:308) — an earlier
  session note listing them as ZealOS "additions" was backwards; their removal
  corroborates ZC-MOD-02 (`.Z` compression concept gone).
