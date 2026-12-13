# 02 — Language and Compiler-Behavior Differences (ZC-DIFF catalog)

Genuine ZealC-vs-HolyC differences in language semantics, lexer, diagnostics, and
compiler behavior. Compiler-internal renames with no observable effect are
catalogued in `01-lineage-and-renames.md`; assembler/opcode changes in
`03-inline-asm-opcodes.md`; module/runtime changes in `04-module-format-and-runtime.md`.
Classification tags: **[LANGUAGE]** observable in HolyC/ZealC source semantics;
**[INLINE-ASM]** observable in `asm{}` blocks / OpCodes.DD; **[COMPILER-INTERNAL]**;
**[DIAGNOSTIC]**; **[OS/RUNTIME]**; **[ARCH]**.

## ZC-DIFF-01 — Pointer-star limit 4 → 3  [LANGUAGE]

- HolyC: `#define PTR_STARS_NUM 4` — `TempleOS/Kernel/KernelA.HH`:775.
- ZealC: `#define PTR_STARS_NUM 3` — `ZealOS/src/Kernel/KernelA.HH`:949.
- Both trees enforce it identically in structure:
  `if (++ptr_stars_count > PTR_STARS_NUM) LexExcept("Too many *'s at ")`
  (`ParseVar.ZC`:341, 365 ↔ `PrsVar.HC`:306, 327; field renamed
  `ptr_stars_cnt`→`ptr_stars_count`).
- **Observable effect:** `I64 ****p;` (4 stars) compiles in HolyC, raises
  `"Too many *'s at "` in ZealC. 3 stars is the maximum in ZealC, 4 in HolyC.
- Provenance: ZealOS era, ChangeLog.DD:58 (11/02/22 20:26:55) "Lowered
  PTR_STARS_NUM from 4 to 3."
- Conformance: amends `HC-TYP-06` (`../holyc/conformance/02-types.md`:37–45).
- Related defensive path: `ICClassPut` threshold also moved from hardcoded `>4`
  to `> PTR_STARS_NUM` (see ZC-DIFF-11).
- Evidence: Source-derived (definitions + check sites read directly); behavior
  expectation Source-derived. Test case TZ-01.

## ZC-DIFF-02 — `OPTf_*` option values renumbered; one rename  [COMPILER-INTERNAL]

- HolyC uses sparse hex bit positions: `OPTf_ECHO 0x00, OPTf_TRACE 0x01,
  OPTf_WARN_UNUSED_VAR 0x10, OPTf_WARN_PAREN 0x11, OPTf_WARN_DUP_TYPES 0x12,
  OPTf_WARN_HEADER_MISMATCH 0x13, OPTf_EXTERNS_TO_IMPORTS 0x20,
  OPTf_KEEP_PRIVATE 0x21, OPTf_NO_REG_VAR 0x22, OPTf_GLBLS_ON_DATA_HEAP 0x23,
  OPTf_NO_BUILTIN_CONST 0x24, OPTf_USE_IMM64 0x25`
  (`TempleOS/Kernel/KernelA.HH`:1546–1558).
- ZealC renumbers sequentially 0–11 and renames
  `OPTf_GLBLS_ON_DATA_HEAP`→`OPTf_GLOBALS_ON_DATA_HEAP` (9)
  (`ZealOS/src/Kernel/KernelA.HH`:1716–1728). Comment wording expanded
  ("funs, not stmts"→"functions, not statements").
- **Observable effect:** none for source using the symbolic names (definitions
  and uses are in-tree). Out-of-tree code hardcoding numeric option values, or
  spelling `OPTf_GLBLS_ON_DATA_HEAP`, breaks. `OPTF_*` mask macros exist only for
  `OPTF_ECHO` in both trees (`KernelA.HH`:1560 / :1732).
- Provenance: ZenithOS era (part of the abbreviation-expansion wave; not
  separately ChangeLog-timestamped).
- Evidence: Source-derived (Verified by define-table compare).

## ZC-DIFF-03 — `OPTf_DECIMAL_ONLY`: new enforced lexer option  [LANGUAGE, conditional]

- Defined: `OPTf_DECIMAL_ONLY 12 //Only allow decimal numbers (no 0x or 0b
  prefixed numbers)` — `ZealOS/src/Kernel/KernelA.HH`:1729. No HolyC counterpart.
