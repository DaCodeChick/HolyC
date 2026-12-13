# 05 — Conformance Impact: HC-* Requirements Mapped to ZealC

Input: `../holyc/conformance/` (HC-LEX-01…31, HC-TYP-01…23, HC-EXP-01…19 incl.
16a, HC-STM-01…21 incl. 19a/05a, HC-FUN-01…21, HC-ERR-01…03, HC-ARC §1–§5 +
HC-STR-01…04, test cases T1–T23). Output: per-requirement ZealC status plus new
ZealC-only requirement IDs (`ZC-*`).

**Status vocabulary**

- **UNCHANGED** — requirement holds verbatim in ZealC (evidence: structural 0-diff
  or identical table, cited in `01`).
- **CHANGED** — requirement's observable limit/behavior differs (ZC-DIFF ref).
- **CONDITIONAL** — requirement holds only when a ZealC option is off (default
  off ⇒ holds by default).
- **ZealC-ONLY** — new requirement with no HolyC counterpart.
- **REMOVED** — HolyC-observable behavior that ZealC lacks.

## 1. Lexical (`01-lexical.md`)

| Req | Status | Note / citation |
|---|---|---|
| HC-LEX-01…03 (file forms, DolDoc) | UNCHANGED | `Lex` directive paths 0-diff except noted; DolDoc include default ext `.DD.Z`→`.DD` affects *file naming*, not language (ZC-MOD-02) |
| HC-LEX-04 (whitespace bitmaps) | CHANGED (edge) | bitmaps identical (`StrA.ZC`:345–349), but HolyC's 0x1F→0x20 rewrite in `LexGetChar` (`Lex.HC`:255–256) is gone (ZC-DIFF-05): raw 0x1F inside string literals is preserved in ZealC |
| HC-LEX-05…11 | UNCHANGED | comments (nesting), identifiers, strings, decimal literals — `Lex.ZC` logic identical |
| HC-LEX-12 (hex `0x`) | CONDITIONAL | legal unless `OPTf_DECIMAL_ONLY` set (ZC-DIFF-03, `Lex.ZC`:617–661); default off |
| HC-LEX-13 (binary `0b`) | CONDITIONAL | same gate (ZC-DIFF-03) |
| HC-LEX-14…25 (no suffixes, floats, `1.`, `''`, char consts, escapes) | UNCHANGED | float paths ungated (`OPTf_NO_FLOATS` dead, ZC-DIFF-04); `1.`/`1..5`/`''` logic identical |
| HC-LEX-26 (`#include`) | UNCHANGED (mechanism) / CHANGED (default ext) | extension-less include resolves `.ZC` not `.HC.Z` (ZC-MOD-02, `Lex.ZC`:845) |
| HC-LEX-27 (`#define`) | UNCHANGED | lexer-resolved in both |
| HC-LEX-28 (`#assert`) | UNCHANGED (condition) / CHANGED (warning text+location) | ZealC warning adds file:line (ZC-DIFF-09, `Lex.ZC`:1268–1271) |
| HC-LEX-29…31 (directives, `#exe`, `#help_index`) | UNCHANGED | `#exe`/`StreamExePrint` byte-identical after strip (`01` §4) |

## 2. Types (`02-types.md`)

| Req | Status | Note |
|---|---|---|
| HC-TYP-01…05 (type table, widths, no F32, names, U64i/I64i) | UNCHANGED | `internal_types_table` identical; `RT_*` identical incl. "Not implemented"/"Fictitious" comments (`KernelA.HH`:1747–1748) |
| **HC-TYP-06 (pointer syntax)** | **CHANGED** | star limit 4→3: `PTR_STARS_NUM` (`KernelA.HH`:775 ↔ :949; ZC-DIFF-01). `****p` now errors `"Too many *'s at "` in ZealC |
| HC-TYP-07…21 (sizeof/offset, classes packed, arrays, `$$=`, unions, lastclass, Dim) | UNCHANGED | `ParseVar` 0-diff; class layout/packing identical |
| HC-TYP-22 (postfix typecast) | UNCHANGED (mechanism) / CHANGED (message) | error text now "Use ZealOS postfix typecasting at " (ZC-DIFF-08) |
| HC-TYP-23 (`U0`) | UNCHANGED | |

