# 06 — Comparative Test Cases (TZ-*)

Minimal test cases contrasting HolyC (TempleOS `c26482b`) and ZealC (ZealOS
`15c29eb`). **Nothing here was executed** — every expected result is
**Source-derived** (cited) or **Inferred** (reasoning stated). ⚠ marks
x86-64-hardware-dependent expectations (execution, not assembly). Companion to
`../holyc/conformance/08-test-cases.md` (T1–T23), which carry over unchanged to
ZealC per `05-conformance-impact.md` §8.

Format per case: purpose → minimal source/harness → expected result per
language → citations → evidence tag.

---

## Group A — Changed behavior

### TZ-01 — Pointer star limit (ZC-TYP-01; amends HC-TYP-06)

```
I64 ***p;    // 3 stars
I64 ****p;   // 4 stars
```

- HolyC: both declare. Limit is `>PTR_STARS_NUM(4)`
  (`TempleOS/Compiler/PrsVar.HC`:306; `KernelA.HH`:775). 4 stars → `ptr_stars_cnt==4`,
  not > 4 → OK.
- ZealC: `***p` declares; `****p` raises `LexExcept("Too many *'s at ")`
  (`ZealOS/src/Compiler/ParseVar.ZC`:341; `KernelA.HH`:949, limit 3).
- Evidence: Source-derived (check sites and defines read directly).

### TZ-02 — `PopCount` intrinsic (ZC-INT-01) ⚠

```
public _intern IC_POPCNT I64 PopCount(I64 bit_field_val);  // kernel decl, KernelB.HH:18
I64 n = PopCount(0xF);
"%d\n", n;
```

(with ZealOS kernel headers included; the declaration above is how the kernel
exposes it.)

- HolyC: no `PopCount` symbol exists anywhere in TempleOS (Verified by grep) →
  compile fails on the declaration/call (undefined symbol; `IC_POPCNT` also
  undefined).
- ZealC: `n == 4`. Constant-folded by `OptPass012.ZC`:1165–1175; non-constant
  operand emits `POPCNT`-class code (`OptPass789A.ZC`:943–947). ⚠ *Executing* the
  emitted code requires POPCNT-capable hardware; the numeric expectation `4`
  assumes correct execution.
- Trigger path (call → `IC_POPCNT`) is **Source-derived end to end** (audit
  pass, U1 resolved): `_intern` binding (`ParseStatement.ZC`:273–278) →
  math-template gate `ParseExp.ZC`:476 excludes `IC_POPCNT` 0xB9 (appended
  after `IC_ATAN` 0xB8; `CompilerA.HH`:237; table entry `CInit.ZC`:212) →
  direct emission `ICAdd(cc, tmpf->exe_addr, …)` for `Ff_INTERNAL` symbols
  (`ParseExp.ZC`:644–645).
- Evidence: Source-derived (folding/emission sites; complete call-site trace);
  execution result still unverified (⚠).

### TZ-03 — `OPTf_DECIMAL_ONLY` hex rejection (ZC-LEX-01)

Harness-level (no CLI switch exists — Verified: `CMain.ZC` has no decimal-only
flag; the only in-tree consumer uses `Lex` as a library,
`ZealOS/src/Home/Net/Protocols/Sockets.ZC`:148–152):

```
CCompCtrl *cc = CompCtrlNew(StrNew("0xFF"));
cc->opts |= 1 << OPTf_DECIMAL_ONLY;
I64 tk;
while (tk = Lex(cc)) { /* collect tokens */ }
```

- ZealC expected tokens: `TK_I64(0)`, then `TK_IDENT("FF")`. Trace: `0` read;
  lookahead consumes `x`→`'X'`; hex branch skipped (`Lex.ZC`:620 gate); decimal
  loop sees `'X'` → `lex_is_int` (`Lex.ZC`:662–676) returns `TK_I64(0)`; next
  `Lex` starts after the consumed `x` → identifier `FF`. No dedicated error at
  the literal.
- HolyC: option does not exist; `0xFF` → `TK_I64(255)` (HC-LEX-12).
- Evidence: Source-derived for HolyC; **Inferred** for the ZealC token trace
  (line-by-line code reading, not executed). The prefix-character-swallowing
  behavior (`0xFF` → `0` + `FF`, not `0` + `xFF`) follows from `ch =
  ToUpper(LexCharGet(cc))` at `Lex.ZC`:619 consuming the prefix before the gate.

### TZ-04 — `OPTf_DECIMAL_ONLY` default-off (ZC-LEX-01 corollary)

```
I64 x = 0xFF;   // plain source, no opts manipulation
"%x\n", x;
```

