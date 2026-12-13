# 02 — Lexical grammar, syntax, and preprocessing

## 2.1 Overview

There is **no separate preprocessor pass**. The parser front-end calls `Lex()`, which
performs lexing and preprocessing in one step (`Doc/PreProcessor.DD`). The compiler looks
ahead a token most of the time, so an extra semicolon after a directive is sometimes
needed (see §2.7).

**Source-derived** (`Doc/PreProcessor.DD`; `Compiler/Lex.HC`): the lexer handles
`#include`, `#exe {}`, `#define`, `#assert`, `#if`, `#ifdef`, `#ifndef`, `#ifaot`,
`#ifjit`, `#else`, `#endif`, `#help_index`, `#help_file`.

## 2.2 Charsets and bitmaps

The lexer is driven by 16-word (512-bit) character bitmaps. Verified
(`Kernel/StrA.HC`, lines ~330–380):

| Bitmask | Purpose |
|---------|---------|
| `char_bmp_alpha` | `A-Z`, `a-z`, `_`, 128–255 |
| `char_bmp_alpha_numeric` | alpha + `0-9` + `@` |
| `char_bmp_alpha_numeric_no_at` | same but **without** `@` |
| `char_bmp_dec_numeric` | `0-9` |
| `char_bmp_hex_numeric` | `0-9`, `A-F` (upper-case after `ToUpper`) |
| `char_bmp_white_space` | ` ` (0x20), `\t` (0x09), `\n` (0x0a), `\r` (0x0d), `CH_SHIFT_SPACE` (0x1f) |
| `char_bmp_non_eol_white_space` | ` ` (0x20), `\t` (0x09), `CH_SHIFT_SPACE` (0x1f) |
| `char_bmp_non_eol` | everything except `\0` (0x00), `\n` (0x0a), `\r` (0x0d) |
| `char_bmp_printable` | printable (for `#exe` echo) |

**Verified** (`Compiler/Lex.HC` lines 510–515): `char_bmp_alpha_numeric` is selected
unless `CCF_KEEP_AT_SIGN` is set; with `CCF_KEEP_AT_SIGN` the `@` is kept as a token.

## 2.3 Tokens

Token codes are defined in `Kernel/KernelA.HH` (lines ~2079–2122). **Verified**:

| Code | Token | Notes |
|------|-------|-------|
| 0x000 | `TK_EOF` | end of stream |
| 0x001 | `TK_SUPERSCRIPT` | from Doc mode; becomes `>` |
| 0x002 | `TK_SUBSCRIPT` | from Doc mode; becomes `<` |
| 0x003 | `TK_NORMALSCRIPT` | from Doc mode; becomes `=` |
| 0x100 | `TK_IDENT` | identifier |
| 0x101 | `TK_STR` | string literal |
| 0x102 | `TK_I64` | integer literal (64-bit) |
| 0x103 | `TK_CHAR_CONST` | character constant (up to 8 chars) |
| 0x104 | `TK_F64` | floating-point literal |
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
| 0x110 | `TK_OR_OR` | `\|\|` |
| 0x111 | `TK_XOR_XOR` | `^^` |
| 0x112 | `TK_SHL_EQU` | `<<=` |
| 0x113 | `TK_SHR_EQU` | `>>=` |
| 0x114 | `TK_MUL_EQU` | `*=` |
| 0x115 | `TK_DIV_EQU` | `/=` |
| 0x116 | `TK_AND_EQU` | `&=` |
| 0x117 | `TK_OR_EQU` | `\|=` |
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
| 0x125 | `TK_INS_BIN` | inserted binary (Doc mode) |
| 0x126 | `TK_INS_BIN_SIZE` | inserted binary size |
| 0x127 | `TK_TKS_NUM` | end of token table |

