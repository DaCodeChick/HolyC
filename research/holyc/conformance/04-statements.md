# HC-STM — Statement Conformance

Source of truth: `Compiler/PrsStmt.HC` (revision `c26482b`).
All Source-derived unless noted.

## 1. Statement forms

The statement parser (`PrsStmt`, `Compiler/PrsStmt.HC`) recognizes exactly:

| Form | Requirement |
|------|-------------|
| `{ stmts }` block | balanced braces |
| expression stmt `expr;` | terminating `;` (`"Missing ';' at"`) |
| `if (expr) stmt [else stmt]` | `(`…`)` required (:464, :469) |
| `while (expr) stmt` | `(`…`)` required (:490, :497) |
| `do stmt while (expr);` | trailing `;` **required** (:525 `"Missing ';' at"`) |
| `for (init; test; incr) stmt` | all three sections; `;` between (:535–557) |
| `switch (expr) { cases } end:` | `end` keyword + `:` required (:757, :761) |
| `try { } catch { }` | `catch` required after `try` block (:895 `"Missing 'catch' at"`) |
| `throw(expr)` | function-call form, ≤8-char argument |
| `lock { }` … `unlock` | `lock{}`/`}` pair; nesting counted (`cc->lock_cnt++`/`--`, :964–969) |
| `asm { }` / `asm { } end` | in-function or global asm blocks |
| `label: stmt` | goto label definition |
| `goto label;` | label must exist (:1190 duplicate; `PrsLib.HC`:225 undefined) |
| `return [expr];` | expression only inside a function (:1091 `"Not in fun.  Can't return a val "`) |
| `break;` | only inside loop/switch (:1136 `"'break' not allowed\n"`) |
| `nowarn vars...;` | suppresses unused warnings (:796–801) |
| `decl stmt` | variable declarations interleaved with statements |

- **HC-STM-01.** A statement is one of the forms above. There is no `continue`
  statement (`Doc/HolyC.DD`); `goto` is the conforming alternative.
- **HC-STM-02.** `if`/`while`/`for` bodies are single statements — a block
  `{...}` is the conforming multi-statement body. Dangling-`else` binds to the
  nearest `if` (standard).
- **HC-STM-03.** `do ... while (expr);` **requires** the trailing semicolon;
  omission raises `"Missing ';' at"` (`Compiler/PrsStmt.HC`:525).
- **HC-STM-04.** `for` has three sections `for (s1; s2; s3) body`; each section may
  be empty; `s1` is parsed as a statement, `s2` as an expression terminated by `;`
  (:546), `s3` as an optional statement before `)` (:557).

## 2. `switch` / `case` / `dft` / `end`

- **HC-STM-05.** Syntax: `switch (expr) { case C: stmts case lo..hi: ... default: ... }
  end:`. The `end` keyword and its `:` are **mandatory** (:757 `"Missing 'end' at"`,
  :761 `"Expecting ':' at"`). The default-case keyword spelling is `default`
  (`Compiler/OpCodes.DD` `KEYWORD default 24`); `dft` is only the C-macro
  abbreviation (`KW_DFT`) and is not accepted source spelling.
- **HC-STM-06.** Case labels: `case <const>:`, `case <const>..<const>:`, or a bare
  `case:` which continues from the previous case value plus one (first bare case
  starts at 0) — `Demo/NullCase.HC` documents exactly this: "If no number for the
  case, it uses one plus prev case number."
- **HC-STM-07.** Ranges: if `k_start > k_end` the bounds are swapped (:704–705
  `SwapI64`). Out-of-range or duplicate cases are errors: `"switch range error at "`
  (:771), `"Duplicate case at "` (:780).
- **HC-STM-08.** Jump-table constraint: after clamping, the case span must satisfy
  `0 < hi-lo+1 <= 0xFFFF` (:771). A single jump table is allocated — sparse ranges
  are discouraged (`Doc/Quirks.DD`).
- **HC-STM-09.** `lo` in `1..16` is clamped to `0` (`if (0<lo<=16) lo=0;`, :767–768)
  so small positive ranges share the default-target table region.
