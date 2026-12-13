# 01 — Lineage, Provenance, and Renames

Evidence tags per `README.md`. All citations are `repo/path:lines` unless noted.

## 1. Fork chain (Source-derived from `ZealOS/src/Doc/ChangeLog.DD`)

The ZealOS ChangeLog is continuous and newest-first (1047 lines), covering TempleOS
history (from 4.07, 06/02/16 at the file tail) through the present:

| Era | Marker (ChangeLog.DD line) | Date | Key events |
|---|---|---|---|
| TempleOS | tail entries | …–03/21/17 | TempleOS 4.07 … 5.03; `TempleOS/Doc/ChgLog.DD` ends at the same horizon; note: "Terry removed his changelog. Changes made by him after 4/30/17 are not documented." |
| ZenithOS (untimestamped, pre-1.0) | separator at :651 — "Start of Zenith Development. Changes up until version 1.0 are not timestamped." | ~2017–02/2020 | `TempleOS→ZenithOS`, `HolyC→CosmiC`, `.HC→.CC`; cumulative rename list at :600–648 |
| Zenith 1.0 | :573–575, :651 | 02/19/20 21:46:17 | `POPCNT`/`PopCount()` added; opcode renames `PUSHFW/POPFW/PUSHAW/POPAW → PUSHF/POPF/PUSHA/POPA`; KStart64 enables SSE execution (:565) |
| Zenith post-1.0 | :511, :460 | 02/23/20; 03/19/20 | XMM8–XMM15 added to OpCodes.DD; `OPTf_DECIMAL_ONLY` added |
| **ZealOS fork** | :340 — "Forked ZealOS from ZenithOS. Version number 2.01 --> 0.01." | 07/01/21 19:04:09 | — |
| ZealOS | :244, :187, :176–177, :126, :96–99, :58, :2 | 08/04/21 → 03/22/23 | Lex assert line numbers; SSE assembler integration; `CosmiC→ZealC` + `.CC→.ZC`; `.BIN→.ZXE` + `BINFILE→BINLOAD`; `PTR_STARS_NUM` 4→3; version 2.03 |

**Common ancestor.** The TempleOS repo snapshot is *V5.03 Nightly* (repo commit
`c26482bb`, content per `Doc/ChgLog.DD` horizon 03/21/17). ZenithOS development
began after TempleOS 5.03 and before 02/19/20. The exact fork base revision is not
determinable from the available trees (no ZenithOS repo) — **Unresolved U7**.
Everything in this research is therefore a *two-generation* delta:
TempleOS 5.03 → ZenithOS/CosmiC → ZealOS/ZealC.

**Language naming history:** HolyC (TempleOS) → CosmiC (ZenithOS) → ZealC (ZealOS);
file extensions `.HC` → `.CC` → `.ZC`; compiler names `Cmp`/`Compiler` unchanged in
spirit but files renamed `Prs*`→`Parse*` etc. in the Zenith era.

## 2. Era attribution of every finding in this research

Attribution method: nearest preceding `----MM/DD/YY----` date marker in
`ChangeLog.DD` (Verified by awk pass), or membership in the cumulative Zenith
rename list (:600–648) for untimestamped renames.

| Finding | Era | ChangeLog evidence |
|---|---|---|
| `Prs*`→`Parse*`, `Que*`→`Queue*`, `HolyC`→`CosmiC`, `.HC`→`.CC`, `MEM_DFT_STK`→`MEM_DEFAULT_STACK`, `Lst*`→`List*`, `Chk`→`Check`, `Ins`→`Insert`, `Glbls`→`Globals`, `Stmt`→`Statement`, `InvlPg`→`InvalidatePage`, … | ZenithOS (pre-1.0) | cumulative list :600–648 |
| `PUSHAW/POPAW/PUSHFW/POPFW` → `PUSHA/POPA/PUSHF/POPF` | Zenith 1.0 (02/19/20) | :574 |
| `POPCNT` opcode + `PopCount()` intrinsic (replaces `BCount()`/`set_bits_table`) | Zenith 1.0 (02/19/20) | :573 |
| KStart64 sets `CR4f_OSFXSR` ("Enabled the execution of SSE instructions… No actual SSE implementation in assembler yet, however.") | Zenith 1.0 (02/19/20) | :565 |
| XMM8–XMM15 in OpCodes.DD | Zenith (02/23/20) | :511 |
| `OPTf_DECIMAL_ONLY` | Zenith (03/19/20) | :460 |
| Lex assert-failure warning gains exact line number | ZealOS (08/04/21) | :244 |
| SSE integration into assembler (arg opcodes, ≤4-byte instructions first; documented "Current bugs") | ZealOS (10/07/21) | :187 |
| "Added almost all SSE instructions to OpCodes.DD"; 0x66-prefix unassembly fix + duplicate-REX prevention with XMM0–7/RAX–RDI tradeoff; `CInst` opcode size 4→8 | ZealOS (10/18/21) | :174–177 |
| `CosmiC→ZealC` rename (and `IC_HOLYC_TYPECAST`→`IC_POSTFIX_TYPECAST` etc. via `R()` list) | ZealOS (12/11/21) | :126–128 |
| `.BIN→.ZXE`, `CBinFile→CZXE`, `'TOSB'→'ZXE'`, `BINFILE→BINLOAD`, compression-suffix removal (`.Z`) | ZealOS (01/28/22) | :92–99 |
| `PTR_STARS_NUM` 4→3 | ZealOS (11/02/22) | :58 |
| version 2.03 (last ChangeLog entry) | ZealOS (03/22/23) | :2–3 |