- Enforced in the number lexer: after reading a leading `0`, the hex (`X`) and
  binary (`B`) branches execute only `if (!Bt(&cc->opts, OPTf_DECIMAL_ONLY))`
  (`ZealOS/src/Compiler/Lex.ZC`:617–661).
- **Exact fallback behavior (Source-derived trace of `Lex.ZC`:617–677):** with
  the option set, `0xFF` lexes as: `ch='X'` is consumed by the lookahead, the
  hex branch is skipped, the decimal loop sees `'X'` (not a digit, not `.`/`e`/`E`)
  and takes `lex_is_int` → token `TK_I64` value **0**; the next token then starts
  at the character *after* the consumed `x/X`, i.e. identifier `FF`. So
  `0xFF` becomes `0 FF` — two tokens, with the prefix character swallowed.
  Same for `0b…` → `0` + remainder. No dedicated error message is raised at the
  literal; the resulting parse error depends on context.
- Known consumer: `cc->opts |= 1 << OPTf_DECIMAL_ONLY` in
  `ZealOS/src/Home/Net/Protocols/Sockets.ZC`:151 (the only in-tree setter found).
  Default is **off** — standard HolyC literal syntax is unaffected unless a
  program opts in.
- Provenance: Zenith era, ChangeLog.DD:460 (03/19/20 01:51:36).
- Conformance: qualifies `HC-LEX-12`/`HC-LEX-13` (hex/binary literals become
  conditional). Test case TZ-06.
- Evidence: Source-derived (code path read line-by-line); tokenization trace
  Inferred from that code (not executed).

## ZC-DIFF-04 — `OPTf_NO_FLOATS`: declared, never enforced  [COMPILER-INTERNAL, dead]

- `OPTf_NO_FLOATS 13 //No floating point numbers allowed` —
  `ZealOS/src/Kernel/KernelA.HH`:1730.
- **Zero references** anywhere in `ZealOS/src` outside the define (Verified by
  whole-tree grep, `*.ZC`/`*.HH`). The float-literal lexer paths
  (`Lex.ZC`:666–700 region, `lex_float_start`) are not gated by it.
- **Observable effect:** none — setting the option changes nothing; `F64`
  literals remain legal. Treat as a placeholder/dead option, not a language
  feature. (Contrast ZC-DIFF-03, which is enforced.)
- Evidence: Source-derived + Verified (absence proven by grep); the "dead"
  classification is Inferred from the absence of any consumer.

## ZC-DIFF-05 — `CH_SHIFT_SPACE` (0x1F) handling removed  [LANGUAGE, edge]

- HolyC: `#define CH_SHIFT_SPACE 0x1F` (`TempleOS/Kernel/KernelA.HH`:3456);
  `LexGetChar` rewrites every returned 0x1F to 0x20 at its `lgc_done` label
  (`TempleOS/Compiler/Lex.HC`:255–256: `if (cc->last_U16==CH_SHIFT_SPACE)
  cc->last_U16=CH_SPACE;`). Because the rewrite sits in `LexGetChar`, it applies
  to **every** character the lexer reads, including characters inside string
  literals.
- ZealC: `CH_SHIFT_SPACE` has **zero occurrences** in `ZealOS/src` (Verified by
  grep); `Lex.ZC`'s `lgc_done` has no conversion; the one HolyC consumer in
  `StrPrint.HC`:99 (`if (ch>=CH_SHIFT_SPACE && ch!=0x7F)` raw-escape printing)
  became `if (ch >= CH_SPACE && ch != 0x7F)` (`StrPrint.ZC`:120). Refinement
  (audit pass): the neighbouring `CH_SHIFT_ESC` (0x1C) **survives** in ZealOS
  (`KernelA.HH`:4275) — only the 0x1F define and its rewrite were removed.
- **Observable effects:**
  1. A raw 0x1F byte inside a string literal is preserved as 0x1F in ZealC,
     becomes 0x20 in HolyC.
  2. In the escape-rendering path, byte 0x1F prints raw in HolyC but is rendered
     `\x1F` in ZealC.
  3. Outside strings, 0x1F remains whitespace in both (identical
     `char_bmp_white_space` = `{0x80002600,1,…}` includes bit 31;
     `StrA.HC`:356–360 ↔ `StrA.ZC`:345–349), so tokenization is unaffected.
