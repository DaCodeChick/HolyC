# Appendix — Operator precedence and associativity

**Verified** (`Compiler/CompilerA.HH` lines ~339–356): precedence values.

| PREC_* | Value | Operators | Associativity |
|--------|-------|-----------|---------------|
| `PREC_NULL` | 0x00 | (none) | — |
| `PREC_TERM` | 0x04 | `.`, `->`, `[`, `(`, typecast `(`, `++`/`--` postfix (see below) | — |
| `PREC_UNARY_POST` | 0x08 | `++`/`--` postfix | right |
| `PREC_UNARY_PRE` | 0x0C | `!`, `-`, `~`, `*`, `&`, `++`/`--` pre | right |
| `PREC_EXP` | 0x10 | `` ` `` (power), `<<`, `>>` | right (`` ` ``) / left (`<<`/`>>`) |
| `PREC_MUL` | 0x14 | `*`, `/`, `%` | left |
| `PREC_AND` | 0x18 | `&` | left |
| `PREC_XOR` | 0x1C | `^` | left |
| `PREC_OR` | 0x20 | `|` | left |
| `PREC_ADD` | 0x24 | `+`, `-` | left |
| `PREC_CMP` | 0x28 | `<`, `>`, `<=`, `>=` | left |
| `PREC_CMP2` | 0x2C | `==`, `!=` | left |
| `PREC_AND_AND` | 0x30 | `&&` | left |
| `PREC_XOR_XOR` | 0x34 | `^^` | left |
| `PREC_OR_OR` | 0x38 | `||` | left |
| `PREC_ASSIGN` | 0x3C | `=`, `<<=`, `>>=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `+=`, `-=` | right |
| `PREC_MAX` | 0x40 | (max) | — |

**Verified** (`Compiler/CInit.HC` lines ~288–329): the binary operator table
(`cmp.binary_ops`) encodes precedence and associativity for each binary operator.

**Verified** (`Compiler/PrsExp.HC`):
- `PREC_UNARY_POST` is used for postfix `++`/`--` (lines ~102–108).
- `PREC_UNARY_PRE` is used for prefix `++`/`--` and the unary prefix operators
  `~`, `!`, `-`, `*` (lines ~99–108, ~614–617, ~675).
- `PREC_TERM` is used for `.`, `->`, `[]`, `(` (function call / typecast / grouping)
  and `...` (lines ~724–725, ~733–734, ~763–764, ~833–834, ~863–864, ~868–869,
  ~988, ~1019, ~1023, ~1057).
- The `.`/`->`/`[]`/`(` cases set `*unary_post_prec=PREC_TERM` when no postfix
  modifier has been seen yet (lines ~988, ~1019, ~1023, ~1057).

**Verified** (`Compiler/CompilerA.HH` lines ~340–356):
- `ASSOCF_LEFT = 1`
- `ASSOCF_RIGHT = 2`

**Verified** (`Compiler/CInit.HC`):
- `` ` `` (power) — `(PREC_EXP+ASSOCF_RIGHT)<<16+IC_POWER`
- `<<`/`>>` — `(PREC_EXP+ASSOCF_LEFT)<<16+IC_SHL`/`IC_SHR`
- `*` — `PREC_MUL<<16+IC_MUL` (no explicit ASSOCF — uses default, left)
- `/` — `(PREC_MUL+ASSOCF_LEFT)<<16+IC_DIV`
- `%` — `(PREC_MUL+ASSOCF_LEFT)<<16+IC_MOD`
- `&` — `PREC_AND<<16+IC_AND` (default, left)
- `^` — `PREC_XOR<<16+IC_XOR` (default, left)
- `|` — `PREC_OR<<16+IC_OR` (default, left)
- `+` — `PREC_ADD<<16+IC_ADD` (default, left)
- `-` — `(PREC_ADD+ASSOCF_LEFT)<<16+IC_SUB`
- `<`/`>`/`<=`/`>=` — `PREC_CMP<<16+IC_LESS`/`IC_GREATER`/`IC_LESS_EQU`/`IC_GREATER_EQU`
- `==`/`!=` — `PREC_CMP2<<16+IC_EQU_EQU`/`IC_NOT_EQU`
- `&&` — `PREC_AND_AND<<16+IC_AND_AND` (default, left)
- `^^` — `PREC_XOR_XOR<<16+IC_XOR_XOR` (default, left)
- `||` — `PREC_OR_OR<<16+IC_OR_OR` (default, left)
- `=` and all assign ops — `(PREC_ASSIGN+ASSOCF_RIGHT)<<16+IC_*`

**Note**: `PREC_CMP` is for the four ordering comparisons (`<`, `>`, `<=`, `>=`),
while `PREC_CMP2` is for the equality comparisons (`==`, `!=`). The doc (`Doc/HolyC.DD`)
lists these in two rows: `< > <= >=` then `== !=`.