## 3. Authoritative rename maps (Source-derived)

- **`ZealOS/src/System/Utils/ConversionScript.ZC`** — machine-readable map used by
  the porting tooling; covers `.HC→.ZC`, `MemCpy→MemCopy`, `MemCmp→MemCompare`,
  `StrCpy→StrCopy`, `StrCmp→StrCompare`, `StrICmp→StrICompare`, `StrNCmp→StrNCompare`,
  `BEqu→BEqual`, `LBEqu→LBEqual`, `ms→mouse`, `Snd→Sound`, `mp_cnt→mp_count`,
  `QueIns/QueInit/QueRem/QueDel→QueueInsert/QueueInit/QueueRemove/QueueDel`,
  `MsSet→MouseSet`, `UnusedStk→UnusedStack`, `word_lst→word_list`,
  `FileExtRem→FileExtRemove`, `cnts→counts`, `PostMsg→MessagePost`,
  `PostMsgWait→MessagePostWait`, `QSort→QuickSort`, `ScanMsg→MessageScan`,
  `Dsk→Disk`, `Drv→Drive`, `DrvRep→DriveRep`, `Drv2Let→Drive2Letter`,
  `LstSub→ListSub`, `LstMatch→ListMatch`, `DefineLstLoad→DefineListLoad`,
  `ExtDft→ExtDefault`, and more. **Any ZealC identifier difference not listed in
  a map like this should be suspected as a real change.**
- **ChangeLog.DD:600–648** — cumulative Zenith-era rename list (above).
- **ChangeLog.DD `R("old","new")` entries** (e.g. :96–99, :126–128) — per-release
  mechanical rename lists embedded in the ChangeLog.

## 4. Verified structural 0-diffs (negative results)

The following TempleOS↔ZealOS file pairs produced **zero** `[insert]`/`[delete]`
hunks after comment/whitespace stripping and rename normalization (Verified by
diff; method per README §Methodology). These are compiler refactoring, not
semantic change:

| TempleOS | ZealOS | Lines (TOS→Zeal) | Note |
|---|---|---|---|
| `Compiler/PrsExp.HC` | `src/Compiler/ParseExp.ZC` | 1178→1358 | expressions, sizeof/offset, typecasts |
| `Compiler/PrsStmt.HC` | `src/Compiler/ParseStatement.ZC` | 1222→1409 | statements, switch, try/catch, `_intern`/`_extern` |
| `Compiler/PrsVar.HC` | `src/Compiler/ParseVar.ZC` | 721→820 | declarations, classes, arrays |
| `Compiler/PrsLib.HC` | `src/Compiler/ParseLib.ZC` | — | library/include handling |
| `Compiler/PrsFun.HC` | `src/Compiler/ParseFunction.ZC` | — | function definitions |
| `Compiler/BackLib.HC` | `src/Compiler/BackLib.ZC` | — | IC helpers (`ICU16/24/32/64` identical, :35–56) |
| `Compiler/BackA.HC`, `BackB.HC`, `BackC.HC` | `src/Compiler/BackA.ZC`, `BackB.ZC`, `BackC.ZC` | — | code emission; **no-short-circuit booleans unchanged** (`BackB.HC`:30–100 ↔ `BackB.ZC` same region) |
| `Compiler/BackFA.HC`, `BackFB.HC` | `src/Compiler/BackFA.ZC`, `BackFB.ZC` | 607→761, 631→815 | back ends |
| `Compiler/CMisc.HC` | `src/Compiler/CMisc.ZC` | — | incl. `PassTrace` default mask |
| `Compiler/CHash.HC` | `src/Compiler/CHash.ZC` | — | hash tables |
| `Compiler/AsmLib.HC`, `AsmResolve.HC` | `src/Compiler/AsmLib.ZC`, `AsmResolve.ZC` | — | asm support libs |
| `Compiler/LexLib.HC`, `OptLib.HC` | `src/Compiler/LexLib.ZC`, `OptLib.ZC` | — | |
| `Compiler/CExts.HC` | `src/Compiler/CExterns.ZC` | — | |
| `Compiler/CompilerB.HH` | `src/Compiler/CompilerB.HH` | — | |
| `Compiler/Templates.HC` | `src/Compiler/Templates.ZC` | 512→512 | byte-identical after whitespace strip |
| `CMain.HC` `StreamExePrint` | `CMain.ZC` `StreamExePrint` | — | `#exe` compile-time printing path |