- **HC-STM-10.** `default:` is optional; if absent, a label for the default
  target is emitted after the table (:769–770 `if (!dft_found)
  ICAdd(cc,IC_LABEL,lb_dft,0)`). Multiple `default:` labels are tolerated (each
  emits the same target).
- **HC-STM-11.** Fall-through is allowed; a `default:` after cases inserts a
  forward jump so fall-through into `default` does not occur (:721–724).

## 3. `try` / `catch` / `throw`

- **HC-STM-12.** `try { } catch { }`: both blocks required (:895). `try` calls the
  handler function via `IC_CALL`/`IC_CALL_IMPORT` with a 16-byte arg-pop fixup
  (`IC_ADD_RSP1`/`IC_ADD_RSP` 16, :871–873).
- **HC-STM-13.** Inside a `try` block, local variables are forced out of registers
  (`CCF_NO_REG_OPT` set for the duration — source TODO: "Currently no reg vars in
  funs with try/catch", `Compiler/PrsStmt.HC` ~852). The `interrupt` function flag
  is **not** set by try/catch.
- **HC-STM-14.** `throw(expr)`: a function with an argument of 8 bytes or less;
  the message is visible in `catch` via `Fs->except_ch` (`Doc/HolyC.DD`:~229;
  `Kernel/KExcept.HC` ~84–114). Setting `Fs->catch_except=TRUE` inside a handler
  terminates handler search.
- **HC-STM-15.** `goto` out of a `try{}` block is prohibited by convention
  (`Doc/Quirks.DD`: "Don't do a goto out of a try{}").  Reference-implementation
  note; the language does not define the behavior.

## 4. `lock{}`

- **HC-STM-16.** `lock{ ... }` increments `cc->lock_cnt` on entry and decrements on
  the closing `}` (:964–969). While the count is nonzero, the backend applies LOCK
  prefixes to relevant RMW instructions. Doc: "It's a little shoddy"
  (`Doc/HolyC.DD`) — applicability to every instruction is not guaranteed; only
  "relevant insts" are prefixed.

## 5. `asm` blocks

- **HC-STM-17.** In-function `asm { }` and global asm blocks are supported.
  Constraints enforced: `ORG` not allowed in fun asm blocks (:950), only one `ORG`
  (:952), `ORG` must be at the beginning (:954), `ALIGN` not allowed in fun asm
  blocks (:959), `ALIGN` must be a power of two (:963), max `ALIGN` is 8 in JIT
  mode (:965 `"In JIT mode, max ALIGN is 8"`), `break` not allowed in asm
  (:1136 region), no global labels in fun asm (:1198 `"No global labels at"`).
- **HC-STM-18.** Outside a function, `"Not allowed in fun"` (:994) guards
  global-only statements; system-symbol and type declarations (`$`-prefixed and
  typed global asm syms) raise `"Expecting system sym at "` / `"Expecting type at "`
  (:1001–1059).

## 6. Labels and `goto`

- **HC-STM-19.** A duplicate goto label raises `"Duplicate goto label at "`
  (:1190); an undefined label raises `"Undefined goto label at "`
  (`Compiler/PrsLib.HC`:225). A label name must not match a global-scope object
  name (`Doc/Quirks.DD` — reference limitation).
- **HC-STM-19a.** The `_extern`/`_import` underscore-prefix keywords bind a HolyC
  definition to an asm symbol / mark an AOT import; using them without the
  underscore-required function-statement flags raises
  `"Expecting label with underscore at "` (:252, :267 — the message text is
  misleading; it concerns the `_`-prefixed extern/import forms, not goto labels).
  `_import` outside AOT mode raises `"import not needed at "` (:270).

## 7. Declarations as statements

- **HC-STM-20.** Declarations may appear interleaved with statements (no
  declarations-only-at-top rule). Globals: `"No local glbl exports"` (:region) and
  `"Can't init glbl var on data heap in AOT module"` (:338) guard AOT constraints.
- **HC-STM-21.** `extern` declarations: an `import`-flagged extern that is never
  used raises `"import not needed at "` (:270, :315); `"Illegal fwd ref at "`
  (`PrsExp.HC`:839) guards forward references; a class may be forward-referenced
  with `extern` but only pointer references are valid (`Doc/Quirks.DD`).