**Notes** (source-derived):
- `TK_SUPERSCRIPT`/`TK_SUBSCRIPT`/`TK_NORMALSCRIPT` are produced by the Doc-mode path
  and re-interpreted as `>`, `<`, `=` respectively (`Compiler/Lex.HC` lines 452–459).
- `TK_INS_BIN` / `TK_INS_BIN_SIZE` are Doc-mode binary inserts, not ordinary HolyC tokens.
- `TK_TKS_NUM` is the count terminator for the token-code table, not a token.

## 2.4 Identifiers

**Source-derived** (`Compiler/Lex.HC`, lines 465–512):
- Start with `A-Z`, `a-z`, `_`, or `128–255` (8-bit extended ASCII).
- Continue with any alpha/numeric byte, `TK_SUPERSCRIPT` (`>`), `TK_SUBSCRIPT` (`<`),
  or `TK_NORMALSCRIPT` (`=`).
- Limited to `STR_LEN` = 144 characters (`Kernel/KernelA.HH` line 41;
  `Compiler/Lex.HC` line ~484). Excess → `LexExcept("Ident limited to STR_LEN chars at ")`.
- Identifiers are looked up in the local-var hash table first, then the
  `hash_table_lst`. A hit whose type includes `HTT_KEYWORD` yields the keyword id
  (`PrsKeyWord()`).

## 2.5 Numbers

**Source-derived** (`Compiler/Lex.HC`, lines 513–604):

| Form | Example | Notes |
|------|---------|-------|
| Decimal | `123` | `i=i*10+ch-'0'` |
| Hex | `0x1A` | `0x`/`0X` prefix; hex digits upper-cased |
| Binary | `0b101` | `0b`/`0B` prefix; `0`/`1` only |
| Float | `1.5`, `1.5e10`, `1.5e-10`, `1.5E+10` | `i*Pow10I64(j-k)`; `.` followed by digits is a float; `1.` is parsed as float `1.0`; `1..5` is parsed as integer `1` followed by the `..` case-range operator |

**Verified** (`Compiler/Lex.HC` lines 533–604):
- Integers may be `0x`-prefixed hex or `0b`-prefixed binary; otherwise decimal.
- `1.5` is a float (`cc->cur_f64=15*Pow10I64(-1)=1.5`). `1.` is parsed as float `1.0`.
- `1..5` is parsed as integer `1` followed by the `..` case-range operator (the second
  `.` triggers `lex_is_int` with `CCF_LAST_WAS_DOT` set).
- `TK_I64` is also emitted for `1..5` (the `..` case-range operator) — see §2.7.

**Note (undocumented)**: numbers are accumulated in a 64-bit integer, so an overflow in
the literal itself is not explicitly detected; the value wraps (verified by inspection;
the wrap is silent).

## 2.6 Strings

**Source-derived** (`Compiler/Lex.HC`, lines 606–632; `LexInStr()`, lines ~359–411):
- Strings are delimited by `"` and may span multiple lines (no terminating `\n`
  required; `lex_cont` is entered with `cc->token=TK_STR`).
- Escape sequences (inside `"`): `\0`, `\'`, `\``, `\\`, `\"`, `\d` (= `$$`), `\n`,
  `\r`, `\t`, `\xHH`, `\XHH` (hex byte).
- A `$$` inside a string is kept as a literal `$$` and decrements `cc->dollar_cnt`
  (or sets it to 1). This is the `$$` escape mechanism — see §2.7.
- **Verified** (`Compiler/Lex.HC` lines 606–632): strings are concatenated into one
  `cur_str` of arbitrary length via `buf2` realloc.

## 2.7 Char constants

**Source-derived** (`Compiler/Lex.HC`, lines ~638–690):
- Delimited by `'` and may hold **up to 8 characters**.
- Escape sequences: `\0`, `\'`, `\``, `\"`, `\\`, `\d` (= `$$`), `\n`, `\r`, `\t`,
  `\xHH`, `\XHH`, plus `\\` handling and `$$`.
