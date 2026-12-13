# ZealC Research Audit & Closure Pass — AUDIT.md

**Date:** 2026-12-12 (host clock). **Scope:** independent audit of the ZealC
comparative corpus (`01`–`07`, `README.md`) against the authoritative
read-only references `~/Documents/GitHub/TempleOS` @ `c26482bb…` and
`~/Documents/GitHub/ZealOS` @ `15c29eb0…`, plus closure of `07-unresolved.md`
U1–U10 and correction/expansion of both corpora. **No compiler was executed;
nothing in this pass is experimentally verified.** Both reference trees remain
clean (`git status --short` = 0, re-verified at the end of the pass).

Companion: `../holyc/AUDIT.md` (original HolyC corpus audit). HolyC-side
changes made by *this* pass are listed in §6.

## 1. Method

1. **Mechanical re-verification of cornerstone claims.** The normalized differ
   (`/tmp/norm2.py`: comment strip, whitespace collapse, rename map, token
   stream, unified opcodes; only `[insert]`/`[delete]` hunks counted) was
   re-run over every compiler file pair. Results below (§2).
2. **Hunk-level accounting** of every non-zero file: `CInit` (181),
   `KernelA.HH` (87), `UAsm` (45), `KernelC.HH` (34), `Asm` (30), `KExcept`
   (14), `AsmInit` (7), `Lex` (7), `KernelB.HH` (7), `CExcept` (4), `CMain`
   (2), `OptPass012/3/4/789A` (1–3 each). Every hunk was classified as: real
   change / rename / formatting artifact (backslash rewraps, `""` string-split,
   tokenizer mis-alignment) / OS-level (non-language).
3. **Targeted structural diffs** beyond whole-file opcodes: the
   `CCmpCtrl`↔`CCompCtrl` class body was diffed field-by-field.
4. **Citation verification.** Every line citation touched by a correction was
   re-read at the cited line in both trees. Two fabricated/incorrect citations
   were found and fixed (§3, A-1/A-2).
5. **Unresolved-question closure** (U1–U10) with primary-source traces; git
   history archaeology in the ZealOS/TempleOS repositories (read-only
   `git log`/`git show`).

## 2. Verification results

### 2.1 Zero-diff (structural identity) set — re-confirmed and extended

**0 `[insert]`/`[delete]` hunks** after rename normalization (Verified by
diff): `AsmLib`, `AsmResolve`, `BackA`, `BackB`, `BackC`, `BackFA`, `BackFB`,
`BackLib`, `CHash`, `CMisc`, `LexLib`, `OptLib`, **`OptPass5`**, **`OptPass6`**
(never diffed before this pass), `PrsExp`↔`ParseExp`, `PrsLib`↔`ParseLib`,
`PrsStmt`↔`ParseStatement`, `PrsVar`↔`ParseVar`, `Templates`, `CExts`↔
`CExterns`, `CompilerB.HH`, and **kernel `KLoad.HC`↔`KLoad.ZC`** (never diffed
before; the module loader is rename-only).

New structural identity: `CCmpCtrl`↔`CCompCtrl` (the compiler control block,
`KernelA.HH`:2179 ↔ :2351) is field-for-field identical modulo the known
renames (`lock_cnt`→`lock_count`, `CAbsCntsI64`→`CAbsCountsI64`,
`CMemberLst`→`CMemberList`, `error_cnt`/`warning_cnt`→`error_count`/
`warning_count`, `CPrsStk`→`CParseStack`, `pmt_line`→`prompt_line`). No field
added, removed, re-ordered, or re-typed.

### 2.2 Non-zero hunk accounting (all explained)

- **`CInit` (181):** majority are `""`-reformatting artifacts of multi-line
  `DefineListLoad` string splitting. Three real changes, all already catalogued:
  POPCNT entry appended to `intermediate_code_table` (ZealOS `CInit.ZC`:26,
  entry :212), XMM8–15 register-list expansion, `STK`→`STACK` renames
  (`ST_TY_TYPES` TOS :213 ↔ Zeal :257; `ST_FSTK_REGS`→`ST_FSTACK_REGS`
  TOS :236 ↔ Zeal :450).