- Context: HolyC practice embedded 0x1F in source for "spaces in quotes" because
  of a Spaces-to-Tabs tool (`TempleOS/Doc/GuideLines.DD`:89); that practice has
  no ZealC equivalent.
- Provenance: ZenithOS era (part of the define-cleanup wave; not separately
  timestamped).
- Evidence: Source-derived; effect (1) Inferred from the `lgc_done` placement
  (test case TZ-19 is design-only, needs a compiler to confirm).

## ZC-DIFF-06 — `PopCount()` intrinsic and `IC_POPCNT`  [LANGUAGE, kernel-header-dependent]

- New IC opcode: `#define IC_POPCNT 0xB9` and `IC_ICS_NUM` moved 0xB9→0xBA
  (`ZealOS/src/Compiler/CompilerA.HH`:237–238; HolyC's `IC_ICS_NUM` is 0xB9 at
  `CompilerA.HH`:237). No HolyC counterpart (Verified: no `POPCNT`/`PopCount`
  anywhere in TempleOS).
- Declaration: `public _intern IC_POPCNT I64 PopCount(I64 bit_field_val);
  //Count number of set bits in number.` — `ZealOS/src/Kernel/KernelB.HH`:18.
- Back-end support (all ZealOS):
  - constant folding via kernel `PopCount` — `OptPass012.ZC`:1165–1175;
  - optimizer passes carry it — `OptPass3.ZC`:504, `OptPass4.ZC`:726;
  - emission — `OptPass789A.ZC`:943–947: `ICMov` into RAX, then
    `ICU16(tmpi, 0xF348);` + `ICU32(tmpi, 0xC0B80F48); // POPCNT U64 RAX, U64 RAX`.
    `ICU16/ICU32` store little-endian natively (`BackLib.ZC`:35–50), so the
    emitted bytes are `48 F3 48 0F B8 C0` — functionally `F3`+`REX.W`+`POPCNT
    RAX,RAX` but with a redundant leading REX byte and non-canonical prefix
    order (canonical would be `F3 48 0F B8 C0`). Hardware equivalence is
    **Inferred**, not verified — flagged in `07-unresolved.md` U4.
- **Trigger path (Inferred, mechanism Source-derived):** there is no
  parser-specific handling of `PopCount` (zero references in `ParseExp.ZC`/
  `ParseLib.ZC` — Verified by grep). It binds through the standard `_intern`
  mechanism: the declaration's `exe_addr` is the IC code via `PRS0__INTERN`
  (`ParseStatement.ZC`:273–278 ↔ `PrsStmt.HC`:246–252, mechanism unchanged —
  `01` §4), and calls to internal functions emit the IC op instead of a call
  (HolyC corpus `../holyc/08-compile-time-execution.md`, `_intern` coverage).
  The end-to-end claim "source call `PopCount(x)` emits `IC_POPCNT`" is
  therefore Inferred from two verified halves. See U1.
- Provenance: Zenith 1.0, ChangeLog.DD:573 (02/19/20 21:46:17): "Added POPCNT
  instruction and PopCount() compiler intrinsic, to replace BCount() and the
  set_bits_table." (`BCount` is absent from the TempleOS repo; `set_bits_table`
  removal is covered in `04` §4.)
- **x86-64 dependency ⚠:** executing `POPCNT` requires SSE4.2/POPCNT-capable
  hardware; the *assembly* of the intrinsic is architecture-independent compiler
  behavior, but any expectation about running it is arch-bound. Also note
  ZealOS's kernel enables only `CR4.OSFXSR` at boot (`03` §8) — POPCNT support
  beyond FXSAVE/XRSTOR state is not addressed by that bit alone.
- Conformance: new kernel-header-provided builtin; not part of language-core
  conformance (availability depends on including the ZealOS kernel headers).
  Test case TZ-08.
- Evidence: definitions/emission Source-derived (line-cited); trigger path
  Inferred; byte-sequence decoding Inferred.

## ZC-DIFF-07 — `KW_DFT` → `KW_DEFAULT` (macro only)  [COMPILER-INTERNAL]

