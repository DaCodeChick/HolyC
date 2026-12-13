# 05 — Statements

## 5.1 Overview

**Verified** (`Doc/HolyC.DD`): there is no `continue` statement — use `goto`.
There is no `else if` sugar — `else` can only be the final `else` of an `if`.

## 5.2 Blocks and statements

**Verified** (`Compiler/PrsStmt.HC` lines ~880–900):
- A block is `{ stmts }`.
- A statement can be a block, an expression, a keyword-led statement, or a label.
- Statements are separated by `;` (the parser skips `;` and continues).

## 5.3 `if` / `else`

**Source-derived** (`Compiler/PrsStmt.HC`, `PrsIf()`, lines ~459–485):
```
if (expr) stmt
```
- `if` requires `(`, an expression, `)`, and a single statement (the body).
- `else` is optional.
- `if`/`else` is not chained with `else if` — the body can contain another `if`.
- Verified (`PrsIf()`): the `else` is handled by a label and a `JMP`, and the `if`
  body is guarded by a branch-to-zero.

## 5.4 `while`

**Source-derived** (`Compiler/PrsStmt.HC`, `PrsWhile()`, lines ~486–505):
```
while (expr) stmt
```
- The body is a single statement (or block).

## 5.5 `do` / `while`

**Source-derived** (`Compiler/PrsStmt.HC`, `PrsDoWhile()`, lines ~506–528):
```
do stmt while (expr);
```
- The body is a single statement.

## 5.6 `for`

**Source-derived** (`Compiler/PrsStmt.HC`, `PrsFor()`, lines ~529–577):
```
for (init; cond; update) stmt
```
- `init` is a statement (typically an assignment).
- `cond` is an expression.
- `update` is a statement (typically an assignment or `++`).
- The update is compiled into a temporary code block that is appended after the
  body (verified by the `COCPush`/`COCPopNoFree`/`COCAppend` sequence).
- `break` and `goto` out of a `for` jump to the `lb_done` label.

## 5.7 `switch`

**Source-derived** (`Compiler/PrsStmt.HC`, `PrsSwitch()`, lines ~578–790):

### 5.7.1 Syntax
```
switch (expr) {
  case value: ... break;
  case value1...value2: ... break;
  case: ... break;      // null case: one plus prev case
  default: ... break;
  start: ... end:       // sub-switch
}
```

### 5.7.2 Null cases
**Verified** (`Doc/HolyC.DD`; `Demo/NullCase.HC`):
"A no case number causes next higher int case in switch stmts."
```
case: "Zero\n";	break;	// starts at zero
case: "One\n";	break;	// one plus prev case
case 10: "Ten\n";	break;
case: "Eleven\n";	break;	// one plus prev case
```

### 5.7.3 Case ranges
**Verified** (`Doc/HolyC.DD`): "Allows ranges like `case 4...7:` in switch stmts."
```
case 4...7: "Four to Seven\n";	break;
```

### 5.7.4 Sub-switch
**Verified** (`Doc/HolyC.DD`; `Demo/SubSwitch.HC`):
"Switch statements can be nestled with a single switch expression! This is known as a
'sub_switch' statement. `start`/`end` are used to group cases. Don't goto out of, throw
an exception out of, or return out of the start front porch area."
```
switch (i) {
  case 0: "Zero ";	break;
  start:
    "[";
    case 1: "One";	break;
    case 3: "Three";break;
    case 5: "Five";	break;
  end:
    "] ";
    break;
}
```

### 5.7.5 Unbound switch
**Verified** (`Doc/HolyC.DD`): "if you know a switch stmt will not exceed the lowest or
highest case values. `switch []` is a little faster because it doesn't check."
```
switch [expr] { ... }
```

### 5.7.6 Jump table
**Verified** (`Doc/HolyC.DD`): "switch stmts always use a jump table. Don't use them
with cases with really big, sparse ranges."
- The jump table is allocated in `CCodeMisc` (`CMT_JMP_TABLE`).
- The `range` is `hi - lo + 1` and must be `0 < range <= 0xFFFF`.
- `lo` is clamped to 0 if `0 < lo <= 16` (verified in `PrsSwitch()` line ~767).