- **`KernelA.HH` (87):** all OS/kernel-API level (ACPI/PCI/ATA/ISO9660/mouse/
  keyboard/block-device/VGA/framebuffer structs and defines; compression-flag
  removals `DCF_COMPRESSED`/`DCSF_*`/`RS_ATTR_COMPRESSED`; `OS_OTHER`/`VM_*`
  abstraction removal; boot-data struct changes) **or** already-catalogued
  compiler items (`CInst` +`arg3`/`size3`, `CAsmArg` +`arg3`, `CR0f_*`/`CR4f_*`
  named bit defines incl. `CR4f_OSFXSR 9` :360 / `CR4F_OSFXSR` :364, `CZXE`,
  `.Z` removals, `CH_SHIFT_SPACE` removal, `PRTF_*`→`PRINTF_*`) **or** cosmetic
  (backslash rewraps, string-split artifacts, help_index regrouping). No
  additional language-level change found.
- **`KernelB.HH` (7):** `PopCount` declaration added (:18); TOS-only `LBEqu`,
  `sys_mem_init_flag`/`sys_staff_mode_flag` removed; `EndianU16/U32/U64`
  added (:216–218); `SysHlt`, `X2APICWrite`, framebuffer globals, help_index
  regrouping; `CPUId` declaration (:215).
- **`KernelC.HH` (34):** ZealOS additions (ACPI helpers, `Reboot` signature,
  `BlkDevRep`, `MountIDEAuto`, AHCI functions, varargs `fmt`); removals
  (`BCnt`, `set_bits_table`, `IsDotZ`, `ToggleZorNotZ`); `HomeSet` signature
  change; relocations. All OS-level.
- **`KExcept` (14):** separator/spacing artifacts + the ZC-DIFF-12 logging
  change. Recount: **both** trees' `throw()` log carries `%c` + **6** `%p`
  (8 caller arguments passed, 2 unconsumed), and **both** `PutExcept`s carry
  **6** `%P` (Verified: `grep -o | wc -l`). Differences: `AdamLog`→`SysLog`,
  `:`-separated → ` <0xA9> `-separated (bytes `20 a9 20`, hexdump :99).
- **`CMain` (2):** `"PRJ.Z"`→`"PRJ"` (:431↔:505), `"MAP.Z"`→`"MAP"`
  (:434↔:508) — corpus `04` was already correct; an intermediate session note
  misreading these as `"PRJ"→"Z"` is retracted (tokenizer mis-alignment).
- **`Lex` (7):** `PutFileLink` added to the assert-failed path;
  `LexGetChar`→`LexCharGet`; `"DD.Z"`→`"DD"`; `ToUpper`/`OPTf_DECIMAL_ONLY`
  addition. The `$WW,0$` token seen in one hunk is a TempleOS DocC word-wrap
  command inside `Lex.HC`:267 — documentation-level, not code.
- **`OptPass012` (1):** new `case IC_POPCNT` constant-fold block mirroring
  `IC_BSR` (ZealOS :1165–1176 ↔ TOS :923–933 region).
- **`OptPass3` (1) / `OptPass4` (3) / `OptPass789A` (1):** POPCNT plumbing
  (`case IC_POPCNT` passthroughs; `OptPass4` RAX move + `ICU24(0xD0F748…)`;
  `OptPass789A` emission :943–947).
- **`Asm` (30) / `AsmInit` (7) / `UAsm` (45) / `CExcept` (4):** XMM/SSE and
  third-operand plumbing, `BINLOAD`, kludge guard, and the
  `ICClassPut` hang→report change — all already catalogued in `03`/`02`
  (ZC-INS-03/04/06, ZC-DIFF-10/11); the `CExcept` 4 hunks additionally
  include `lex_include_stack`→`full_name`, an added `'\n'`, and two removed
  `Yield`s (diagnostic-path only).