- A multi-char constant is packed into a 64-bit int **left-to-right** (first char in the
  most-significant byte). Verified (`Compiler/Lex.HC` lines ~638–690):
  `'ABC'` → `0x434241` (first char in the high byte), matching the doc example in
  `Doc/HolyC.DD`.
- An empty char constant `''` is a valid token with value 0 (the loop breaks
  immediately on the closing `'`, leaving `k=0`). An empty string literal `""` is
  special: it signals a variable fmt_str follows (see §2.6).

**Verified** (`Doc/HolyC.DD`): "A single quote can encompass multiple characters.
`'ABC'` is equ to `0x434241`. PutChars() takes multiple characters."

## 2.8 Comments

**Source-derived** (`Compiler/Lex.HC`, lines ~1130–1180):
- `//` line comments: skipped; the newline is consumed (`LexSkipEol()`).
- `/* */` block comments: nested (the `/*`/`*/` pair is counted; nested blocks are
  supported). The lexer tracks `j++` on `/*` and `j--` on `*/`.
- Both are stripped at lex time; they are not tokens.

## 2.9 Keywords

Keyword table (`Compiler/OpCodes.DD`, lines ~140–187). **Verified**:

Language keywords (`KW_*`, 0–47): `include`, `define`, `union`, `catch`, `class`, `try`,
`if`, `else`, `for`, `while`, `extern`, `_extern`, `return`, `sizeof`, `_intern`, `do`,
`asm`, `goto`, `exe`, `break`, `switch`, `start`, `end`, `case`, `default`, `public`,
`offset`, `import`, `_import`, `ifdef`, `ifndef`, `ifaot`, `ifjit`, `endif`, `assert`,
`reg`, `noreg`, `lastclass`, `no_warn`, `help_index`, `help_file`, `static`, `lock`,
`defined`, `interrupt`, `haserrcode`, `argpop`, `noargpop`.

Asm keywords (`AKW_*`, 64–88): `ALIGN`, `ORG`, `I0`, `I8`, `I16`, `I32`, `I64`, `U0`, `U8`,
`U16`, `U32`, `U64`, `F64`, `DU8`, `DU16`, `DU32`, `DU64`, `DUP`, `USE16`, `USE32`, `USE64`,
`IMPORT`, `LIST`, `NOLIST`, `BINFILE`.

**Verified** (`Compiler/CompilerA.HH` lines ~239–287): the `KW_*` and `AKW_*` numbering
above.

## 2.10 Directives (`#`-prefixed)

**Verified** (`Compiler/Lex.HC`, lines ~688–1032; `Doc/PreProcessor.DD`):

| Directive | Semantics |
|-----------|-----------|
| `#include "file"` | Includes the file (no `<>` form). The file extension is defaulted to `.HC` (`ExtDft(...,"HC.Z")`). |
| `#exe { ... }` | Compile-time execution; the body runs at compile time and may call `StreamPrint()` to inject text into the stream being compiled. |
| `#define name body` | Defines a string const. Body may span lines with `\` continuation. No `#define` functions. |
| `#assert expr` | Prints a warning at compile time if the expression is not true. |
| `#if expr` | Includes code if the expression is true. |
| `#ifdef sym` | Includes code if the symbol is defined (in the define hash table). |
| `#ifndef sym` | Includes code if the symbol is not defined. |
| `#ifaot` | Includes code only in AOT mode. |
| `#ifjit` | Includes code only in JIT mode. |
| `#else` | Else branch of `#if`/`#ifdef`/`#ifndef`/`#ifaot`/`#ifjit`. |
| `#endif` | End of the conditional. |
| `#help_index "..."` | Sets the help index string for the file (used by the Help System). |
| `#help_file "..."` | Registers a help file (extension defaulted to `.DD`). |

