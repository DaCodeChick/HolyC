# HC-EXP — Operators, Precedence, and Expression Conformance

Source of truth: `Compiler/CInit.HC` (`binary_ops` ~288–329),
`Compiler/CompilerA.HH` (`PREC_*` ~339–356, `ASSOCF_*`),
`Compiler/PrsExp.HC` (parse loop `PrsExpression2` ~65–260).
All Source-derived (revision `c26482b`). Full table in
`../appendices/operator-precedence.md`.

## 1. Precedence (tightest → loosest)

- **HC-EXP-01.** The reference binds precedence by *descending numeric* `PREC_*`
  value: `PREC_MAX` (0x40) is the loosest boundary, `PREC_NULL` (0x00) the tightest
  sentinel; the parse loop pops stack operators whose precedence is tighter than the
  incoming operator (`Compiler/PrsExp.HC` ~192–213). The numeric ladder
  (term 0x04 < unary-post 0x08 < unary-pre 0x0C < exp 0x10 < mul 0x14 < and 0x18 <
  xor 0x1C < or 0x20 < add 0x24 < cmp 0x28 < cmp2 0x2C < && 0x30 < ^^ 0x34 < || 0x38
  < assign 0x3C < max 0x40) **is** the precedence order.
- **HC-EXP-02.** Ordering of operator classes:
  1. postfix `()`, `[]`, `.`, `->`, postfix `++`/`--`
  2. prefix `!`, unary `-`, `~`, `*` (deref), `&` (addr), prefix `++`/`--`, `$$`
  3. `` ` `` (power), `<<`, `>>`
  4. `*`, `/`, `%`
  5. `&`
  6. `^`
  7. `|`
  8. `+`, `-`
  9. `<`, `>`, `<=`, `>=`
  10. `==`, `!=`
  11. `&&`
  12. `^^` (logical XNOR / "not equal" equivalence)
  13. `||`
  14. assignments `= <<= >>= *= /= %= &= |= ^= += -=` (right-associative)

  Consequence that distinguishes HolyC from C: `<<`/`>>` bind **tighter** than
  `+`/`-` (C binds them looser), and `` ` `` (exponentiation) shares the shift tier.
  `Doc/HolyC.DD`'s precedence listing and `Compiler/CInit.HC` agree.
- **HC-EXP-03.** `` ` `` (power) is **right-associative**
  (`(PREC_EXP+ASSOCF_RIGHT)<<16+IC_POWER`, `Compiler/CInit.HC`); `2``3``2` = 256.
  All other binary operators are left-associative (default; `ASSOCF_LEFT`=1,
  `ASSOCF_RIGHT`=2, `Compiler/CompilerA.HH` ~340–341).
- **HC-EXP-04.** Assignment operators are right-associative
  (`PREC_ASSIGN+ASSOCF_RIGHT`, `Compiler/CInit.HC`); `a=b=c` assigns right-to-left.
- **HC-EXP-05.** `^^` is a binary operator at its own precedence tier between `&&`
  and `||` (`Compiler/CInit.HC` binary_ops table; `IC_XOR_XOR`). It is the
  equivalence/"exclusive-NOR" operator: `a^^b` is true when `a==b` (truthiness).

## 2. Special operators

- **HC-EXP-06.** `..` is a two-token-range operator usable **only** in `switch`
  case labels (`case 1..5:`); it is not a general expression operator. It is
  produced by the lexer only in the `digit '.' '.'` path (HC-LEX-15).
- **HC-EXP-07.** `$$` as an expression evaluates to the address of the current
  instruction (AOT: link-time address of the `$$` site; JIT: runtime address).
  `$$` in a class definition context is the offset operator (HC-TYP-18).
  `Doc/HolyC.DD`:222.
- **HC-EXP-08.** `?:` — HolyC has **no** conditional (ternary) operator: the lexer
  tokenizes `?` but no ternary parse exists in `PrsExp.HC` (no `case '?'` in the
  binary-operator switch). The `?` appears only in format strings (`%h?n`) and
  `$LK` doc syntax. Use `if`/`else`. **Unresolved→resolved:** verified by absence
  of any `'?'` handling in the expression parser and the absence of `IC_*` ternary
  codes; treated as Source-derived.
- **HC-EXP-09.** `,` is not a general comma operator in expression position; it
  appears in declarators, argument lists, and `#define` lists.

