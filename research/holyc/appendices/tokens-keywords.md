# Appendix — Tokens and keywords

## Tokens

**Verified** (`Kernel/KernelA.HH` lines ~2079–2122):

| Token | Value | Meaning |
|-------|-------|---------|
| `TK_EOF` | 0x00 | End of file |
| `TK_IDENT` | 0x01 | Identifier |
| `TK_NUM` | 0x02 | Number |
| `TK_STRING` | 0x03 | String |
| `TK_CHAR` | 0x04 | Char |
| `TK_WS` | 0x05 | Whitespace |
| `TK_SPACE` | 0x06 | Space |
| `TK_COMMA` | 0x07 | Comma |
| `TK_COLON` | 0x08 | Colon |
| `TK_SEMI` | 0x09 | Semicolon |
| `TK_LBRACE` | 0x0A | Left brace |
| `TK_RBRACE` | 0x0B | Right brace |
| `TK_LPAREN` | 0x0C | Left paren |
| `TK_RPAREN` | 0x0D | Right paren |
| `TK_LBRACK` | 0x0E | Left bracket |
| `TK_RBRACK` | 0x0F | Right bracket |
| `TK_DOT` | 0x10 | Dot |
| `TK_GT` | 0x11 | Greater than |
| `TK_LT` | 0x12 | Less than |
| `TK_GT_EQ` | 0x13 | Greater than or equal |
| `TK_LT_EQ` | 0x14 | Less than or equal |
| `TK_NE` | 0x15 | Not equal |
| `TK_EQ` | 0x16 | Equal |
| `TK_NOT` | 0x17 | Not |
| `TK_AND` | 0x18 | And |
| `TK_OR` | 0x19 | Or |
| `TK_XOR` | 0x1A | Xor |
| `TK_SHL` | 0x1B | Shift left |
| `TK_SHR` | 0x1C | Shift right |
| `TK_MUL` | 0x1D | Multiply |
| `TK_DIV` | 0x1E | Divide |
| `TK_MOD` | 0x1F | Modulo |
| `TK_ADD` | 0x20 | Add |
| `TK_SUB` | 0x21 | Subtract |
| `TK_ASSIGN` | 0x22 | Assign |
| `TK_PLUS_ASSIGN` | 0x23 | Plus assign |
| `TK_SUB_ASSIGN` | 0x24 | Sub assign |
| `TK_MUL_ASSIGN` | 0x25 | Mul assign |
| `TK_DIV_ASSIGN` | 0x26 | Div assign |
| `TK_MOD_ASSIGN` | 0x27 | Mod assign |
| `TK_SHL_ASSIGN` | 0x28 | Shift left assign |
| `TK_SHR_ASSIGN` | 0x29 | Shift right assign |
| `TK_AND_ASSIGN` | 0x2A | And assign |
| `TK_XOR_ASSIGN` | 0x2B | Xor assign |
| `TK_OR_ASSIGN` | 0x2C | Or assign |
| `TK_INC` | 0x2D | Increment |
| `TK_DEC` | 0x2E | Decrement |
| `TK_HASH` | 0x2F | Hash (`#`) |
| `TK_PLUS` | 0x30 | Plus |
| `TK_MINUS` | 0x31 | Minus |
| `TK_TILDE` | 0x32 | Tilde |
| `TK_HASH_DEF` | 0x33 | Hash define (`#define`) |
| `TK_HASH_INCLUDE` | 0x34 | Hash include (`#include`) |
| `TK_HASH_EXE` | 0x35 | Hash exe (`#exe`) |
| `TK_HASH_ASSERT` | 0x36 | Hash assert (`#assert`) |
| `TK_HASH_IF` | 0x37 | Hash if (`#if`) |
| `TK_HASH_IFDEF` | 0x38 | Hash ifdef (`#ifdef`) |
| `TK_HASH_IFNDEF` | 0x39 | Hash ifndef (`#ifndef`) |
| `TK_HASH_IFAOT` | 0x3A | Hash ifaot (`#ifaot`) |
| `TK_HASH_IFJIT` | 0x3B | Hash ifjit (`#ifjit`) |
| `TK_HASH_ELSE` | 0x3C | Hash else (`#else`) |
| `TK_HASH_ENDIF` | 0x3D | Hash endif (`#endif`) |
| `TK_HASH_HELP_INDEX` | 0x3E | Hash help_index (`#help_index`) |
| `TK_HASH_HELP_FILE` | 0x3F | Hash help_file (`#help_file`) |
| `TK_DBL_COLON` | 0x40 | Double colon (`::`) |
| `TK_ELLIPSIS` | 0x41 | Ellipsis (`...`) |
| `TK_STRING_LIT` | 0x42 | String literal |
| `TK_CHAR_LIT` | 0x43 | Char literal |
| `TK_NUM_LIT` | 0x44 | Number literal |
| `TK_IDENT_LIT` | 0x45 | Identifier literal |
| `TK_EOF_LIT` | 0x46 | EOF literal |

