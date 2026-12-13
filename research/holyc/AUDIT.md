# HolyC Research Corpus — Audit Report

**Purpose.** Independent, comprehensive audit of the HolyC research corpus at
`~/Documents/GitHub/HolyC/research/holyc/` against the authoritative, read-only
TempleOS reference repository at `~/Documents/GitHub/TempleOS/`
(revision `c26482bb6ad3f80106d28504ec5db3c6a360732c`, commit `c26482b`, 2020-02-24).

**Reference repository.** Read-only throughout the audit. `git status --short`
verified empty before and after. The corpus is implementation-agnostic and
architecture-neutral; no implementation strategy is proposed.

**Audit approach.** Each corpus document was read, its claims were checked against
the reference source (`Compiler/`, `Kernel/`, `Adam/`, `Demo/`, `Doc/`), and every
correction was applied inline with evidence tags. All claims were cross-checked for
internal consistency.

---

## 1. Corrections applied during audit

### 1.1 `01-overview.md`
- **"HolyC is ... single-threaded-by-convention"** → corrected to "non-preemptive
  multi-tasking" (matches `Doc/Welcome.DD` and `Doc/Strategy.DD`).
- **Glossary quote** — added the missing `U32` to the list of integer types
  ("U0,U8,U16,U32,I64 and I0,I8,I16,I32,I64").
- **"no `sizeof` for classes beyond a special `offset()` helper"** → corrected to
  "`sizeof()`/`offset()` built-in helpers for classes".
- **"16-byte `CBinFile` header"** → corrected to "32-byte `CBinFile` header"
  (packed: U16 + U8 + U8 + U32 + I64 + I64 + I64 = 32 bytes).

### 1.2 `02-lexical-grammar.md`
- **Number parsing — `1.`** → corrected: `1.` is parsed as **float `1.0`**, not
  integer `1`. The `..` in `1..5` is the case-range operator and IS parsed as integer `1`
  followed by `..` (the second `.` triggers `lex_is_int` with `CCF_LAST_WAS_DOT`).
- **Char bitmaps** — `char_bmp_white_space` corrected to ` ` (0x20), `\t` (0x09),
  `\n` (0x0a), `\r` (0x0d), `CH_SHIFT_SPACE` (0x1f). The previous claim that it
  covered `\v`/`\f` was wrong. `char_bmp_non_eol_white_space` corrected to ` ` (0x20),
  `\t` (0x09), `CH_SHIFT_SPACE` (0x1f). `char_bmp_non_eol` corrected to "everything
  except `\0` (0x00), `\n` (0x0a), `\r` (0x0d)".
- **Empty char constant** — corrected: `''` is a valid token with value 0 (the loop
  breaks immediately on the closing `'`). The previous claim that it is "not a token"
  was wrong.
- **Empty string** — noted as special (signals a variable fmt_str follows).

### 1.3 `03-types-classes-layout.md`
- **`sizeof`/`offset` levels** — corrected: both `sizeof()` and `offset()` accept
  multiple levels of member access via `while (Lex(cc)=='.')` loops (the doc says
  one level). The discrepancies table was updated to match.
- **`internal_types_table`** — confirmed it lists only 17 entries (`I0i`, `I0`, `U0i`,
  `U0`, `I8i`, `I8`, `Bool`, `U8i`, `U8`, `I16i`, `U16i`, `I32i`, `U32i`, `I64i`, `U64i`,
  `F64i`, `F64`); `F32`/`UF32`/`UF64` are NOT in the table (they appear in `ST_RAW_TYPES`
  and the raw-type defines).

### 1.4 `04-operators-expressions.md`
- Verified the precedence table against `Compiler/CInit.HC` lines ~288–329 and
  `Compiler/CompilerA.HH` lines ~339–356. `%=` is in the assign-op row (doc omits it).

### 1.5 `05-statements.md`
- **`switch` `lo` clamp** — corrected from "`<= 16`" to "`0 < lo <= 16`" (verified in
  `Compiler/PrsStmt.HC` line ~767).

### 1.6 `06-functions-scoping-linkage.md`
- Verified `argpop`/`noargpop` semantics: `argpop` → callee pops args via `RET imm`;
  `noargpop` → caller pops args via `IC_ADD_RSP`.
