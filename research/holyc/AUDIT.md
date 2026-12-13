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

1. **`%03tZ` format** — the exact rendering of the `tZ` (table lookup) format is not
   documented in `Doc/Print.DD`; it is inferred from usage in `Demo/DateTime.HC`.
2. **`IC_ADD_RSP1` vs `IC_ADD_RSP`** — the exact difference between these two
   intermediate-code instructions is not fully documented; the corpus documents the
   caller-side semantics (RET1/ARGPOP → caller emits IC_ADD_RSP1 (no-op in backend);
   NOARGPOP → caller emits IC_ADD_RSP).
3. **`F32`/`UF32`/`UF64`** — these are in the raw-type defines and `ST_RAW_TYPES` but
   NOT in the `internal_types_table`. The intended semantics (per `Doc/HolyC.DD`) is
   "no F32 float"; the source is aspirational.
4. **`sizeof`/`offset` multiple levels** — the doc says one level; the source allows
   multiple levels. The intended semantics is unresolved.
5. **`.BIN` file format** — the exact patch-table layout is documented from source
   inspection but not from docs; the patch table format is not fully documented.
6. **Doc-mode (`.DD`) token synthesis** — the exact set of `DOCT_*` entries and their
   token mappings is source-derived but not fully documented.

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
