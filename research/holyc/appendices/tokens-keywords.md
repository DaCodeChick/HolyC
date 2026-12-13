# Appendix — Tokens and keywords

**Verified** (`Kernel/KernelA.HH` lines ~2079–2122): token codes.

| Code | Token | Meaning |
|------|-------|---------|
| 0x000 | `TK_EOF` | End of file |
| 0x001 | `TK_SUPERSCRIPT` | Doc-mode superscript; re-interpreted as `>` |
| 0x002 | `TK_SUBSCRIPT` | Doc-mode subscript; re-interpreted as `<` |
| 0x003 | `TK_NORMALSCRIPT` | Doc-mode normal; re-interpreted as `=` |
| 0x100 | `TK_IDENT` | Identifier |
| 0x101 | `TK_STR` | String literal |
| 0x102 | `TK_I64` | Integer literal (64-bit) |
| 0x103 | `TK_CHAR_CONST` | Character constant (up to 8 chars) |
| 0x104 | `TK_F64` | Floating-point literal |
| 0x105 | `TK_PLUS_PLUS` | `++` |
| 0x106 | `TK_MINUS_MINUS` | `--` |
| 0x107 | `TK_DEREFERENCE` | `->` |
| 0x108 | `TK_DBL_COLON` | `::` |
| 0x109 | `TK_SHL` | `<<` |
| 0x10A | `TK_SHR` | `>>` |
| 0x10B | `TK_EQU_EQU` | `==` |
| 0x10C | `TK_NOT_EQU` | `!=` |
| 0x10D | `TK_LESS_EQU` | `<=` |
| 0x10E | `TK_GREATER_EQU` | `>=` |
| 0x10F | `TK_AND_AND` | `&&` |
| 0x110 | `TK_OR_OR` | `||` |
| 0x111 | `TK_XOR_XOR` | `^^` |
| 0x112 | `TK_SHL_EQU` | `<<=` |
| 0x113 | `TK_SHR_EQU` | `>>=` |
| 0x114 | `TK_MUL_EQU` | `*=` |
| 0x115 | `TK_DIV_EQU` | `/=` |
| 0x116 | `TK_AND_EQU` | `&=` |
| 0x117 | `TK_OR_EQU` | `|=` |
| 0x118 | `TK_XOR_EQU` | `^=` |
| 0x119 | `TK_ADD_EQU` | `+=` |
| 0x11A | `TK_SUB_EQU` | `-=` |
| 0x11B | `TK_IF` | `#if` |
| 0x11C | `TK_IFDEF` | `#ifdef` |
| 0x11D | `TK_IFNDEF` | `#ifndef` |
| 0x11E | `TK_IFAOT` | `#ifaot` |
| 0x11F | `TK_IFJIT` | `#ifjit` |
| 0x120 | `TK_ENDIF` | `#endif` |
| 0x121 | `TK_ELSE` | `#else` |
| 0x122 | `TK_MOD_EQU` | `%=` |
| 0x123 | `TK_DOT_DOT` | `..` (case ranges) |
| 0x124 | `TK_ELLIPSIS` | `...` (varargs) |
| 0x125 | `TK_INS_BIN` | Doc-mode binary insert |
| 0x126 | `TK_INS_BIN_SIZE` | Doc-mode binary insert size |
| 0x127 | `TK_TKS_NUM` | End of token table (count terminator) |

**Notes:**
- `TK_SUPERSCRIPT`/`TK_SUBSCRIPT`/`TK_NORMALSCRIPT` are produced by the Doc-mode path
  and re-interpreted as `>`, `<`, `=` respectively.