- Verified `RET1` flag: `0 < arg_cnt << 3 <= I16_MAX` and no `...`.
- Verified `interrupt`/`haserrcode` flags (IRET with optional error-code pop).

### 1.7 `07-calling-conventions.md`
- **`argpop` semantics** — corrected: `argpop` enables the **callee** to pop the args
  (`RET imm`). The previous claim that the caller pops the args was wrong.
- **`IC_ADD_RSP1` vs `IC_ADD_RSP`** — documented: when the function has `Ff_RET1` or
  `Ff_ARGPOP` (and not `Ff_NOARGPOP`), the caller emits `IC_ADD_RSP1` (a no-op in the
  backend — the callee pops via `RET imm`). When the function has `Ff_NOARGPOP` (or
  `Ff_RET1` is not set), the caller emits `IC_ADD_RSP` (the caller pops the args).
- **`interrupt` flag** — noted that the compiler emits `REX.W IRET` (0x48 0xCF) in
  64-bit mode.

### 1.8 `08-compile-time-execution.md`
- **`.BIN` header size** — corrected from "16-byte" to "32-byte".
- Verified `StreamExePrint()` is only allowed in AOT compiled `#exe{}` mode.

### 1.9 `09-exceptions-reflection.md`
- **`interrupt` flag on try/catch** — corrected: `try`/`catch` does NOT set the
  `interrupt` flag. It forces all local vars to `noreg` (`cc->flags|=CCF_NO_REG_OPT`).
  The `interrupt` flag is set by the `interrupt` keyword only.
- **`sizeof`/`offset` levels** — corrected: both accept multiple levels.

### 1.10 `10-assembly.md`
- **`.BIN` header size** — corrected from "16-byte" to "32-byte".

### 1.11 `11-semantics-edge-cases.md`
- **`sizeof`/`offset` levels** — corrected: both accept multiple levels.
- **`interrupt` flag** — noted that the compiler emits `REX.W IRET` (0x48 0xCF).
- **try/catch** — corrected: the `interrupt` flag is NOT automatically set on try/catch
  functions.

