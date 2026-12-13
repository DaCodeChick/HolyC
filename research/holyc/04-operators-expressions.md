# 04 — Operators, precedence, expressions, and statements

## 4.1 Operator precedence

**Verified** (`Compiler/CInit.HC` lines ~287–312; `Compiler/CompilerA.HH` lines ~335–356):

| Precedence | Operators | Associativity |
|------------|-----------|---------------|
| `PREC_EXP` (0x10) | `` ` `` (power) | right |
| `PREC_EXP` (0x10) | `<<`, `>>` | left |
| `PREC_MUL` (0x14) | `*`, `/`, `%` | left |
| `PREC_AND` (0x18) | `&` | left (default) |
| `PREC_XOR` (0x1C) | `^` | left |
| `PREC_OR` (0x20) | `|` | left |
| `PREC_ADD` (0x24) | `+`, `-` | left |
| `PREC_CMP` (0x28) | `<`, `>`, `<=`, `>=` | left |
| `PREC_CMP2` (0x2C) | `==`, `!=` | left |
| `PREC_AND_AND` (0x30) | `&&` | left |
| `PREC_XOR_XOR` (0x34) | `^^` | left |
| `PREC_OR_OR` (0x38) | `\|\|` | left |
| `PREC_ASSIGN` (0x3C) | `=`, `<<=`, `>>=`, `*=`, `/=`, `%=`, `&=`, `\|=`, `^=`, `+=`, `-=` | right |

**Source-derived** (`Compiler/CInit.HC`):
- `` ` `` (power) is right-associative and shares precedence with `<<`/`>>`.
- `/`, `%`, `-` are left-associative (the `ASSOCF_LEFT` flag is set on `/`, `%`, `-`, `*` is not explicitly flagged — it uses the default, which is left-associative).
- `<`, `>`, `<=`, `>=`, `==`, `!=` are left-associative (the default).
- Assignment operators are right-associative.

**Verified** (`Doc/HolyC.DD`): "TempleOS operator precedence: ` ` `>>` `<<` / `*` `/` `%` / `&` / `^` / `|` / `+` `-` / `<` `>` `<=` `>=` / `==` `!=` / `&&` / `^^` / `||` / `=` `<<=` `>>=` `*=` `/=` `&=` `|=` `^=` `+=` `-=`."

Note the doc omits `%=` and `^^`'s position; `%=` is in the assign-op row (the doc list is abbreviated). **Verified** from `Compiler/CInit.HC` that `%=` is in the assign-op row.

## 4.2 Associativity

**Source-derived** (`Compiler/CompilerA.HH`):
```
#define ASSOCF_LEFT	1
#define ASSOCF_RIGHT	2
```
- `ASSOCF_LEFT` is set on `/`, `%`, `-` (and implicitly on `*`).
- `ASSOCF_RIGHT` is set on `` ` ``, `=`, and all assign-op operators.
- `<<` and `>>` share `PREC_EXP` and are left-associative.

## 4.3 Unary operators

**Source-derived** (`Compiler/PrsExp.HC` lines ~593–660):
- `~` — bitwise complement (`IC_COM`)
- `!` — logical NOT (`IC_NOT`)
- `-` — unary minus (`IC_UNARY_MINUS`)
- `*` — dereference (`IC_DEREF`)
- `&` — address-of (`IC_ADDR`)
- `++` — pre/post increment (`IC_PP_`, `IC__PP`)
- `--` — pre/post decrement (`IC_MM_`, `IC__MM`)

**Verified** (`Doc/HolyC.DD`): "There is no question-colon operator."

## 4.4 Postfix operators

**Source-derived** (`Compiler/PrsExp.HC` lines ~100–115):
- `++` — post-increment (`IC__PP`)
- `--` — post-decrement (`IC__MM`)
- `.` — member access (`.` in the class/union)
- `->` — pointer member access (`TK_DEREFERENCE`)
- `(...)` — function call / typecast / grouping
- `[...]` — array subscript (`CCF_ARRAY` flag)

## 4.5 Expressions

**Source-derived** (`Compiler/PrsExp.HC` lines ~65–300):
- The expression parser is a shunting-yard algorithm (`PrsExpression2()`).
- Operands are pushed to `ps` (a stack) with their precedence; the parser then
  applies operators when their precedence is higher than the next token's.
- The `max_prec` parameter controls when the expression ends (e.g. for `if`, the
  expression ends at the `)` or `;`).

## 4.6 Boolean operators — NO short-circuit in codegen

**Verified** (`Compiler/BackB.HC`, `ICAndAnd()` lines 30–49, `ICOrOr()` lines
51–73): the backend materializes **both** operands into scratch registers (RDX and
RCX) *before* testing either. There is no branch that skips evaluation of the
second operand. **`&&` and `||` do not short-circuit in the reference
implementation** — both sides are always evaluated, side effects included.

**Doc discrepancy** (`Doc/GuideLines.DD`:77,79): "In-order, short circuit logic is
assumed." and "Avoid boolean expression assignments. Boolean assignments don't have
short circuit logic and are not compiled efficiently." The doc implies control-flow
conditions have short-circuit logic; the backend codegen does not implement it for
any context. The doc statement is a coding guideline, not a description of codegen.

**Source-derived** (`Compiler/PrsExp.HC` lines ~182–184, ~231): the frontend adds
`IC_NOP1` placeholders around `IC_AND_AND`/`IC_OR_OR`; these are class/bookkeeping
helpers (see `OptPass012.HC` lines 141–153 for `IC_PUSH_CMP` handling), **not**
short-circuit branch machinery.

**Consequence:** `f() && g()` always calls both `f` and `g`. A conforming
implementation that short-circuits would produce different observable behavior.
See `conformance/03-expressions.md` HC-EXP-16a.

## 4.7 Chained comparison (range)

**Verified** (`Doc/HolyC.DD`):
```
if (13<=age<20)
  "Teen-ager";
