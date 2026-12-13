# HC-ERR — Compile-Time Error Conditions

Catalog of the reference compiler's diagnostics. Source: `LexExcept`/
`SyntaxError` call sites across `Compiler/*.HC` (revision `c26482b`). 82 unique
`LexExcept` messages exist; the conformance-relevant ones are grouped below with
the condition that raises each. Exact wording matters for tool-compatible
diagnostics but is marked as reference-implementation behavior, not language.

## 1. Diagnostic mechanism

- **HC-ERR-01.** Lexical/syntactic/semantic errors are raised via
  `LexExcept(cc,"<message> ")` which appends the current line/column context
  (`Compiler/Lex.HC` `LexExcept`). Compilation continues where possible and
  aggregates `error_cnt`/`warning_cnt` (returned by `Cmp()`/`CmpBuf()`,
  `Compiler/CMain.HC` ~419–440).
- **HC-ERR-02.** Warnings share the mechanism (e.g. `ParenWarning`,
  `Compiler/PrsExp.HC` ~735–740); unused-local warnings are suppressible via
  `nowarn` (HC-STM table).

## 2. Lexical errors (HC-LEX cross-reference)

| Message | Condition |
|---------|-----------|
| `"Ident limited to STR_LEN chars at "` | identifier ≥ STR_LEN (`Compiler/Lex.HC`:476) |
| `"Char const limited to 8 chars at "` | char const > 8 chars (`Compiler/Lex.HC`:682) |

## 3. Expression errors

| Message | Condition | Source |
|---------|-----------|--------|
| `"Invalid lval at "` | assignment to non-lvalue | `PrsExp.HC`:206, 812 |
| `"Must be address, not value "` | `&` on non-addressable | `PrsExp.HC`:991 |
| `"Not array or ptr "` | array-ops on scalar | `PrsExp.HC`:1061, 1065 |
| `"Invalid class at "` | sizeof/offset on non-class/nonexistent type | `PrsExp.HC`:310, 320, 332, 359, 365 |
| `"Invalid member at "` | unknown class member | `PrsExp.HC`:336, 374, 998 |
| `"Size not defined at "` | sizeof of fun without debug info | `PrsExp.HC`:323 |
| `"Expecting '.' at "` | `offset()` without member | `PrsExp.HC`:370 |
| `"Use TempleOS postfix typecasting at "` | C-prefix cast `(Type)` form | `PrsExp.HC`:731 |
| `"Can't take addr of extern fun"` | `&ExternFun` | `PrsExp.HC`:636 |
| `"Illegal fwd ref at "` | forward reference violation | `PrsExp.HC`:839 |
| `"Missing header for Print() and PutChars() at "` | variadic-family call missing required header form | `PrsExp.HC`:397, 404 |
| `"Feature not implemented "` | reserved/unfinished constructs | `PrsExp.HC`:879; `PrsStmt.HC`:348 |

## 4. Statement errors

| Message | Condition | Source |
|---------|-----------|--------|
| `"Only one base class allowed at this time at "` | second base class | `PrsStmt.HC`:49 |
| `"Expecting label with underscore at "` | `_extern`/`_import` misused | `PrsStmt.HC`:252, 267 |
| `"import not needed at "` | `import` in JIT mode | `PrsStmt.HC`:270, 315 |
| `"Can't init glbl var on data heap in AOT module"` | data-heap global init in AOT | `PrsStmt.HC`:338 |
| `"switch range error at "` | case span > 0xFFFF or lo>hi | `PrsStmt.HC`:771 |
| `"Duplicate case at "` | repeated case value | `PrsStmt.HC`:780 |
| `"Missing 'end' at "` | switch without `end:` | `PrsStmt.HC`:757 |
| `"Missing 'catch' at"` | try without catch | `PrsStmt.HC`:895 |
| `"Missing header for SysTry() and SysUntry() at "` | kernel try helper misuse | `PrsStmt.HC`:850 |
| `"'break' not allowed\n"` | break outside loop/switch | `PrsStmt.HC`:1136 |
| `"Not in fun.  Can't return a val "` | return-with-value at file scope | `PrsStmt.HC`:1091 |
| `"Duplicate goto label at "` | duplicate label | `PrsStmt.HC`:1190 |
| `"No global labels at "` | global label in fun asm | `PrsStmt.HC`:1198 |
| `"Undefined goto label at "` | goto to missing label | `PrsLib.HC`:225 |
| `"Not allowed in fun"` | global-only stmt inside fun | `PrsStmt.HC`:994 |

## 5. Declaration errors

| Message | Condition | Source |
|---------|-----------|--------|
| `"No arrays in fun args at "` | array parameter | `PrsVar.HC`:257 |
| `"Invalid array size at "` | non-constant/invalid dimension | `PrsVar.HC`:263 |
| `"Too many *'s at "` | pointer depth limit | `PrsVar.HC`:307, 328 |
| `"Static unions are not implemented "` | `static union` | `PrsVar.HC`:541 |
| `"Expecting type at "` | unknown/missing type name (includes F32) | `PrsVar.HC`:477, 484; `PrsStmt.HC`:1008+ |
| `"Redefinition at "` | duplicate global definition | `PrsVar.HC` region |

## 6. Assembler-directive errors (asm blocks)

| Message | Condition | Source |
|---------|-----------|--------|
| `"ORG not allowed in fun asm blk"` | ORG in function asm | `PrsStmt.HC`:950 |
| `"Just one org allowed "` | second ORG | :952 |
| `"ORG must be at beginning "` | ORG not first | :954 |
| `"ALIGN not allowed in fun asm blk"` | ALIGN in function asm | :959 |
| `"ALIGN must be power of two at "` | non-power-of-two ALIGN | :963 |
| `"In JIT mode, max ALIGN is 8"` | ALIGN > 8 in JIT | :965 |

## 7. Compiler-internal errors (not user-facing conformance targets)

`"Compiler Optimization Error at "`, `"Compiler Parse Error at "`,
`"Missing IC hndlr"`-class internal faults (`OptPass789A.HC` ~1043) indicate
reference-implementation faults; a conforming implementation need not reproduce
them but must not accept input the reference rejects at Levels 0–2.

## 8. Line-number fidelity caveat

- **HC-ERR-03.** `Doc/Quirks.DD`: compiler error line numbers can be off with
  word-wrapped comment blocks; assembler error messages "are often off by a line
  and undefines are cryptic". Diagnostic *positions* are therefore not
  conformance targets; diagnostic *conditions* are.