- Both languages: `x == 255`, prints `ff`. In ZealC the option defaults clear
  (no setter outside Sockets.ZC — Verified by grep), so the hex branch runs
  (`Lex.ZC`:620–641).
- Evidence: Source-derived.

### TZ-05 — `OPTf_NO_FLOATS` is dead (ZC-LEX-02)

```
cc->opts |= 1 << OPTf_NO_FLOATS;   // any harness
F64 f = 1.5;
```

- ZealC: **no effect** — `F64 f = 1.5;` lexes/parses normally. The option has
  zero references outside its define (`KernelA.HH`:1730; Verified by whole-tree
  grep).
- HolyC: option does not exist.
- Evidence: Verified (absence); Source-derived (float paths ungated).

### TZ-06 — 16-bit push/pop mnemonics (ZC-ASM-01) ⚠

```
asm {
  pushf      // flags
  popf
}
```
and
```
asm {
  pushaw     // HolyC-only mnemonic
}
```

- `pushf`/`popf`: HolyC — unknown opcode (no `PUSHF`/`POPF` in
  `TempleOS/Compiler/OpCodes.DD`; Verified by `comm`); ZealC — assembles
  `PUSHF 0x9C,16` / `POPF 0x9D,16` (`OpCodes.DD`:241,257). ⚠ execution is
  x86-64 host behavior (flag manipulation; PF/IF semantics per x86).
- `pushaw`: HolyC — assembles `PUSHAW 0x60,16` (`OpCodes.DD`:231); ZealC —
  unknown opcode (renamed `PUSHA`, `OpCodes.DD`:239).
- Error text for an unknown asm mnemonic: both trees share the same asm-resolve
  diagnostics (`AsmResolve` 0-diff; `01` §4).
- Evidence: Source-derived; table membership Verified.

### TZ-07 — `BINLOAD` vs `BINFILE` (ZC-ASM-02)

```
asm {
  BINLOAD "somestring";   // embed file bytes (default ext .BIN)
}
```

- ZealC: `AKW_BINLOAD` (88) → `ParseBinLoad` (`Asm.ZC`:1155,1262–1263);
  `BINFILE` → unknown keyword.
- HolyC: `BINFILE "somestring";` → `PrsBinFile` (`Asm.HC`:888,987); `BINLOAD`
  → unknown keyword.
- Both: default extension `BIN` (`Asm.HC`:894 ↔ `Asm.ZC`:1155); both expect a
  string token (`"Expecting string at "` otherwise).
- Evidence: Source-derived.

### TZ-08 — XMM operand size and XMM8–15 (ZC-ASM-03/04) ⚠

```
asm {
  movaps XMM8, XMM9     // hypothetical; use any SSE op accepting XMM reg XMM8
}
```

(conceptual — actual opcode names per ZealOS table, e.g. `ADDSD`
`OpCodes.DD`:351.)

- HolyC: `XMM8` symbol does not exist (only XMM0–7, `OpCodes.DD` 8 `^XMM XMM`
  lines; Verified) → unknown register; and XMM operands were 8-byte placeholders
  in a "Not implemented" arg-type path (`KernelA.HH`:1951–1956; `Asm.HC`:76–82).
- ZealC: `XMM8`–`XMM15` exist (`OpCodes.DD`:139,146); XMM operands size 16
  (`Asm.ZC`:79–81). **But** if the chosen opcode's first byte is 0x66/0xF2/0xF3,
  XMM8–15 cannot be encoded (SSE kludge, `Asm.ZC`:1024–1028; ChangeLog.DD:177):
  such opcodes are limited to XMM0–7/RAX–RDI. Opcodes without those prefixes
  (e.g. plain `0F 28` MOVAPS-range) may use XMM8–15 — exact per-opcode behavior
  **Inferred** from the guard, not enumerated.
- ⚠ execution requires SSE-capable CPU + OSFXSR (ZealOS sets it,
  `KStart64.ZC`:7; TempleOS does not, `KStart64.HC`:43–46).
- Evidence: Source-derived (symbols, sizing, guard); Inferred (per-opcode
  XMM8–15 acceptance).

### TZ-09 — `%o` Bool format (ZC-FMT-01)

```
"%o %o\n", 1, 0;
```

(with ZealOS kernel, which defines `ST_FALSE_TRUE` = `"False\0True"`,
`KDefine.ZC`:117–119.)

- ZealC: prints `True False` (`StrPrint.ZC`:442–446: `DefineSub(ToBool(arg),
  "ST_FALSE_TRUE")`).