- `KW_DFT` (id 24) → `KW_DEFAULT` (id 24): `TempleOS/Compiler/CompilerA.HH`:263–264
  ↔ `ZealOS/src/Compiler/CompilerA.HH`:263–264. The **source keyword spelling
  `default` is unchanged** (`KEYWORD default 24` in both `OpCodes.DD`).
- This corrects a possible misreading from the HolyC corpus era: `dft` was never
  a source spelling; the conformance specs were already updated
  (`../holyc/conformance/04-statements.md` HC-STM-05/10/11).
- Evidence: Source-derived (Verified by keyword-table compare, `01` §5).

## ZC-DIFF-08 — Diagnostic message wording; same 82 conditions  [DIAGNOSTIC]

- **The error *condition* set is identical:** both trees raise exactly 82 unique
  `LexExcept` messages, in 1:1 correspondence after normalizing abbreviations
  (Verified: sorted unique-message extract + `comm`; catalogs also preserved as
  `/tmp/err_tos.txt`, `/tmp/err_zeal.txt` during the session).
- Deltas are wording expansions only: `fun`→`function`, `sym`→`symbol`,
  `cnt`→`count`, `ptr`→`pointer`, `stmt`→`statement`, `fwd`→`forward`,
  `Glbls`→`global`, `inst`→`instruction`, `Blk`→`block`, `Externs`→`externs`,
  `Args`→`args`, `val`→`value`.
- One substantive string change: `"Use TempleOS postfix typecasting at "` →
  `"Use ZealOS postfix typecasting at "` (the postfix-typecast diagnostic;
  cf. `HC-TYP-22`).
- **Conformance impact:** `HC-ERR-*` conditions and `../holyc/conformance/06-errors.md`
  carry over 1:1, but any test asserting *exact message text* must use the ZealC
  wording. Example pairs (HolyC → ZealC):
  - `"Expecting '(' or '[' at "` — identical spelling in both
    (`PrsStmt.HC`:589,592 ↔ `ParseStatement.ZC`:660,663).
  - `"Too many *'s at "` — identical spelling; only the *limit* changed (ZC-DIFF-01).
  - `"switch range error at "`, `"Duplicate case at "` — identical
    (`ParseStatement.ZC`:877–891).
  - `"Expecting label with underscore at "` (`_extern`/`_import`) — identical
    (`PrsStmt.HC`:252,267 ↔ `ParseStatement.ZC` same messages).
- Evidence: Verified (catalog comparison); examples Source-derived.

## ZC-DIFF-09 — `#assert` failure warning gains file:line  [DIAGNOSTIC]