Consequences for conformance: every `HC-EXP-*`, `HC-STM-*`, `HC-FUN-*` requirement
in `../holyc/conformance/` carries over to ZealC **unchanged** except where
`05-conformance-impact.md` says otherwise. In particular (all re-confirmed at
ZealOS line numbers this pass):

- `&&`/`||`/`^^` do **not** short-circuit (no `IC_PUSH_CMP` skip logic in `BackB`).
- No ternary `?:`; no `continue`; `do..while` requires trailing `;`.
- `switch` accepts `(` or `[` (`ParseStatement.ZC`:660,663 "Expecting '(' or '[' at ");
  sub-switch clamp `if (0<lo<=16) lo=0;` and "switch range error at "/"Duplicate case at "
  unchanged (`ParseStatement.ZC`:877–891); default keyword spelled `default`
  (`KEYWORD default 24`, id identical in both `OpCodes.DD`).
- Nested `/* */` comments; `1.` lexes as float `1.0`; `1..5` = int `1` + `..`
  (`CCF_LAST_WAS_DOT` logic present verbatim in `Lex.ZC`:677–700 region).
- `_intern`/`_extern`/`_import` machinery unchanged (`ParseStatement.ZC`:273–278,
  1201–1207 ↔ `PrsStmt.HC`:246–252, 1055).
- try/catch parsing unchanged (forces `CCF_NO_REG_OPT`; does not set `interrupt`).

## 5. Verified identical tables (set/value comparisons)