```
- The parser treats chained comparisons as a series of comparison operators.
- When the current operator and the stacked operator are both comparison operators
  (`IST_CMP`), the compiler generates a `PUSH_CMP` (a logical AND of the comparisons).
  Verified in `Compiler/PrsExp.HC` lines ~227–235.

## 4.8 Typecasting

**Verified** (`Doc/HolyC.DD`): "Type casting is postfix. To typecast int or F64, use
ToI64(), ToBool() or ToF64()."
- The cast is postfix: `value(T)` or `value(F64)` etc. (verified by inspection of
  `PrsUnaryModifier()` for `(` with a type).
- `ToI64()`, `ToBool()`, `ToF64()` are built-in functions (`IC_TO_I64`, `IC_TO_BOOL`,
  `IC_TO_F64`).
- The cast is **not** a prefix operator like `(int)x`.

## 4.9 `defined()`

**Source-derived** (`Compiler/PrsExp.HC` lines ~930–950):
- `defined(symbol)` is a function that returns TRUE if the symbol is defined (in the
  hash table).
- It can be used in expressions (e.g. `#if defined(X)`).

## 4.10 `$$` in expressions

**Source-derived** (`Compiler/PrsExp.HC` lines ~705–720):
- `$$` in a HolyC expression yields the current instruction address (`IC_RIP` in JIT,
  `IC_ABS_ADDR` in AOT).
- `$$` in an asm block yields the asm instruction pointer (`aotc->rip`).
- `$$` in a class definition yields the current member offset.

## 4.11 Assignment

**Source-derived** (`Compiler/PrsExp.HC` lines ~170–240):
- Assignment operators are right-associative.
- An l-value must be a dereference or a member access (`IC_DEREF` or `IC_DEREF_MM`
  etc.) — otherwise `LexExcept("Invalid lval at ")`.

## 4.12 `++`/`--`

**Source-derived** (`Compiler/PrsExp.HC` lines ~100–115):
- Pre-increment/decrement (`++x`, `--x`): `IC_PP_`/`IC_MM_`.
- Post-increment/decrement (`x++`, `x--`): `IC__PP`/`IC__MM`.
- Both are supported; the flags `CCF_PREINC`, `CCF_PREDEC`, `CCF_POSTINC`,
  `CCF_POSTDEC` are set in the lexer and cleared in the parser.

## 4.13 Undocumented behaviors

- The `^^` (XOR-XOR) operator is left-associative at `PREC_XOR_XOR` precedence.
- `&&` and `||` are left-associative but the parser treats them as special (with
  NOP1 + PUSH_CMP) — this is the short-circuit mechanism.
- The doc omits `%=` from the precedence list but the source includes it in the
  assign-op row (verified in `Compiler/CInit.HC` line ~311).