### 5.7.7 Default case
**Source-derived** (`Compiler/PrsStmt.HC`, `PrsSwitch` :578–789; refined by the
ZealC-audit pass, cross-ref `../zealc/07-unresolved.md` U5):
- `default:` is optional. The keyword spelling is `default` (`Compiler/OpCodes.DD` `KEYWORD default 24`; the C macro is `KW_DFT`, but `dft` is **not** an accepted keyword spelling).
- If no default case is found, the default label `lb_dft` is emitted **after the whole switch body** — :764–765 `if (!dft_found) ICAdd(cc,IC_LABEL,lb_dft,0);`, executed after the parse loop consumed the closing `}` (:748–752).
- The jump table is pre-filled with the default label for every value in `[lo,hi]` (:773 `MemSetI64(jmp_table,lb_dft,range);`); matched cases overwrite their slots, and a second case for an already-filled slot raises `"Duplicate case at "` (:777–784).
- **Observable behavior when nothing matches:** `ICSwitch` (`BackC.HC`:602–758) emits, for the bounded form, `CMP value,hi; JAE lb_dft` (rel8 `0x73` or rel32 `0F 83`, :649–667) and a computed jump through the table — so an unmatched in-range value (empty slot) or an out-of-range value transfers control to `lb_dft`, i.e. execution resumes immediately after the `switch` statement. This is well-defined, not undefined: e.g. an unmatched `StrPrint` conversion character is silently discarded with no argument consumed (`Kernel/StrPrint.HC`:323 switch has no `default:`; literal path :870–871).
- Multiple `default:` labels are tolerated (each emits `IC_LABEL lb_dft`, :725); a `default:` after cases inserts a fall-through guard jump (:720–723, HC-STM-11).

## 5.8 `goto`

**Source-derived** (`Compiler/PrsStmt.HC` lines ~1120–1140):
- `goto label;` — jumps to the label.
- A label is a `TK_IDENT` followed by `:` (or `::` — no, `::` is for asm exports).
- A goto label must not match a global scope object's name (`Doc/Quirks.DD`).
- Goto labels are stored in the `coc.coc_next_misc` linked list (`CMT_GOTO_LABEL`).

## 5.9 `return`

**Source-derived** (`Compiler/PrsStmt.HC` lines ~1090–1120):
- `return [expr];` — returns the expression's value (or nothing if no expr and the
  function's return class has size 0).
- Inside a `try` block, `return` calls `SysUntry()` to unwind the exception handler.
- Verified: `if (try_cnt) { for (i=0;i<try_cnt;i++) { ... IC_CALL SysUntry ... } }`

## 5.10 `break`

**Source-derived** (`Compiler/PrsStmt.HC` lines ~1140–1150):
- `break;` — jumps to the enclosing loop's `lb_break` label.
- `break` is not allowed outside of a loop (`LexExcept("'break' not allowed\n")`).

## 5.11 `no_warn`

**Source-derived** (`Compiler/PrsStmt.HC`, `PrsNoWarn()`, lines ~791–805):
- `no_warn var1, var2, ...;` — suppresses the unused-var warning for the listed vars.

## 5.12 `lock{}`

**Source-derived** (`Compiler/PrsStmt.HC` lines ~930–940):
- `lock { stmts }` — applies `LOCK` asm prefixes to the code inside.
- The `lock` keyword increments `cc->lock_cnt` and then decrements it after the body.

**Verified** (`Doc/HolyC.DD`): "lock{} can be used to apply asm LOCK prefixes to code
for safe multicore read-modify-write accesses. The code bracked with have LOCK asm
prefix's applied to relevant insts within. It's a little shoddy."

## 5.13 `try` / `catch`

**Source-derived** (`Compiler/PrsStmt.HC`, `PrsTryBlk()`, lines ~830–880):
- `try { stmts } catch { stmts }` — try/catch.
- The try block is wrapped with a `SysTry()` call that pushes an exception handler
  onto the task's exception stack.
- The catch block is called if the try block throws.
- The `Fs->catch_except` variable is set to TRUE inside the catch block to terminate
  the search for a handler (the exception is considered caught).
- See [09-exceptions-reflection.md](09-exceptions-reflection.md) for details.

## 5.14 `asm { ... }`

**Source-derived** (`Compiler/PrsStmt.HC` lines ~920–940):
- `asm { ... }` — an asm block inside a HolyC function.
- The asm block is compiled separately via `CmpJoin(cc,CMPF_ASM_BLK)` and the result
  is inserted as an `IC_ASM` intermediate code.
- See [10-assembly.md](10-assembly.md) for details.

## 5.15 Labeled statements

**Source-derived** (`Compiler/PrsStmt.HC` lines ~1190–1200):
- A label is a `TK_IDENT` followed by `:` (or `::` — no, `::` is for asm exports).
- A label is stored in `coc.coc_next_misc` as `CMT_GOTO_LABEL`.
- A goto label must not match a global scope object's name.

## 5.16 Undocumented behaviors

- `lock{}` is "a little shoddy" — it applies `LOCK` prefixes to *relevant* instructions
  within the block (not every instruction).
- The `start`/`end` sub-switch feature requires the `start:` and `end:` labels;
  goto/return/exception out of the `start` front-porch area is forbidden.
- The `switch` `lo` is clamped to 0 if `0 < lo <= 16` — this is undocumented and appears
  to be an optimization to make the jump table denser.
