# Appendix — Operator precedence and associativity

**Verified** (`Compiler/CompilerA.HH` lines ~335–356):

| PREC_* | Value | Operators |
|--------|-------|-----------|
| `PREC_NULL` | 0x00 | (none) |
| `PREC_TERM` | 0x04 | (none) |
| `PREC_UNARY_POST` | 0x08 | `.`, `[]`, `++`, `--` |
| `PREC_UNARY_PRE` | 0x0C | `!`, `-`, `~` |
| `PREC_EXP` | 0x10 | `$$` (base-to-power) |
| `PREC_MUL` | 0x14 | `*`, `/`, `%` |
| `PREC_AND` | 0x18 | `&` |
| `PREC_XOR` | 0x1C | `^` |
| `PREC_OR` | 0x20 | `|` |
| `PREC_ADD` | 0x24 | `+`, `-` |
| `PREC_CMP` | 0x28 | `<`, `<=`, `>`, `>=`, `==`, `!=` |
| `PREC_CMP2` | 0x2C | (chained comparisons) |
| `PREC_AND_AND` | 0x30 | `&&` |
| `PREC_XOR_XOR` | 0x34 | `^^` (XOR) |
| `PREC_OR_OR` | 0x38 | `||` |
| `PREC_ASSIGN` | 0x3C | `=`, `+=`, `-=`, `*=`, `/=`, `%=`, `<<=`, `>>=`, `&=`, `^=`, `|=` |
| `PREC_MAX` | 0x40 | (max) |

**Verified** (`Compiler/CompilerA.HH` lines ~340–356):
- `ASSOCF_LEFT = 1`
- `ASSOCF_RIGHT = 2`

**Verified** (`Compiler/PrsExp.HC` lines ~460–490):
- `PREC_EXP` — right-associative (`$$` = base to power)
- `PREC_MUL`, `PREC_AND`, `PREC_XOR`, `PREC_OR`, `PREC_ADD` — left-associative
- `PREC_CMP`, `PREC_CMP2` — left-associative (chained comparisons)
- `PREC_AND_AND`, `PREC_XOR_XOR`, `PREC_OR_OR` — left-associative
- `PREC_ASSIGN` — right-associative
- `PREC_UNARY_POST` — right-associative (postfix `++`/`--`)
- `PREC_UNARY_PRE` — right-associative

**Note**: the `$$` operator is right-associative (exponentiation-like). The `=`
operator is right-associative. All other binary operators are left-associative.