### 1.12 `12-runtime-architecture.md`
- **OS assumptions** — corrected: replaced a fabricated quote ("TempleOS is a 64-bit
  OS project aimed at the educational purposes...") with actual `ReadMe.TXT` quotes
  (64-bit only, 512 MB RAM minimum, compiled by the TempleOS compiler).
- **Task model** — corrected: replaced "Tasks are very lightweight and are never
  preempted by interrupts" with actual `Doc/Welcome.DD` and `Doc/Strategy.DD` quotes
  (non-preemptive multi-tasking).
- **`.BIN` header size** — corrected from "16-byte" to "32-byte".
- **`module_align_bits`** — corrected: it is the maximum `ALIGN` value (in bits) used
  in the module; `ALIGN 65536` (64KiB) → 16 (bit position of 65536).

### 1.13 `13-architecture-portability.md`
- **Alignment section** — confirmed classes are **packed** (no padding between members;
  `$$=expr` and `union` are the only exceptions). Only `$$=expr` and `union` override
  the packed layout.
- **`module_align_bits`** — corrected: maximum `ALIGN` value in the module, in bits.

### 1.14 `14-compiler-pipeline.md`
- Rewritten to document the actual pipeline from `COCCompile()` (`Compiler/PrsLib.HC`
  lines ~249–330): OptPass012 (twice), OptPass3, OptPass4, OptPass5, OptPass6,
  OptPass789A (twice), OptPass789A repeated until code size stops shrinking, then
  OptPass789A (final codegen, pass 10). Passes 7–9 repeat until code size stops
  shrinking (hard error if size grows). Pass 3 is mandatory. The previous claim that
  there are "8 passes" was incorrect.

### 1.15 `15-examples.md`
- Added 2 missing examples to reach 15: **15.14 DateTime** (from `Demo/DateTime.HC`)
  and **15.15 Once** (from `Demo/OnceDemo.HC`).
- **`local_time_offset`** — corrected: it is in CDATE_FREQ units (`CDATE_FREQ=49710` Hz),
  not seconds.

### 1.16 `README.md`
- **Discrepancy #1** (sizeof/offset levels) — corrected to "both accept multiple levels".
- **Discrepancy #5** (try/catch) — corrected: the `interrupt` flag is NOT automatically
  set on try/catch functions.
- **Discrepancy #6** — replaced a poorly-supported claim ("docs say #exe can be used
  in #ifjit blocks") with a verified claim ("#exe block sees a hash table reset to
  Fs->hash_table for locals").

---

## 2. Additions

- **15.14 DateTime** — from `Demo/DateTime.HC` (%D/%T formats, CDateStruct, Date2Struct,
  %03tZ table lookup).
- **15.15 Once** — from `Demo/OnceDemo.HC` (Once(), BootRAM, AOnce variant).
- **`appendices/tokens-keywords.md`** — new file with verified token codes (0x000–0x127)
  and language/asm keyword codes (KW_* 0–47, AKW_* 64–88).

---

## 3. Remaining uncertainties / unresolved findings

**Closure pass (post-audit):** all six original uncertainties were investigated
against the reference source. Resolutions below; details in
`conformance/` (HC-STR-01/02, HC-TYP-03/11, `08-compile-time-execution.md` §8.6,
`02-lexical-grammar.md` doc-mode section).

1. **`%03tZ` format — RESOLVED (source-derived).** `%Z` =
   `DefineSub(argv[cur_arg],argv[cur_arg+1])`: index into the NUL-separated
   define-string named by the second arg (`Kernel/StrPrint.HC`:379–384). The `t`
   flag sets `PRTF_TRUNCATE` (:283–285), and `OutStr()` truncates to the field
   width (:27–28). So `%03tZ` prints table entry *index*, truncated to 3 chars.
   (`%z` is the same for literal lists via `LstSub`, :373–378.)
2. **`IC_ADD_RSP1` vs `IC_ADD_RSP` — RESOLVED (verified).** `IC_ADD_RSP1` is a
   bookkeeping-only IC with an empty backend handler (`Compiler/OptPass789A.HC`:1038
   — `case IC_ADD_RSP1: break;`); `IC_ADD_RSP` invokes `ICAddRSP()` which emits a
   real `add rsp,imm` (`Compiler/BackLib.HC`:59; handler at `OptPass789A.HC`:720).
   The parser emits RSP1 when the callee pops (Ff_RET1/Ff_ARGPOP, callee `RET
   imm16`) and RSP when the caller must pop (`Compiler/PrsExp.HC`:574–582,
   `PrsStmt.HC`:871–873). Indirect calls additionally emit `IC_ADD_RSP,8` for the
   pushed indirect target.
3. **`F32`/`UF32`/`UF64` — RESOLVED (source-derived).** Not aspirational, not
   usable: `RT_F32` 12 `//Not implemented`, `RT_UF32` 13 `//Not implemented,
   Fictitious`, `RT_UF64` 15 `//Fictitious` (`Kernel/KernelA.HH`:1575–1578), and
   none appear in `internal_types_table` (`Compiler/CInit.HC`:1–17). The only
   references (`Adam/DolDoc/DocWidgetWiz.HC`:799–801, `DocForm.HC`:153) are
   display-range checks. Doc and source agree: F64 is the only float.
4. **`sizeof`/`offset` multiple levels — RESOLVED as a doc-vs-source discrepancy
   (source-authoritative).** `PrsSizeOf` loops `while (Lex(cc)=='.')` and
   `PrsOffsetOf` loops `do{...}while(Lex(cc)=='.')` (`Compiler/PrsExp.HC`
   ~331–345, ~371–378); both accept arbitrary depth, including through global
   vars and array dims (`tmpc->size*tmpm->dim.total_cnt`). `Doc/HolyC.DD`:232 is
   stale. Recorded as conformance gap HC-TYP-11; implementers must choose.
5. **`.BIN` patch-table format — RESOLVED (source-derived).** Full layout now
   documented in `08-compile-time-execution.md` §8.6 and `conformance/07`:
   header (32 B) → AOT code → patch table at `patch_table_offset`; entries are
   `U8 type, U32 count/val, NUL-terminated name, payload`; writer in
   `Compiler/CMain.HC` `Cmp()` ~441–535 (ABS_ADDR list, DATA_HEAP blocks with
   I64 size + U32 ref list, exports then imports, `IET_END`, 16 zero pad bytes,
   total size rounded to 16); reader in `Kernel/KLoad.HC` `LoadPass1/2` ~67–178
   (per-type payload consumption; `IET_MAIN` invoked in pass 2).
6. **Doc-mode token synthesis — RESOLVED (source-derived).** 43 `DOCT_*` types
   + `DOCT_TYPES_NUM` (`Kernel/KernelA.HH`:904–948). The compiler consumes doc
   entries in `LexGetChar()` (`Compiler/Lex.HC` ~124–210): `DOCT_TEXT` → text or
   tag (with `$$` code injection via `LexDollar`), `DOCT_NEW_LINE` → `
`
   (line_num=y+2), `DOCT_TAB` → `	`, `DOCT_INS_BIN` → `TK_INS_BIN` (+ `cur_str`
   = bin_data), `DOCT_INS_BIN_SIZE` → `TK_INS_BIN_SIZE` (+ `cur_i64` = size),
   `DOCT_SHIFTED_Y` → script tokens or `$$` code, `DOCT_MARKER`/`DOCT_CURSOR` →
   skipped, others → `$$`-code attempt then skip. Source-eligible types gated by
   `cmp_type_flags_src_code` (`Compiler/Lex.HC`:322–323).

**New findings from the closure pass** (not in the original audit):

7. **`&&`/`||`/`^^` do NOT short-circuit (verified).** `ICAndAnd`/`ICOrOr`/
   `ICXorXor` materialize both operands into scratch registers before testing
   (`Compiler/BackB.HC`:30–100). `Doc/GuideLines.DD`:77,79 ("short circuit logic
   is assumed") is a coding guideline contradicted by codegen. Corpus
   `04-operators-expressions.md` §4.6 and `01-overview.md` corrected; recorded as
   HC-EXP-16a and test T3/T18.
8. **`/* */` block comments exist and nest (verified).** `Compiler/Lex.HC`
   ~1119–1145 keeps a depth counter; unterminated comments return `TK_EOF`
   silently. Recorded as HC-LEX-06a and test T22.
9. **No ternary `?:` operator (source-derived by absence).** No `'?'` handling in
   the expression parser; `?` occurs only in format strings/doc syntax. Recorded
   as HC-EXP-08.
10. **Chained comparisons (`13<=age<20`) use `IC_PUSH_CMP` AND-ing
    (verified).** `Compiler/PrsExp.HC` ~227–235; `Doc/HolyC.DD` documents the
    idiom. Recorded in `04-operators-expressions.md` §4.7 (pre-existing) and now
    cross-referenced from the conformance spec.

---

## 4. Evidence classifications

All claims in the corpus are tagged **Verified** (confirmed by authoritative source or
reproducible inspection), **Source-derived** (directly supported by inspected source),
**Inferred** (reasoned from evidence), or **Unresolved**. The audit verified the
corpus's claims against the reference source and corrected every claim that was
contradicted by the source.

---

## 5. Reference repository integrity

`git status --short` in `~/Documents/GitHub/TempleOS/` was verified empty before and
after the audit. No files under `~/Documents/GitHub/TempleOS/` were modified.

## 6. ZealC-audit-pass refinements (2026-12-12)

The ZealC comparative audit (`../zealc/AUDIT.md`, U5 closure) traced HolyC
`switch` compilation end to end and exposed a **wrong requirement and two wrong
test expectations** in this corpus, now corrected:

1. **HC-STM-05 corrected** (`conformance/04-statements.md`): `end:` is **not**
   unconditionally mandatory. A switch with no `start:` sub-switch group is
   terminated by `}` alone (`PrsStmt.HC`:748–752 — with `head` empty the `}`
   branch consumes the closing brace and ends the switch). Counter-proof:
   `Demo/NullCase.HC` ships without `end:`. `end:` is mandatory **only** to
   close a `start:` group before the switch's `}` (:753–757 `"Missing 'end' at"`,
   :761 `"Expecting ':' at"`). The research doc `05-statements.md` §5.7.1/§5.7.4
   was already correctly scoped ("sub-switch") and needed no change.
2. **HC-STM-05a added**: sub-switch group semantics — `start:`/`end:` grouping,
   the group **epilogue** (statements between a group's `end:` and the next
   `start:`/`}`), and the fall-through rule: a `break` inside a group's cases
   targets the group break label emitted at the `end:` position (:747) and then
   falls through the epilogue; bare-case/epilogue breaks target the switch-level
   sentinel label emitted at `}`. Reference: `Demo/SubSwitch.HC` (prints `"Zero "`
   for bare cases but `"One ] "` for grouped ones); `Doc/HolyC.DD` constraint
   against goto/return/throw out of the `start:` front porch.
3. **T8 fixed**: stray `} end:` removed (the reference file has none).
   **T9 rewritten**: the error trigger is an *unclosed `start:` group*
   (`switch (i) { start: case 1: break; }`), not a bare switch — the old T9
   snippet `switch (i) { case 1: break; }` is legal HolyC. **T10 fixed**: stray
   `end:` removed (the range error fires at :770–771 regardless).
4. **T23 added**: switch with no matching case and no `default:` → execution
   resumes immediately after the switch (well-defined; jump-table slots
   pre-filled with the default label, `PrsStmt.HC`:773; label emitted after the
   whole switch, :764–765; `ICSwitch` `CMP/JAE` + table jump, `BackC.HC`:649–667).
5. **Citation fixes**: HC-STM-10 `:769–770` → `:764–765` (plus observable
   semantics); HC-STM-11 `:721–724` → `:720–723`; HC-STM-05 unbounded-form
   citation `:587–592`. `05-statements.md` §5.7.7 expanded with the full
   no-default trace (`PrsSwitch` :578–789).
6. Test-suite range is now **T1–T23** (README and `../zealc/05` updated).

Evidence class of all of the above: Source-derived (parser/backend traced
line-by-line; two shipping demo files as existence proofs); not executed.

## 7. Architecture-verification-pass corrections (2026-12-12)

The compiler-architecture verification pass (`../../docs/05-critical-verification.md`)
re-checked load-bearing claims line-by-line against the reference trees and
found two corpus errors, corrected here (audit-trail policy: recorded, not
silently edited):

1. **`Carry` attribution (wrong citation).** `11-semantics-edge-cases.md` §11.3
   and `13-architecture-portability.md` claimed "**Verified**
   (`Kernel/KernelA.HH`): `Carry` is a built-in function…". `Carry` does not
   occur in KernelA.HH (nor anywhere in `Compiler/`). The actual binding is
   `Kernel/KernelB.HH`:251 `public _intern IC_CARRY I64 Carry();` (ZealOS
   `KernelB.HH`:204); emission `SETC AL; AND EAX,1` at
   `Compiler/OptPass789A.HC`:752–755; optimizer flag-branch fusion at
   `Compiler/OptLib.HC`:260–268/387–395. The semantic claim stands; the
   citation is corrected in place in both files, and `15-examples.md` §15.2
   carries an attribution note. Method note: an initial grep truncated by
   `head -8` briefly suggested `Carry` existed nowhere in the tree — the
   negative was rejected after line-level re-verification (no negative
   conclusions from truncated greps).
2. **HC-FUN-17 (wrong requirement).** The conformance spec claimed "HolyC has
   no user-defined varargs … the `...` token appears in this context only".
   Contradicted by `Doc/HolyC.DD` (**Verified** in `06-functions…md` §6.4:
   `I64 AddNums(...)` with built-in `argc`/`argv[]`) and `PrsVar.HC`
   `PrsDotDotDot()` :373–410. HC-FUN-17 rewritten; **HC-FUN-22** added
   (`_intern`-bound register/flag builtins `Carry`/`GetRBP`/`GetRFlags`,
   `KernelB.HH`:251/253/254).

Additions from the same pass: **HC-STM-22** (top-level statements
auto-execute — `Doc/Glossary.DD` via `08` §8.5, **Verified**; demo evidence
`Demo/Carry.HC` top-level `BigCnt;`); **HC-FUN-03** amended (non-trailing
defaults, empty slots `Test(,3);`, paren-less calls — `Doc/HolyC.DD`
**Verified**). Companion executable tests (T24 et al.) are logged as gaps
G1/G2 in `docs/05-critical-verification.md` for milestone ingestion.