**Verified** (`Compiler/Lex.HC` lines ~691–740):
- `#include` uses `ExtDft(cc->cur_str,"HC.Z")` and `FileRead()` to load the file.
- `#define` uses a `CHashDefineStr` hash entry and is stored in `cc->htc.define_hash_table`.
- `#ifdef`/`#ifndef` look up the symbol in the define hash table; `#if` calls
  `LexExpression()` and tests the result.
- `#ifaot`/`#ifjit` test `cc->flags & CCF_AOT_COMPILE`.
- `#exe` calls `PrsStreamBlk()` which executes the body as a `CmdLine` (compile-time
  command line).

### 2.10.1 `#include` semantics

**Verified** (`Compiler/Lex.HC`, lines ~698–710):
```
#include "file"
```
- The file is read via `FileRead()` and pushed on the `lex_include_stk` stack.
- If `RLf_DOC` is set in `sys_run_level`, the file is attached as a `.DD` doc instead.
- Include depth is tracked in `tmpf->depth` (`LexFilePush()`); the depth starts at -1
  and increments on each nested include.

### 2.10.2 `#define` semantics

**Verified** (`Compiler/Lex.HC`, lines ~710–806):
- The define name is a single identifier.
- The body is a single line or a multi-line string with `\` continuation.
- Comments (`//` and `/* */`) are stripped inside the body.
- Escape sequences inside the body are **not** processed (the body is stored verbatim
  as a `CHashDefineStr->data` string).
- The define is stored in `define_hash_table` and is expanded by the lexer when the
  identifier is encountered (`Compiler/Lex.HC` lines ~480–490).

### 2.10.3 `#exe {}` semantics

**Source-derived** (`Compiler/Lex.HC` line ~1030; `Compiler/PrsStmt.HC`, `PrsStreamBlk()`,
lines ~830–850):
- `#exe { ... }` executes the body at compile time as a `CmdLine` — the body is parsed
  and executed as if typed on the compiler's command line.
- `StreamPrint()` inside the body injects text into the stream of code being compiled
  (the `StreamBlk` is later `LexIncludeStr()`-ed into the stream).
- `#exe` blocks see a hash table that is reset to `Fs->hash_table` for locals, with
  `htc->next` pointing at the caller's context.

### 2.10.4 `#assert` semantics

**Source-derived** (`Compiler/Lex.HC` lines ~1025–1030):
- `#assert expr` lexes an expression and, if it evaluates to false, prints a warning
  via `LexWarn(cc,"Assert Failed ")`.

### 2.10.5 `#if`/`#ifdef`/`#ifndef`/`#ifaot`/`#ifjit` semantics

**Source-derived** (`Compiler/Lex.HC` lines ~813–1018):
- `#if` calls `LexExpression()` and, if the result is true, skips the `#else` branch.
- `#ifdef sym`/`#ifndef sym` check the define hash table for the symbol.
- `#ifaot`/`#ifjit` test `cc->flags & CCF_AOT_COMPILE`.
- Nested `#if`/`#ifdef`/`#ifndef`/`#ifaot`/`#ifjit` are handled by a counter (`j`)
  incremented/decremented on each nested directive.
- `#else` inside an `#if` is returned as `TK_ELSE` (so the parser sees the `#else`
  branch).
- `#endif` inside an `#if` is returned as `TK_ENDIF`.

## 2.11 The `$$` operator

**Source-derived** (`Compiler/Lex.HC` lines ~1100–1130; `Compiler/PrsExp.HC` lines
~705–720):
- `$$` is an escape character. Two `$$` signs together produce a literal `$$`.
- `$$` in a HolyC expression yields the current instruction address (in AOT, via
  `IC_ABS_ADDR`; in JIT, via `IC_RIP`). In an asm block it yields the asm instruction
  pointer (`aotc->rip`).
- `$$` in a class definition sets the member offset (see §2.12).
- `$$` inside a string literal is passed through as a literal `$$`.

## 2.12 The `$$=` operator (class offset)