## 3. Corrections applied to the corpora

| # | File | Correction | Evidence |
|---|---|---|---|
| A-1 | `01` §4 | **Fabricated table row removed:** `Compiler/PrsFun.HC` ↔ `src/Compiler/ParseFunction.ZC` — no such files exist in either repo (Verified: directory listings). Function definitions are parsed inside `PrsStmt.HC` (`PrsFunJoin` :62, `PrsFun` :140) ↔ `ParseStatement.ZC` (`ParseFunJoin` :70, `ParseFun` :159). Row replaced by an extension of the `PrsStmt` row | `ls`/`grep` both trees |
| A-2 | `README.md` | Same fabrication in "Top conclusions" §1: `ParseFunction` removed from the zero-diff file list; `OptPass5`/`OptPass6`/`KLoad` added | same |
| A-3 | `02` ZC-DIFF-12 | ZealOS `%p` count corrected **7 → 6** (both trees: `%c` + 6×`%p`, 8 args passed); TOS citation `:96–98` → `:96–99` | `sed`/`grep -o` both `KExcept` files |
| A-4 | `04` ZC-RT-03 | "6 callers → 7 callers" corrected to "6 consumed (8 passed) → 6 consumed (8 passed)" | same |
| A-5 | `04` ZC-RT-01, `05` §10, `README` | "`BCount` absent from TempleOS / older lineage" corrected: the ChangeLog's "BCount" misspells **`BCnt`**, which exists in TempleOS (`KernelC.HH`:9; `KGlbls.HC`:12–13; `KEnd.HC`:28–33; user `Display.HC`:78) and is removed in ZealOS; `rev_bits_table` **survives** in ZealOS (`KernelC.HH`:13; `KGlobals.ZC`:13; `KMain.ZC`:31–36) — only `set_bits_table` was removed | `sed` both trees |
| A-6 | `04` ZC-RT-02, `05` §9 ZC-FMT-01, `06` TZ-09 | "HolyC defines no output for `%o`" replaced by the resolved behavior: the conversion is **silently discarded** (no output, no argument consumed, no error); `"%o %o\n",1,0` prints `" \n"` | full trace, `07` U5 |
| A-7 | `03` ZC-INS-04, `07` U3 | "Whether (a)/(b) were fixed at HEAD is Unresolved" → (b) `MOVHLPS`/`MOVLHPS` `XMM XMM128` kludge **still present at HEAD** with inline `// 2nd arg kludge` comments (`OpCodes.DD`:315–316); (a) remains execution-dependent | `grep` ZealOS `OpCodes.DD` |
| A-8 | `03` ZC-INS-08, `05` §7, `07` U4 | "CPUID gating not found (Inferred)" → **no gating exists** (Source-derived): `CPUId` wrapper (`KernelB.HH`:215; `_CPUID::` `KUtils.ZC`:409–425) has exactly two kernel callers — `KMain.ZC`:6 (cache-line width) and `MultiProc.ZC`:235–236 (X2APIC); `FXSAVE` unconditional (`KStart64.ZC`:17; `Sched.ZC`:92) | `grep`/`sed` ZealOS kernel |
| A-9 | `07` U8 | CP437 glyph for 0xA9 corrected `⌐` (Python `cp437` codec); the "Θ" guess retracted; the "ChangeLog:587 documents the separator" citation retracted — no such entry exists (only :351 ZenithLog→SysLog) | `python3` codec; ChangeLog grep |
| A-10 | `README.md` | Pass date corrected `2025-12-12` → `2026-12-12` (the referenced ZealOS HEAD merge is dated 2026-12-08; a 2025 pass could not have seen it) | `date`; repo metadata |
| A-11 | `04` ZC-MOD-02 | Added corroboration: `IsDotZ()`/`ToggleZorNotZ()` removed in ZealOS (ChangeLog.DD:510; TempleOS `KernelC.HH`:308) — an intermediate session note had these backwards (as ZealOS "additions") | `grep` both trees |
| A-12 | `02` ZC-DIFF-05 | Refinement: `CH_SHIFT_ESC` (0x1C) **survives** in ZealOS (`KernelA.HH`:4275); only `CH_SHIFT_SPACE` (0x1F) was removed | `grep` |