- HolyC: `LexWarn(cc,"Assert Failed ");` — `TempleOS/Compiler/Lex.HC`:1029
  (no location beyond the compiler's standard warning prefix).
- ZealC: `PrintWarn("Assert Failed at "); PutFileLink(cc->lex_include_stack->
  full_name,, cc->lex_include_stack->line_num); '\n';` —
  `ZealOS/src/Compiler/Lex.ZC`:1268–1271. `LexWarn` itself was renamed
  `PrintWarn` (`CExcept.HC`:65 ↔ `CExcept.ZC`:75; externed
  `src/Kernel/KernelC.HH`:104).
- Provenance: ZealOS era, ChangeLog.DD:244 (08/04/21 14:29:24).
- Conformance: qualifies `HC-LEX-28` (`#assert`) and `HC-ERR-02` (warnings).
  Test case TZ-11.
- Evidence: Source-derived.

## ZC-DIFF-10 — Parenthesis warning: wording + location  [DIAGNOSTIC]

- HolyC: `LexWarn(cc,"Unnecessary parenthesis ");` — `TempleOS/Compiler/CExcept.HC`:110–115.
- ZealC: `PrintWarn("Unnecessary parentheses at "); PutFileLink(...); '\n';`
  — `ZealOS/src/Compiler/CExcept.ZC`:127–134. Note singular→plural **and**
  added file:line. Gated by the same `OPTf_WARN_PAREN` bit and the same
  `LFSF_DEFINE` suppression in both.
- Evidence: Source-derived.

## ZC-DIFF-11 — `ICClassPut`: compiler hang replaced by report-and-continue  [COMPILER-INTERNAL / DIAGNOSTIC]

- HolyC: on `c->ptr_stars_cnt>4`, prints `put_class ptrcnt=%d` then
  `while (TRUE) Yield;` — an **infinite hang** (`TempleOS/Compiler/CExcept.HC`:117–126,
  with a `//TODO:` comment).
- ZealC: on `c->ptr_stars_count > PTR_STARS_NUM`, prints `put_class ptrcount=%d`
  and calls `Debug("put_class ptrcount = 0x", ...)` then **falls through and
  continues** (`ZealOS/src/Compiler/CExcept.ZC`:136–158). A second defensive
  branch (`str==NULL`) also reports via `PrintErr`/`Debug` instead of hanging.
- Observable effect: only on an internal-invariant violation (the parser already
  rejects excess stars, so normal sources never reach it); a HolyC-compiled
  malformed state hangs the compiler, a ZealC-compiled one reports and proceeds.
  This is a bug fix that changes observable compiler behavior.
- Evidence: Source-derived (both bodies read in full).

## ZC-DIFF-12 — `throw()` exception logging format  [OS/RUNTIME]

- HolyC: `AdamLog("Except:%c:%p:%p:%p:%p:%p:%p\n", ch, Fs->except_callers[0..7])`
  — `TempleOS/Kernel/KExcept.HC`:96–99. Format carries `%c` + **6** `%p`; 8 caller
  pointers are passed (extras unconsumed).
- ZealC: `SysLog("Except <0xA9> %c <0xA9> %p …>\n", ch, Fs->except_callers[0..7])`
  — `ZealOS/src/Kernel/KExcept.ZC`:99–101. Separator is byte **0xA9** padded
  with spaces (`20 a9 20`, verified by hexdump of the format string), `%c` +
  **6** `%p` (audit-pass correction: an earlier draft said 7); the same 8
  arguments are passed, 2 unconsumed — the argument lists are identical.
  `PutExcept` likewise prints **6** `%P` in both trees (Verified:
  `grep -o "%P" | wc -l` = 6 each).
- Exception *semantics* are unchanged: same `throw(I64 ch=0, Bool no_log=FALSE)`,
  same `except_ch`/`except_callers`/`except_rbp` state, same `TestExcept`/
  `TakeExcept` unwalk (`TASK_EXCEPT_CALLERS 8` both, `KernelA.HH`:3256 / :4077);
  `GetRBP/SetRBP`→`RBPGet/RBPSet`, `QueRem`→`QueueRemove` are kernel-API renames
  (`04` §3). try/catch *language* behavior is covered by the `ParseStatement`
  0-diff (`01` §4).
- Evidence: Source-derived; 0xA9 separator Verified by hexdump.

## ZC-DIFF-13 — Core language invariance (the dominant negative result)  [LANGUAGE]

See `01` §4 for the file-level evidence. Highlighted carry-forwards (all
re-confirmed at ZealOS citations during this pass):

| HolyC fact (HC ref) | ZealC status |
|---|---|
| No short-circuit `&&`/`||`/`^^` (HC-EXP-16a) | **Unchanged** — `BackB` 0-diff |
| No ternary `?:` | **Unchanged** — `ParseExp` 0-diff |
| No `continue` | **Unchanged** |
| `do..while` requires `;` (HC-STM-03) | **Unchanged** |
| `switch`/sub-switch syntax (`end:` mandatory only to close a `start:` group — HC-STM-05 audit-corrected; bare-case switches need none, `Demo/NullCase.HC`); `default` keyword; `[`or`(`; range clamp; dup-case error (HC-STM-05…11, 05a) | **Unchanged** (`ParseStatement.ZC`:660–663, 877–891) |
| Packed classes; one base class max; `lastclass` (HC-TYP-08/09/16) | **Unchanged** — `ParseVar` 0-diff |
| Postfix typecasting only; `"Use ZealOS postfix typecasting at "` (HC-TYP-22) | **Unchanged** mechanism; message reworded (ZC-DIFF-08) |
| `argpop` callee-pops via `RET imm16`; `noargpop` (HC-FUN-06) | **Unchanged** — back ends 0-diff |
| No `main()`; no preprocessor pass (lexer-resolved `#` directives) | **Unchanged** — `Lex` directive paths 0-diff except ZC-DIFF-03/05/09 |
| Nested `/* */` comments; unterminated → silent EOF (HC-LEX-06) | **Unchanged** (`Lex.ZC` nesting logic identical) |
| `1.` = float 1.0; `1..5` = `1` + `..`; empty `''` = 0 (HC-LEX-15/18/21) | **Unchanged** |
| No F32 (`RT_F32`/`RT_UF32` "Not implemented"/"Fictitious") (HC-TYP-03) | **Unchanged** — same defines/comments (`KernelA.HH`:1747–1748) |
| Chained comparisons AND-ed via `IC_PUSH_CMP` | **Unchanged** |
| `sizeof`/`offset` multi-level access; `$$=expr` layout (HC-TYP-11/18) | **Unchanged** |
| `#exe`/`StreamExePrint` compile-time execution | **Unchanged** (byte-identical after strip) |

**Conformance consequence:** `../holyc/conformance/03-expressions.md`,
`04-statements.md`, `05-functions.md` apply to ZealC verbatim (except message
wording, ZC-DIFF-08); `02-types.md` applies except the star limit (ZC-DIFF-01);
`01-lexical.md` applies except LEX-12/13 conditionality (ZC-DIFF-03) and the 0x1F
edge (ZC-DIFF-05).

## ZC-DIFF-14 — `PRTF_*` → `PRINTF_*` format-flag macros  [OS/RUNTIME]

- Identical values 0x001–0x800; renames: `PRTF_AUX_FMT_NUM`→`PRINTF_AUX_FORMAT_NUM`,
  `PRTF_NEG_AUX_FMT_NUM`→`PRINTF_NEG_AUX_FORMAT_NUM`, rest `PRTF_`→`PRINTF_`
  (`TempleOS/Kernel/KernelA.HH`:3869–3880 ↔ `ZealOS/src/Kernel/KernelA.HH`:4621–4632).
- Observable only to source referencing the macros (kernel-internal API).
- The `%n`/`%e`/`%g`/`%h?n`-style auxiliary-number formatting logic itself is
  **unchanged** — the normalized `StrPrint` diff contains exactly one insertion
  (`case 'o'`, see `04` §5) and zero deletions (Verified).
- Evidence: Source-derived; invariance Verified by normalized diff.

## ZC-DIFF-15 — Diagnostic type-name tables: `STK`→`STACK`, `ST_FSTK_REGS`→`ST_FSTACK_REGS`  [DIAGNOSTIC]

- `ST_TY_TYPES` member `STK` → `STACK` (used by `%Z`-style type-name rendering in
  IC diagnostics); `ST_FSTK_REGS` → `ST_FSTACK_REGS` (define name).
  `CInit.HC`:236 region ↔ `CInit.ZC` same region.
- Observable in diagnostic text that interpolates register-type names.
- Evidence: Source-derived.

## ZC-DIFF-16 — IC-code renames (value-preserving)  [COMPILER-INTERNAL]

All values identical; names only (Verified by value-map compare,
`CompilerA.HH` both trees):

| HolyC | ZealC | Value |
|---|---|---|
| `IC_GET_RAX`/`IC_SET_RAX` | `IC_RAX_GET`/`IC_RAX_SET` | 0x6F/0x70 |
| `IC_GET_RBP`/`IC_SET_RBP` | `IC_RBP_GET`/`IC_RBP_SET` | (same values) |
| `IC_GET_RSP`/`IC_SET_RSP` | `IC_RSP_GET`/`IC_RSP_SET` | (same values) |
| `IC_GET_RFLAGS`/`IC_SET_RFLAGS` | `IC_RFLAGS_GET`/`IC_RFLAGS_SET` | (same values) |
| `IC_HEAP_GLBL` | `IC_HEAP_GLOBAL` | 0x0F |
| `IC_HOLYC_TYPECAST` | `IC_POSTFIX_TYPECAST` | 0x1F (ChangeLog :128, 12/11/21) |
| `IC_QUE_*` | `IC_QUEUE_*` | (same values) |
| `InvlPg` → `InvalidatePage` (`_intern` fn) | | `KernelB.HH`:284 ↔ :238 |
| `glbl_asm_undef_hash` | `global_asm_undef_hash` | struct field; init logic restructured but semantically identical (`Asm.HC` ↔ `Asm.ZC` undef-hash save/restore) |

`IC_ADD_RSP`/`IC_ADD_RSP1` (0x55/0x56) unchanged. IC codes are not user-source
syntax; the only user-observable IC name is via `_intern` declarations (ZC-DIFF-06).