- HolyC: `%o` matches no case in the format switch (`StrPrint.HC`:323+, no
  `default:` — Verified by grep). **Resolved behavior (audit pass, U5):** the
  conversion is **silently discarded** — `switch (*fmt++)` consumes the `o`
  (:323), no case matches, the jump-table slot / out-of-range path transfers
  control to the default label emitted **after the whole switch**
  (`PrsStmt.HC`:764–765; table pre-filled with it, :773; `ICSwitch` JAE/table,
  `BackC.HC`:649–667 — both 0-diff, so the mechanism is ZealC-identical); the
  format loop resumes at the literal path (`StrPrint.HC`:870–871). No output is
  produced for the conversion, **no argument is consumed**, and no error/throw
  occurs. Expected HolyC output: `" \n"` (the literal space between the two
  conversions plus the newline). The flag-peek switch (`switch (*fmt)`, :272,
  `default: goto sp_arg;` :317–318) does not consume the conversion character
  first.
- Evidence: Source-derived (ZealC); Source-derived trace (HolyC) — not
  executed.

### TZ-10 — Module format and extensions (ZC-MOD-01/02)

- Compile a trivial module AOT in each tree:
  - HolyC: output `name.BIN.Z`... precisely: `ExtDft(out_name,"BIN.Z")`
    (`CMain.HC`:553) → `name.BIN.Z`; header signature `'TOSB'`
    (`KernelA.HH`:383); loader accepts only `BIN_SIGNATURE_VAL` (`KLoad.HC`:196).
  - ZealC: output `name.ZXE` (`CMain.ZC`:643); signature `'ZXE'`
    (`KernelA.HH`:451); loader accepts only `ZXE_SIGNATURE_VAL`
    (`KLoad.ZC`:224).
- Cross-load: a HolyC `.BIN.Z` presented to the ZealOS loader fails the
  signature check, and vice versa (Source-derived from the two check sites).
- `#include "Foo"` (no extension): HolyC → `Foo.HC.Z` (`Lex.HC`:701);
  ZealC → `Foo.ZC` (`Lex.ZC`:845).
- Evidence: Source-derived (all sites line-cited).

### TZ-11 — `#assert` failure warning (ZC-DIAG)

```
#assert 1 == 2
```

- HolyC: warning text `"Assert Failed "` (`Lex.HC`:1029) — no added location
  beyond the standard warning prefix.
- ZealC: `"Assert Failed at "` + `PutFileLink(file, line)` + newline
  (`Lex.ZC`:1268–1271) — exact include-stack file and line.
- Both: compilation continues or fails per the shared `#assert` semantics
  (HC-LEX-28; condition unchanged).
- Evidence: Source-derived.

### TZ-12 — Parenthesis warning (ZC-DIAG)

```
I64 x = (1+2)*3;   // with OPTf_WARN_PAREN set
```

- HolyC: `"Unnecessary parenthesis "` (`CExcept.HC`:110–115), singular.
- ZealC: `"Unnecessary parentheses at "` + file:line (`CExcept.ZC`:127–134),
  plural. Same `OPTf_WARN_PAREN` gate and same `LFSF_DEFINE` suppression in both.
- Evidence: Source-derived.

---

## Group B — Invariance controls (identical expected results in both languages)

These exist to *pin* the negative results: if a ZealC implementation ever
diverges here, the 0-diff claims in `01` §4 are violated.

### TZ-13 — No short-circuit evaluation (HC-EXP-16a)

```
U0 f(I64 *n) { ++*n; return 0; }   // returns false
I64 n = 0;
I64 x = n=0, f(&n) && f(&n);       // conceptually: false && false
```

Cleaner form:

```
I64 cnt;
U0 side(I64 v) { ++cnt; return v; }
cnt = 0;
side(0) && side(0);
"%d\n", cnt;
```

- Both: `cnt == 2` — both sides evaluated (`BackB.HC`:30–100 ↔ `BackB.ZC`
  identical; `IC_PUSH_CMP` AND-ing, no branch skip).
- Evidence: Source-derived (0-diff verified).

### TZ-14 — No ternary operator (HC-EXP-17 family)

```
I64 x = 1 ? 2 : 3;
```

- Both: parse error (no `?:` form exists; `ParseExp`/`PrsExp` 0-diff). Exact
  message is whatever the shared expression parser produces for `?` in that
  position — identical in both trees.
- Evidence: Source-derived (absence verified by 0-diff).

### TZ-15 — `do..while` requires semicolon (HC-STM-03)

```
do i++; while (i < 3)    // missing ;
```

- Both: error at the missing `;` (statement parser identical).
- Evidence: Source-derived.