## 3. Truthiness and comparisons

- **HC-EXP-10.** Comparison/boolean operators produce `Bool`; the reference does
  not type-check mixed arithmetic (no diagnostics for `F64`+`I64` etc.) — numeric
  operators are untyped at the IR level and the backend picks instruction variants
  by context. **This is a conformance-relevant absence**: a frontend that adds C-style
  type checking would reject valid HolyC. (Corpus `../11-semantics-edge-cases.md`.)
- **HC-EXP-11.** Integer division `/` and modulo `%` follow the reference backend's
  semantics (x86-64 `IDIV`: truncation toward zero, remainder sign of dividend).
  This is **architecture-specific** in the reference (see `../07-calling-conventions.md`);
  at the language level the spec records only "division truncates toward zero" as
  the reference's observable behavior.

## 4. lvalue rules

- **HC-EXP-12.** Assignment targets must be lvalues; otherwise `"Invalid lval at "`
  (`Compiler/PrsExp.HC`:206, 812).
- **HC-EXP-13.** `&x` requires an addressable object: `"Must be address, not value "`
  (`Compiler/PrsExp.HC`:991) for non-addressable operands; `&` on array/class
  members where a pointer is expected raises `"Not array or ptr "` (:1061, 1065).
- **HC-EXP-14.** Function calls: `f(args...)`; argument count is checked against
  the declaration; `"Expecting ',' at "` (:445 et al.) and `"Missing ')' at "`
  (:536 et al.) diagnose malformed lists. Default arguments are supported
  (HC-FUN-xx in `05-functions.md`).
- **HC-EXP-15.** `...` after an identifier in call position is the variable-args
  marker in declarations, not an expression operator; using undeclared syntax in
  expressions raises `"syntax error at "` (PrsExp parse paths).

## 5. Evaluation order and sequencing

- **HC-EXP-16.** The reference compiles operands left-to-right into a precedence
  stack; for side-effecting operands this yields left-to-right evaluation of
  subexpressions in the generated code (Source-derived from `PrsExpression2`'s
  single-pass stack machine).
- **HC-EXP-16a. `&&`, `||`, and `^^` do NOT short-circuit.** The backend
  (`Compiler/BackB.HC` `ICAndAnd` :30–49, `ICOrOr` :51–73, `ICXorXor` :75–100)
  materializes **both** operand values into scratch registers (RDX/RCX) and only
  then computes the boolean result. Both sides of `&&`/`||` are therefore always
  evaluated, including side effects. This is a semantic difference from C that a
  conforming implementation must reproduce for observable-behavior equivalence
  (e.g. `f() && g()` calls both `f` and `g` in the reference).
  Evidence class: **Verified** (backend codegen inspected); the corresponding
  frontend path adds `IC_NOP1`/`ICF_POP_CMP` bookkeeping (`Compiler/PrsExp.HC`
  ~36–38, 182–183, 231) without branch-around-second-operand semantics.
- **HC-EXP-17.** Overload/operator overloading does not exist. There is no
  polymorphism at the expression level.

## 6. Assignment compound operators

- **HC-EXP-18.** `op=` desugars to `x = x op (y)` at the parse level for all of
  `+= -= *= /= %= &= |= ^= <<= >>=` (binary_ops table, `Compiler/CInit.HC`).
- **HC-EXP-19.** Reference-quirk (documented, must be preserved or consciously
  fixed): `|=` on a narrow (`U16`) pointer target can code a 32-bit `Bts`
  instruction, changing access width — `Doc/Quirks.DD` ("The `|=` will be coded as
  a U32 Bts inst"). This is reference-implementation behavior, recorded in
  `07-architecture.md`.