## 3. Expressions (`03-expressions.md`) — **all UNCHANGED**

HC-EXP-01…19 (incl. 16a no-short-circuit, 17 no overloading) apply verbatim:
`ParseExp` and `BackB` are structural 0-diffs (`01` §4). Precedence,
associativity, `IC_PUSH_CMP` chained-comparison AND-ing, power operator `` ` ``
behavior all identical. No new expression forms; no ternary added.

## 4. Statements (`04-statements.md`) — **all UNCHANGED**, one qualification

HC-STM-01…21 (incl. 19a, 05a) apply verbatim: `do..while;`, switch/sub-switch
syntax (`end:` mandatory only for `start:` groups — HC-STM-05 audit-corrected),
`default` keyword (id 24 both), `[`/`(` switch forms, range clamp `0<lo<=16`,
dup-case error, try/catch both blocks, `lock{}`, goto, labeled statements.
**Qualification for HC-STM-17 (asm blocks):** the block *syntax* is unchanged,
but the legal *contents* changed — see `03-inline-asm-opcodes.md` (ZC-INS-01/06): `BINFILE`→`BINLOAD`,
`PUSHAW/POPAW/PUSHFW/POPFW`→`PUSHA/POPA/PUSHF/POPF`, plus new SSE opcodes.

## 5. Functions (`05-functions.md`) — **all UNCHANGED**, one addition

HC-FUN-01…21 apply verbatim: signatures, flags (`extern`, `argpop`/`noargpop`,
`noreg`…— flag *set* identical modulo the `CCF_PMT`→`CCF_PROMPT` rename at the
same value 0x002), recursion, call-without-parens for default-arg functions,
`return`, `"Not in fun."` errors, `_extern`/`_import` underscore-label rule.
**Addition:** `_intern`-bound kernel builtins gain `PopCount` in ZealC
(ZC-INT-01) — the `_intern` mechanism itself is unchanged
(`ParseStatement.ZC`:273–278 ↔ `PrsStmt.HC`:246–252). The audit pass traced the
complete call-site path (U1 resolution): `ParseExp.ZC`:644–645 emits
`ICAdd(cc, tmpf->exe_addr, …)` for `Ff_INTERNAL` symbols, and the math-template
gate `ParseExp.ZC`:476 (`IC_SQR <= exe_addr <= IC_ATAN`) excludes `IC_POPCNT`
(0xB9, appended after `IC_ATAN` 0xB8; table entry `CInit.ZC`:212) — so `PopCount(x)`
compiles to a direct `IC_POPCNT`, not a call and not a template op.

## 6. Errors (`06-errors.md`)

| Req | Status | Note |
|---|---|---|
| HC-ERR-01 (`LexExcept` mechanism) | UNCHANGED | same mechanism, same 82 conditions (Verified 1:1 catalog compare) |
| HC-ERR-02 (warnings) | CHANGED (text) | `LexWarn`→`PrintWarn`; `#assert` + paren warnings gain file:line; wording expanded (ZC-DIFF-08/09/10). Exact-message assertions must use ZealC wording |
| HC-ERR-03 (Quirks doc) | UNCHANGED | |
| (new) ZealC message text | ZealC-ONLY | see ZC-DIAG-01: the 15 reworded pairs; e.g. `"Too many *'s at "` spelling identical, `"Use TempleOS…"`→`"Use ZealOS…"` |

## 7. Architecture/runtime (`07-architecture.md`)

| Req | Status | Note |
|---|---|---|
| HC-ARC §1 (arch-independent facts) | UNCHANGED | all listed facts re-confirmed (`01` §4) |
| HC-ARC §2 (x86-64 reference behavior) | CHANGED (table size) | opcode table 325→572 (ZC-INS-01); SSE instruction execution now enabled by ZealOS kernel boot (ZC-INS-08); **no CPUID feature gating exists — `FXSAVE` runs unconditionally and `PopCount` is ungated (U4 resolved)**; calling convention, `interrupt`→IRET, `argpop`→`RET imm16`, register allocation, `noreg` try/catch — all unchanged (back ends 0-diff) |
| HC-ARC §3 (TempleOS kernel dependencies) | CHANGED (names/format) | kernel API renames (ZC-MOD-03); module format `TOSB`/`.BIN`→`ZXE`/`.ZXE` (ZC-MOD-01); `set_bits_table` removed (ZC-RT-01); logging `AdamLog`→`SysLog` (ZC-DIFF-12) |
| HC-ARC §4 (OS/platform) | CHANGED (platform) | ZealOS replaces TempleOS as the ZealC reference OS; both x86-64 |
| HC-STR-01 (`%Z`) | UNCHANGED | `StrPrint` diff = single `case 'o'` insertion (ZC-RT-02) |
| HC-STR-02 (`t` flag → truncate) | UNCHANGED (behavior) / CHANGED (macro name) | `PRTF_TRUNCATE`→`PRINTF_TRUNCATE`, same value 0x004 (ZC-DIFF-14) |
| HC-STR-03 (float formats `%e`/`%g`) | UNCHANGED | code identical |
| HC-STR-04 (`aux_fmt_num` `%h?n`/`%h-3n`) | UNCHANGED | code identical; ZealOS `Print.DD` documents more modes that already existed |
| (new) `%o` Bool | ZealC-ONLY | ZC-FMT-01 |

## 8. HolyC test cases T1–T23 under ZealC

**All 23 carry over unchanged** (Verified by inspection of each case against the
deltas): none of T1–T23 exercises the star limit, `0x`/`0b` literals, `#assert`
warning text, prefix-typecast error text, asm mnemonics, or module format.
T14 (postfix typecast) tests *valid* usage — unaffected by the message rewording.
T20 (`%Z`) behavior identical. T23 (switch with no matching case and no
`default:`) exercises `PrsSwitch`/`ICSwitch`, which are 0-diff (`01` §4) —
behavior identical in ZealC. New coverage for ZealC-specific behavior is in
`06-test-cases.md` (TZ-*).

## 9. New ZealC-only conformance requirements (ZC-*)

These have no HolyC counterpart and should be added to any ZealC conformance
suite. All Source-derived; none experimentally verified. The `ZC-*` IDs in this
section are conformance **requirement** IDs; the research **findings** use
`ZC-DIFF-*` (`02`), `ZC-INS-*` (`03`), and `ZC-MOD-*`/`ZC-RT-*` (`04`) — the
Ref column of each requirement names its finding.

- **ZC-LEX-01.** With `OPTf_DECIMAL_ONLY` set in `cc->opts`, `0x`/`0b` prefixes
  are not honored: `0xFF` lexes as `TK_I64(0)` followed by identifier `FF`
  (prefix character consumed); with the option clear (default), behavior is
  HC-LEX-12/13. (`Lex.ZC`:617–661; ZC-DIFF-03.)
- **ZC-LEX-02.** `OPTf_NO_FLOATS` has no observable effect (declared, unreferenced).
  (`KernelA.HH`:1730; ZC-DIFF-04.)
- **ZC-TYP-01.** Maximum pointer depth in a declarator is **3** stars; a 4th star
  raises `"Too many *'s at "` (`KernelA.HH`:949; `ParseVar.ZC`:341,365;
  ZC-DIFF-01).
- **ZC-INT-01.** With ZealOS kernel headers, `PopCount(I64)` is available as an
  `_intern` builtin counting set bits; a source call compiles to a direct
  `IC_POPCNT` (0xB9) — not a call, not a math-template op (gate
  `ParseExp.ZC`:476 excludes it; emission `ParseExp.ZC`:644–645) — and
  `OptPass789A.ZC`:943–947 emits `POPCNT`-class bytes
  (`KernelB.HH`:18; `CompilerA.HH`:237; `CInit.ZC`:212; ZC-DIFF-06, U1).
  ⚠ execution requires POPCNT-capable CPU; no in-tree kernel code calls it, so
  kernel boot does not (U4/N-6).
- **ZC-ASM-01.** 16-bit push/pop mnemonics are `PUSHA`/`POPA`/`PUSHF`/`POPF`
  (16-bit forms) and `PUSHAD`/`POPAD`/`PUSHFD`/`POPDF` (32-bit);
  `PUSHAW`/`POPAW`/`PUSHFW`/`POPFW` are not recognized (`OpCodes.DD`:239–242,
  255–258; ZC-INS-01).
- **ZC-ASM-02.** The asm-block file-embedding keyword is `BINLOAD` (id 88), not
  `BINFILE`; default target extension remains `BIN` (`Asm.ZC`:1155,1262;
  ZC-INS-06).
- **ZC-ASM-03.** XMM register operands are 16 bytes (`ParseAsmArg`,
  `Asm.ZC`:79–81); XMM0–XMM15 register symbols exist (ZC-INS-02/03).
- **ZC-ASM-04.** For opcodes whose first byte is 0x66/0xF2/0xF3, XMM operands
  are restricted to XMM0–XMM7 / RAX–RDI (REX-extending those registers on such
  opcodes is not encoded) — documented tradeoff (`Asm.ZC`:1024–1028;
  ChangeLog.DD:177; ZC-INS-04).
- **ZC-MOD-01.** AOT output signature is `ZXE` ('ZXE'), extension `.ZXE`;
  `TOSB`/`.BIN` modules are rejected by the ZealOS loader (`KernelA.HH`:451;
  `KLoad.ZC`:224; ZC-MOD-01).
- **ZC-MOD-02.** Extension-less `#include "name"` resolves to `name.ZC`;
  DolDoc includes to `.DD`; project/map outputs to `.PRJ`/`.MAP` (no `.Z`
  suffixes) (`Lex.ZC`:845,1291; `CMain.ZC`:505,508; ZC-MOD-02).
- **ZC-FMT-01.** `"%o"` prints `True`/`False` via `ST_FALSE_TRUE`
  (`StrPrint.ZC`:442–446; `KDefine.ZC`:117–119; ZC-RT-02). In HolyC the same
  source **silently discards** the conversion: `%o` matches no case, control
  goes to the post-switch default label, no output/argument/error results
  (U5 trace; `"%o %o\n",1,0` prints `" \n"`).
- **ZC-DIAG-01.** Diagnostic *conditions* are the HolyC 82-message set; *text*
  uses expanded abbreviations and "ZealOS" where HolyC says "TempleOS"
  (ZC-DIFF-08). Warnings for `#assert` failure and unnecessary parentheses
  include file:line links (ZC-DIFF-09/10).

## 10. Removed-in-ZealC summary (HolyC-observable, absent in ZealC)

| HolyC capability | ZealC status | Ref |
|---|---|---|
| `PUSHAW`/`POPAW`/`PUSHFW`/`POPFW` mnemonics | renamed (not merely removed) | ZC-INS-01 |
| `BINFILE` asm keyword | renamed → `BINLOAD` | ZC-INS-06 |
| `CH_SHIFT_SPACE` define + 0x1F→space lexer rewrite | removed (`CH_SHIFT_ESC` 0x1C survives) | ZC-DIFF-05 |
| `set_bits_table` kernel global and `BCnt()` (ChangeLog's "BCount" is a misspelling) | removed; `PopCount()` replaces (`rev_bits_table` survives) | ZC-RT-01, U9 |
| `.Z` compressed file suffixes | removed concept | ZC-MOD-02 |
| `ICClassPut` hang-on-corruption | replaced by report-and-continue (a fix, not a loss) | ZC-DIFF-11 |
| 4-star pointer declarations | now an error | ZC-DIFF-01 |

Everything else HolyC-observable remains, per §1–§6.