### TZ-16 — switch shape (HC-STM-05…11, 05a)

```
switch (x) {
  case 1: 'a';
  case: 'b';              // bare case = prev+1
  default: 'd';
}                         // legal: bare switch needs no end:
```

- Both: a bare-case switch without `end:` **compiles** (audit-pass correction —
  an earlier revision of this test expected `"Missing 'end' at "` here; that is
  wrong: `Demo/NullCase.HC` ships without `end:`, and the parser's `}` branch
  (`PrsStmt.HC`:748–752) ends a group-less switch legally). The error
  `"Missing 'end' at "` (`PrsStmt.HC`:757 ↔ `ParseStatement.ZC` same message)
  fires only when a `start:` sub-switch group is left open at the `}`:
  `switch (x) { start: case 1: 'a'; }` → compile error in both trees.
- Bare `case:` auto-numbers (`Demo/NullCase.HC` semantics, unchanged);
  `default` keyword id 24 both.
- Evidence: Source-derived.

### TZ-17 — Nested block comments (HC-LEX-06a)

```
/* outer /* inner */ still comment */ I64 x = 1;
/* unterminated /* deeper
```

- Both: nesting supported (depth counter); first line compiles; unterminated
  block comment runs to silent EOF (no error) in both (`Lex.HC` ~1090–1145 ↔
  `Lex.ZC` identical logic).
- Evidence: Source-derived.

### TZ-18 — Postfix typecast + error message (HC-TYP-22; ZC-DIAG-08)

```
F64 d = 3.7;
I64 a = d(I64);      // valid: a == 3
I64 b = (I64)d;      // invalid prefix form
```

- Valid form: identical behavior both (⚠ float→int truncation is reference
  backend behavior; T14 carries over).
- Prefix form error message: HolyC `"Use TempleOS postfix typecasting at "` ↔
  ZealC `"Use ZealOS postfix typecasting at "` — the only substantively reworded
  diagnostic in the 82-message catalog (ZC-DIFF-08).
- Evidence: Source-derived.

### TZ-19 — Raw 0x1F byte inside a string literal (ZC-DIFF-05)

Source file containing a literal 0x1F byte within a string:

```
"ab\x1Fcd"   // written as a raw byte, not an escape
```

- HolyC: `LexGetChar` rewrites 0x1F→0x20 at `lgc_done` (`Lex.HC`:255–256), so
  the string *contents* become `"ab cd"` (space).
- ZealC: no rewrite exists; contents preserve byte 0x1F.
- Observable via `"%s"` byte compare or `sizeof`-equal strings differing at
  index 2. **Design-only**: crafting raw 0x1F source bytes and running both
  compilers is future work; expectation Inferred from the `lgc_done` placement
  (it is in `LexGetChar`, which the string scanner uses).
- Evidence: Inferred (from Source-derived code placement).

### TZ-20 — Chained comparison (HC-EXP family)

```
I64 b = 1 < 2 < 3;
```

- Both: `(1<2) < 3` → `1 < 3` → `b == 1`... precisely: `1<2` yields 1 (true),
  then `1 < 3` yields 1 → `b == 1`. Comparison results AND-ed via `IC_PUSH_CMP`
  with no short-circuit (BackB identical).
- Evidence: Source-derived.

---

## Group C — Diagnostic-catalog invariance

### TZ-21 — Error condition set identity

- Claim (Verified): both trees contain exactly 82 unique `LexExcept` message
  strings; after abbreviation normalization (`fun`→`function`, `cnt`→`count`,
  `sym`→`symbol`, `ptr`→`pointer`, `stmt`→`statement`, `fwd`→`forward`,
  `Glbls`→`global`, `inst`→`instruction`, `Blk`→`block`, `Externs`→`externs`,
  `Args`→`args`, `val`→`value`) they correspond 1:1 — no condition added, none
  removed. Sole substantive text change: `"Use TempleOS postfix typecasting at "`
  → `"Use ZealOS postfix typecasting at "`.
- Test method (for a future implementation): extract message literals from both
  trees, normalize, set-compare; assert equality of sets.
- Evidence: Verified (mechanical comparison; method in README).

### TZ-22 — Table identity spot checks

- `KEYWORD` 48 entries identical (incl. `default 24`); `ASM_KEYWORD` 25 entries
  identical except `BINFILE 88`→`BINLOAD 88`; `TK_*` 44 identical name→value;
  `PREC_*`/`binary_ops`/`internal_types_table` identical. (All Verified by set/
  value comparison; `01` §5.)
- A ZealC conformance suite should assert these tables verbatim; any drift is a
  language change, not a refactor.