| Table | Result | Method / citations |
|---|---|---|
| `TK_*` tokens | 44 each; names **and** values identical | normalized define comparison; earlier apparent diff was a grep artifact (`REGG_STK_TMP` contains `TK_TMP`) |
| `KEYWORD` (OpCodes.DD) | 48 each; spellings and numeric ids identical (incl. `default 24`) | `grep "^KEYWORD"` + sorted compare (Verified) |
| `ASM_KEYWORD` (OpCodes.DD) | 25 each; sole delta `BINFILE 88` → `BINLOAD 88` | sorted name compare (Verified) |
| `OPCODE` (OpCodes.DD) | 325 → 572 lines; **only** removals: `PUSHAW POPAW PUSHAW PUSHFW` (renames, §2); additions: ~247 SSE + `PUSHA/PUSHAD/PUSHF/PUSHFD/POPA/POPAD/POPF/POPDF` family | `comm -23`/`comm -13` on names (Verified) |
| XMM register defs (OpCodes.DD) | 8 (`XMM0–7`) → 16 (`XMM0–15`); `XMM8`:139, `XMM15`:146 ZealOS-only | `grep -c "^XMM XMM"` (Verified) |
| `RT_*` raw types | identical values incl. `RT_F32 12 //Not implemented`, `RT_UF32 13 //Not implemented, Fictitious` (`KernelA.HH`:1747–1748 Zeal ↔ TOS) | value-map compare |
| `IET_*`, `CCF_*`, `DOCT_*` | identical values; renames only: `CCF_PMT`→`CCF_PROMPT` (0x002), `DOCT_PMT`→`DOCT_PROMPT`, `DOCT_DFT_FOREGROUND/BACKGROUND`→`DOCT_DEFAULT_*`, `DOCT_LST`→`DOCT_LIST` | value-map compare |
| `PREC_*`/`ASSOCF_*` | identical (lower value = tighter binding; `` ` ``/`<<`/`>>` 0x10 tier) | value-map compare |
| `binary_ops`, `internal_types_table` (17 entries) | identical content | normalized compare |
| `ST_ARG_TYPES`, `ST_RAW_TYPES`, `ST_NATURAL_TYPES`, `ST_INT_SIZE_TYPES`, `ST_U8/U16/U32/U64_REGS` | content-identical (reformatted one-token-per-line in ZealOS) | normalized compare |
| `ST_XMM_REGS` | XMM0–7 → XMM0–15 (`CInit.HC`:225 → `CInit.ZC`) | source compare |
| `char_bmp_white_space` / `char_bmp_non_eol_white_space` | identical values `{0x80002600,1,…}` / `{0x80000200,1,…}` (`StrA.HC`:356–360 ↔ `StrA.ZC`:345–349) | source compare |
| `STR_LEN` | 144 both | source compare |
| `OPTF_*` mask macros | structure identical (`(1<<OPTf_X)`); only `OPTF_ECHO` mask defined in both (`KernelA.HH`:1560 / :1732) | source compare |
| `TASK_EXCEPT_CALLERS` | 8 both (`KernelA.HH`:3256 / :4077) | source compare |
| LexExcept catalog | **82 unique messages each; 1:1 correspondence** after abbreviation normalization | sorted unique extract + comm (Verified; wording deltas in `02` §8) |

## 6. The `ZealC.DD` framing claim vs. evidence

`ZealOS/src/Doc/ZealC.DD`:3 (Source-derived):

> "ZealC is a fork of HolyC. The only changes to Terry's HolyC compiler are
> reformatting, label renames, bugfixes, and additions. Little to no functionality
> is removed, and nothing is fundamentally altered. Code incompatibilities are
> usually due to Kernel, System, or user methods changing in name and/or
> functionality, rather than any differences in the Compiler."

Evaluation against this research:

- **"reformatting, label renames, bugfixes, and additions"** — strongly supported
  (§4, §5; the language core is semantically identical).
- **"Little to no functionality is removed"** — mostly supported, but there are
  concrete small removals: `PUSHAW/POPAW/PUSHFW/POPFW` mnemonics (renamed, §1),
  `BINFILE` asm keyword (renamed, `03` §7), `CH_SHIFT_SPACE` handling and define
  (removed, `02` §5), `set_bits_table` kernel global and `BCount()` (removed,
  `04` §4), compression suffixes (removed, `04` §2). None alters the *language
  core*; all are catalogued so "nothing removed" should not be read literally.
- **"nothing is fundamentally altered"** — supported for the language core;
  note the two genuine semantic deltas found: `PTR_STARS_NUM` 4→3 (`02` §1) and
  the `OPTf_*` renumbering + `OPTf_DECIMAL_ONLY` gate (`02` §2–3). Both are
  narrow, both are ChangeLog-documented.
- **"incompatibilities usually due to Kernel/System/user methods"** — supported:
  the largest incompatibility surface is the kernel-API rename map (`04` §3).

`ZealC.DD`:24 also repeats the HolyC fact "Function with no args, or just default
args can be called without parentheses" (cf. `HolyC.DD`:21) — doc-level continuity,
Source-derived.

## 7. File-layout deltas (context, Source-derived)

Compiler dir: TempleOS `Compiler/*.{HC,HH}` (31 `.HC`) ↔ ZealOS
`src/Compiler/*.{ZC,HH}` (35 `.ZC` + `Compiler.PRJ`, `CompilerA.HH`,
`CompilerB.HH`, `OpCodes.DD`, `Templates.ZC`). Shared defines:
`TempleOS/Kernel/KernelA.HH` (3907 lines) ↔ `ZealOS/src/Kernel/KernelA.HH` (4634).
`Compiler.PRJ` deltas are include-order-identical renames only
(`CExts→CExterns`, `CCmpGlbls→CCompGlobals`, `CUAsmGlbls→CUAsmGlobals`,
`PrsLib→ParseLib`, `PrsExp→ParseExp`, `PrsVar→ParseVar`,
`PrsStmt→ParseStatement` — note `#include"ParseStmt"`→`#include"ParseStatement"`);
`#include "Templates"` unchanged.