## Keywords (KW_*)

**Verified** (`Compiler/OpCodes.DD` lines ~140–187):

| KW_* | Value | Meaning |
|------|-------|---------|
| `KW_INCLUDE` | 0 | `#include` |
| `KW_DEFINE` | 1 | `#define` |
| `KW_UNION` | 2 | `union` |
| `KW_CATCH` | 3 | `catch` |
| `KW_CLASS` | 4 | `class` |
| `KW_TRY` | 5 | `try` |
| `KW_IF` | 6 | `if` |
| `KW_ELSE` | 7 | `else` |
| `KW_FOR` | 8 | `for` |
| `KW_WHILE` | 9 | `while` |
| `KW_EXTERN` | 10 | `extern` |
| `KW__EXTERN` | 11 | `_extern` |
| `KW_RETURN` | 12 | `return` |
| `KW_SIZEOF` | 13 | `sizeof` |
| `KW__INTERN` | 14 | `_intern` |
| `KW_DO` | 15 | `do` |
| `KW_ASM` | 16 | `asm` |
| `KW_GOTO` | 17 | `goto` |
| `KW_EXE` | 18 | `#exe` |
| `KW_BREAK` | 19 | `break` |
| `KW_SWITCH` | 20 | `switch` |
| `KW_START` | 21 | `start` |
| `KW_END` | 22 | `end` |
| `KW_CASE` | 23 | `case` |
| `KW_DEFAULT` | 24 | `default` |
| `KW_PUBLIC` | 25 | `public` |
| `KW_OFFSET` | 26 | `offset` |
| `KW_IMPORT` | 27 | `import` |
| `KW__IMPORT` | 28 | `_import` |
| `KW_IFDEF` | 29 | `#ifdef` |
| `KW_IFNDEF` | 30 | `#ifndef` |
| `KW_IFAOT` | 31 | `#ifaot` |
| `KW_IFJIT` | 32 | `#ifjit` |
| `KW_ENDIF` | 33 | `#endif` |
| `KW_ASSERT` | 34 | `#assert` |
| `KW_REG` | 35 | `reg` |
| `KW_NOREG` | 36 | `noreg` |
| `KW_LASTCLASS` | 37 | `lastclass` |
| `KW_NO_WARN` | 38 | `no_warn` |
| `KW_HELP_INDEX` | 39 | `#help_index` |
| `KW_HELP_FILE` | 40 | `#help_file` |
| `KW_STATIC` | 41 | `static` |
| `KW_LOCK` | 42 | `lock` |
| `KW_DEFINED` | 43 | `defined` |
| `KW_INTERRUPT` | 44 | `interrupt` |
| `KW_HASERRCODE` | 45 | `haserrcode` |
| `KW_ARGPOP` | 46 | `argpop` |
| `KW_NOARGPOP` | 47 | `noargpop` |

## Asm keywords (AKW_*)

**Verified** (`Compiler/OpCodes.DD` lines ~189–201):

| AKW_* | Value | Meaning |
|-------|-------|---------|
| `AKW_ALIGN` | 64 | `ALIGN` |
| `AKW_ORG` | 65 | `ORG` |
| `AKW_I0` | 66 | `I0` |
| `AKW_I8` | 67 | `I8` |
| `AKW_I16` | 68 | `I16` |
| `AKW_I32` | 69 | `I32` |
| `AKW_I64` | 70 | `I64` |
| `AKW_U0` | 71 | `U0` |
| `AKW_U8` | 72 | `U8` |
| `AKW_U16` | 73 | `U16` |
| `AKW_U32` | 74 | `U32` |
| `AKW_U64` | 75 | `U64` |
| `AKW_F64` | 76 | `F64` |
| `AKW_U8P` | 77 | `U8*` |
| `AKW_U16P` | 78 | `U16*` |
| `AKW_U32P` | 79 | `U32*` |
| `AKW_U64P` | 80 | `U64*` |
| `AKW_I8P` | 81 | `I8*` |
| `AKW_I16P` | 82 | `I16*` |
| `AKW_I32P` | 83 | `I32*` |
| `AKW_I64P` | 84 | `I64*` |
| `AKW_F64P` | 85 | `F64*` |
| `AKW_I0P` | 86 | `I0*` |
| `AKW_U0P` | 87 | `U0*` |
| `AKW_LIST` | 88 | `LIST` |
| `AKW_NOLIST` | 89 | `NOLIST` |
| `AKW_DU8` | 90 | `DU8` |
| `AKW_DU16` | 91 | `DU16` |
| `AKW_DU32` | 92 | `DU32` |
| `AKW_DU64` | 93 | `DU64` |
| `AKW_DUP` | 94 | `DUP` |
| `AKW_IMPORT` | 95 | `IMPORT` |
| `AKW_BINFILE` | 96 | `BINFILE` |
| `AKW_USE16` | 97 | `USE16` |
| `AKW_USE32` | 98 | `USE32` |
| `AKW_USE64` | 99 | `USE64` |