Session-note retractions that required **no** corpus change (corpus was
already right): the `CMain` extension misreading (§2.2), the `PutExcept` "8
`%P`" claim (both trees have 6).

## 4. Additions (new findings recorded by this pass)

- **N-1** `OptPass5`, `OptPass6`, `KLoad` join the verified 0-diff set (§2.1).
- **N-2** `CCmpCtrl`↔`CCompCtrl` field-for-field identity (§2.1).
- **N-3** Git-level provenance (zealc `01` §1): fork commit `2743cf6a`
  (2021-07-01, matches ChangeLog:340), rename commits `827f4d16`/`3a33e6ba`
  (2021-12-11, match ChangeLog:126–128), history start `f10de825`
  (2020-02-15, "First commit. Unzipped all files." — Zenith 1.0 era);
  TempleOS repo = 49 commits from `f86e696` "LTCD_060719.ISO" (2006).
- **N-4** U6 closure evidence: `d0fbd492` (2023-11-12, cp437 encoding fix;
  compiler-side: one `π` character constant line of `BackLib.ZC`) is the only
  post-ChangeLog compiler commit.
- **N-5** `CR0f_*`/`CR4f_*` named bit defines added in ZealOS (`KernelA.HH`
  §"Processor", incl. `CR4f_OSFXSR 9` :360, `CR4F_OSFXSR` :364) — the
  vocabulary `KStart64.ZC` uses for SSE enablement (ZC-INS-08).