**Source-derived** (`Compiler/PrsVar.HC`, lines ~430–460):
- Inside a class definition, `$$=` sets the current member offset.
- The offset can be a constant expression (e.g. `$$=-16;`, `$$=$$+256;`).
- The class can have negative offsets (via `neg_offset`) to allow members to be
  placed before offset 0.

## 2.13 Doc-mode (.DD) files

**Verified** (`Compiler/Lex.HC` `LexGetChar()` ~107–210; `Kernel/KernelA.HH`
~904–948 — 43 `DOCT_*` types + `DOCT_TYPES_NUM`=43):
- When the file is a `.DD` doc (with `LFSF_DOC` set), the lexer walks the doc's
  `CDocEntry` chain and synthesizes the token stream. Source-eligible entry types
  are gated by `cmp_type_flags_src_code` (`Compiler/Lex.HC`:322–323:
  `DOCT_TEXT|DOCT_TAB|DOCT_INS_BIN|DOCT_INS_BIN_SIZE`) plus the explicit switch
  cases below.
- `DOCT_TEXT` (0): emits the entry's `$`-code buffer if `LexDollar()` yields one
  (line_num=y+1), else the entry's `tag` text, else skips to the next entry.
- `DOCT_NEW_LINE` (1): produces `\n`; `line_num=doc_e->y+2` ("+1 because NEW_LINE
  is on prev line"); increments `cmp.compiled_lines`.
- `DOCT_TAB` (3): produces `\t`; `line_num=y+1`.
- `DOCT_INS_BIN` (38): produces `TK_INS_BIN`; `cc->cur_str` = a copy of
  `doc_e->bin_data->data` (size `bin_data->size`); prior `cur_str` freed.
- `DOCT_INS_BIN_SIZE` (39): produces `TK_INS_BIN_SIZE`; `cc->cur_i64` =
  `bin_data->size` (or 0).
- `DOCT_SHIFTED_Y` (25): `$`-code if available, else `TK_SUPERSCRIPT`
  (`attr<0`), `TK_SUBSCRIPT` (`attr>0`), or `TK_NORMALSCRIPT` (`attr==0`).
- `DOCT_MARKER` (6) / `DOCT_CURSOR` (5): skipped entirely.
- All other entry types (`default:` ~203–210): attempt `$`-code extraction, else
  skip to the next entry.
- The script tokens are re-mapped in ordinary mode: `TK_SUPERSCRIPT`→`>`,
  `TK_SUBSCRIPT`→`<`, `TK_NORMALSCRIPT`→`=` (`Compiler/Lex.HC` ~452–458), and are
  folded **into identifiers** as those characters (~478–492).

## 2.14 Preprocessor semantics — summary

**Verified** (`Doc/PreProcessor.DD`; `Compiler/Lex.HC`):

| Feature | Behavior |
|---------|----------|
| `#include "..."` | Inline inclusion; `.HC` extension defaulted; depth-tracked |
| `#exe {}` | Compile-time execution; may inject code via `StreamPrint()` |
| `#define` | String const; no functions; multi-line with `\` continuation |
| `#assert` | Compile-time warning if false |
| `#if` | Conditional inclusion; expression evaluated at compile time |
| `#ifdef`/`#ifndef` | Conditional inclusion based on definedness |
| `#ifaot`/`#ifjit` | Conditional inclusion based on AOT/JIT mode |
| `#help_index`/`#help_file` | Help-system metadata |
| `$$` | Escape; in expressions = inst address; in classes = member offset |

## 2.15 Undocumented behaviors

- `#define` bodies are stored verbatim and expanded by the lexer — there is **no**
  re-lexing of the body; tokens are not re-tokenized. (Inferred from
  `Compiler/Lex.HC` lines ~480–490.)
- The `.DD` doc path synthesizes tokens from doc entries; this is not documented in the
  `.DD` docs and is implementation-specific.
- `TK_TKS_NUM` is the count terminator, not a real token.