- `TK_INS_BIN`/`TK_INS_BIN_SIZE` are Doc-mode binary inserts, not ordinary HolyC tokens.
- `TK_TKS_NUM` is the count terminator, not a real token.
- Single-character tokens (`'+'`, `'-'`, `'*'`, `'/'`, `'%'`, `'&'`, `'^'`, `'|'`,
  `'<'`, `'>'`, `'='`, `'!'`, `'~'`, `'`'`, etc.) are passed directly as the character
  itself (the `token` field holds the char value).

**Verified** (`Compiler/CompilerA.HH` lines ~239–312; `Compiler/OpCodes.DD` lines ~140–187):
language keyword codes.

| Code | Keyword | Meaning |
|------|---------|---------|
| 0 | `KW_INCLUDE` | `#include` |
| 1 | `KW_DEFINE` | `#define` |
| 2 | `KW_UNION` | `union` |
| 3 | `KW_CATCH` | `catch` |
| 4 | `KW_CLASS` | `class` |
| 5 | `KW_TRY` | `try` |
| 6 | `KW_IF` | `if` |
| 7 | `KW_ELSE` | `else` |
| 8 | `KW_FOR` | `for` |
| 9 | `KW_WHILE` | `while` |
| 10 | `KW_EXTERN` | `extern` |
| 11 | `KW__EXTERN` | `_extern` |
| 12 | `KW_RETURN` | `return` |
| 13 | `KW_SIZEOF` | `sizeof` |
| 14 | `KW__INTERN` | `_intern` |
| 15 | `KW_DO` | `do` |
| 16 | `KW_ASM` | `asm` |
| 17 | `KW_GOTO` | `goto` |
| 18 | `KW_EXE` | `#exe` |
| 19 | `KW_BREAK` | `break` |
| 20 | `KW_SWITCH` | `switch` |
| 21 | `KW_START` | `start` |
| 22 | `KW_END` | `end` |
| 23 | `KW_CASE` | `case` |
| 24 | `KW_DFT` | `default` |
| 25 | `KW_PUBLIC` | `public` |
| 26 | `KW_OFFSET` | `offset` |
| 27 | `KW_IMPORT` | `import` |
| 28 | `KW__IMPORT` | `_import` |
| 29 | `KW_IFDEF` | `#ifdef` |
| 30 | `KW_IFNDEF` | `#ifndef` |
| 31 | `KW_IFAOT` | `#ifaot` |
| 32 | `KW_IFJIT` | `#ifjit` |
| 33 | `KW_ENDIF` | `#endif` |
| 34 | `KW_ASSERT` | `#assert` |
| 35 | `KW_REG` | `reg` |
| 36 | `KW_NOREG` | `noreg` |
| 37 | `KW_LASTCLASS` | `lastclass` |
| 38 | `KW_NO_WARN` | `no_warn` |
| 39 | `KW_HELP_INDEX` | `#help_index` |
| 40 | `KW_HELP_FILE` | `#help_file` |
| 41 | `KW_STATIC` | `static` |
| 42 | `KW_LOCK` | `lock` |
| 43 | `KW_DEFINED` | `defined` |
| 44 | `KW_INTERRUPT` | `interrupt` |
| 45 | `KW_HASERRCODE` | `haserrcode` |
| 46 | `KW_ARGPOP` | `argpop` |
| 47 | `KW_NOARGPOP` | `noargpop` |
| 89 | `KW_KWS_NUM` | End of keyword table |

**Verified** (`Compiler/CompilerA.HH` lines ~288–312; `Compiler/OpCodes.DD` lines ~189–201):
asm keyword codes.

| Code | Keyword | Meaning |
|------|---------|---------|
| 64 | `AKW_ALIGN` | `ALIGN` |
| 65 | `AKW_ORG` | `ORG` |
| 66 | `AKW_I0` | `I0` |
| 67 | `AKW_I8` | `I8` |
| 68 | `AKW_I16` | `I16` |
| 69 | `AKW_I32` | `I32` |
| 70 | `AKW_I64` | `I64` |
| 71 | `AKW_U0` | `U0` |
| 72 | `AKW_U8` | `U8` |
| 73 | `AKW_U16` | `U16` |
| 74 | `AKW_U32` | `U32` |
| 75 | `AKW_U64` | `U64` |
| 76 | `AKW_F64` | `F64` |
| 77 | `AKW_DU8` | `DU8` |
| 78 | `AKW_DU16` | `DU16` |
| 79 | `AKW_DU32` | `DU32` |
| 80 | `AKW_DU64` | `DU64` |
| 81 | `AKW_DUP` | `DUP` |
| 82 | `AKW_USE16` | `USE16` |
| 83 | `AKW_USE32` | `USE32` |
| 84 | `AKW_USE64` | `USE64` |
| 85 | `AKW_IMPORT` | `IMPORT` |
| 86 | `AKW_LIST` | `LIST` |
| 87 | `AKW_NOLIST` | `NOLIST` |
| 88 | `AKW_BINFILE` | `BINFILE` |