- **N-6** No in-tree ZealOS caller of `PopCount` exists (declaration
  `KernelB.HH`:18 + folder `OptPass012.ZC` only) — the builtin targets
  out-of-tree/user code; kernel boot does not require POPCNT hardware
  (Inferred: #UD only on user-code call).
- **N-7** U10 encoder mechanism: REX bits derived from register numbers
  (`reg & 15 > 7` → REX.R/REX.X at `Asm.ZC`:618–620, 651–654, 672–675;
  REX.B for RM64/M64/R64 at :631; `has_REX` forced for ids ≥ 20),
  `size_arg_mask[16]` = XMM-class mask (bits 51–55) at `AsmInit.ZC`:77 /
  `Asm.ZC`:268 — no hard 0–7 clamp; acceptance is opcode-table-driven.
- **N-8** `#define NONE 0 //for use in default arguments` added in ZealOS
  (`KernelA.HH`:24) — trivial, noted for completeness.
- **N-9** StrPrint control-flow facts underpinning A-6: flag-peek switch is
  `switch (*fmt)` **without** consumption (`StrPrint.HC`:272,
  `default: goto sp_arg;` :317–318); conversion switch consumes
  (`switch (*fmt++)` :323); literal pass-through `else SPutChar(_dst,ch,_buf)`
  :870–871; loop `while (ch = *fmt++)` :236.
- **N-10** HolyC `switch` no-default semantics fully traced (also applied to
  the HolyC corpus, §6): single jump table across all case groups, pre-filled
  with `lb_dft` (`PrsStmt.HC`:773), emitted after the whole switch when no
  `default:` (:764–765), duplicate-case detection against the pre-fill
  (:777–784); `ICSwitch` bounded-form `CMP/JAE lb_dft` + computed table jump
  (`BackC.HC`:649–667, 0-diff ↔ `BackC.ZC`:696+).

## 5. Remaining uncertainties (after closure)

| ID | Residual | Why it stays open | Cheapest next step |
|---|---|---|---|
| U2 | Decoding of the stray leading `REX.W` in the `IC_POPCNT` byte sequence `48 F3 48 0F B8 C0` | architectural reasoning only; prefixes/REX interaction is implementation-defined territory | disassemble/execute on real hardware |
| U3(a) | Whether the SSE un-assembler U128 misreport (ChangeLog:187) was ever fixed | no behavioral test possible without a working compiler | run `UAsm` on encoded SSE instructions |
| U7 | Pre-2020-02-15 lineage (exact TempleOS revision ZenithOS forked from) | ZealOS git history starts at the Zenith 1.0 bulk import | obtain a ZenithOS-era archive |
| U10 | Per-opcode XMM8–15 acceptance matrix; field-level REX correctness in rm/memory paths (`Asm.ZC`:640–680 not fully reverse-engineered) | ~247 opcodes × operand positions; execution or exhaustive encoder trace required | empirical `asm{}` tests (TZ-08 extended) |
| — | Everything tagged Source-derived/Inferred in `06-test-cases.md` | **no compiler was executed in either project** | build & run both compilers |

No item was force-closed: U2/U3(a)/U7/U10 remain explicitly open, and every
"RESOLVED" item above cites the primary-source trace that resolved it.

## 6. HolyC-corpus changes made by this pass

- `../holyc/conformance/04-statements.md`:
  - **HC-STM-05 corrected** — `end:` is **not** unconditionally mandatory: a
    switch with no `start:` group ends at `}` (`PrsStmt.HC`:748–752);
    `Demo/NullCase.HC` ships without `end:`. `end:` is required only to close a
    `start:` sub-switch group (:753–757). (The earlier session belief that
    "switch requires `end:`" was wrong; the research doc `05-statements.md`
    §5.7.1/§5.7.4 had it correctly scoped as a sub-switch feature.)
  - **HC-STM-05a added** — sub-switch group semantics: `start:`/`end:`
    grouping, group epilogues, break fall-through into the epilogue
    (`PrsStmt.HC`:747; `Demo/SubSwitch.HC` as existence proof; `Doc/HolyC.DD`
    front-porch constraint).
  - **HC-STM-10** citation corrected (`:769–770` → `:764–765`) and observable
    no-match semantics added (jump-table pre-fill `:773`, `ICSwitch`
    `CMP/JAE`+table, `BackC.HC`:649–667) — the U5 closure result.
  - **HC-STM-11** citation corrected (`:721–724` → `:720–723`).
- `../holyc/05-statements.md` §5.7.7 expanded with the full default/no-default
  trace and exact line citations (`PrsSwitch` :578–789).
- `../holyc/conformance/08-test-cases.md`: **T8** stray `} end:` removed;
  **T9** rewritten (error trigger = unclosed `start:` group; bare switches are
  legal); **T10** stray `end:` removed; **T23** added (switch with no matching
  case and no `default:` → resumes after the switch).
- `../holyc/README.md` + `../holyc/conformance/` cross-refs: test range
  T1–T22 → **T1–T23**; ZealC finding-ID reference `ZC-ASM-*` → `ZC-INS-*`
  (the `ZC-ASM-*` IDs denote conformance *requirements* in `../zealc/05` §9).
- `../holyc/AUDIT.md`: §6 appended documenting all of the above.

No prior HolyC *research-doc* finding was contradicted by the ZealC audit;
the errors found were confined to the conformance spec (HC-STM-05, T8/T9/T10)
and are recorded there as corrections.

## 7. Evidence classification & repository integrity

- All findings in this pass are **Verified** (mechanical comparison of the two
  trees, method stated inline), **Source-derived** (line-cited reads), or
  **Inferred** (reasoned from source facts, ⚠-flagged where
  hardware-dependent). **Nothing is experimentally verified.**
- Reference repositories were only read (`git log`/`git show`/`grep`/`sed`);
  `git status --short` = 0 in both trees at pass end. No commits were made in
  any repository; the HolyC working tree remains dirty by design (no commit
  authorized).
- Retractions are recorded explicitly (§3 A-9, §3 trailing paragraph, `07`
  U8/R2) rather than silently edited, per the project's audit-trail policy.
