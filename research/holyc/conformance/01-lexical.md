# HC-LEX — Lexical Conformance

Source of truth: `Compiler/Lex.HC`, `Compiler/LexLib.HC`, `Kernel/KernelA.HH`
(token codes ~2079–2122; char bitmaps `Kernel/StrA.HC` ~325–395).
All requirements Source-derived (revision `c26482b`).

## 1. Character set and streams

- **HC-LEX-01.** Source may be a plain text file or a DolDoc (`.DD`) document.
  In `.DD` mode the lexer walks `CDocEntry` records and synthesizes a token stream
  from doc-entry types (`Compiler/Lex.HC` `LexGetChar()` ~107–210). The doc-entry
  types that produce source characters are `DOCT_TEXT` (0), `DOCT_NEW_LINE` (1 →
  `\n`), `DOCT_TAB` (3 → `\t`), `DOCT_INS_BIN` (38 → `TK_INS_BIN`),
  `DOCT_INS_BIN_SIZE` (39 → `TK_INS_BIN_SIZE`), `DOCT_SHIFTED_Y` (25 →
  superscript/subscript/normalscript re-interpretation or `$$` code). Full list of
  43 `DOCT_*` codes: `Kernel/KernelA.HH`:904–948.
- **HC-LEX-02.** In doc mode, only entries whose type bits are in
  `cmp_type_flags_src_code` (`Compiler/Lex.HC`:322–323: `DOCT_TEXT`, `DOCT_TAB`,
  `DOCT_INS_BIN`, `DOCT_INS_BIN_SIZE`) plus the explicit cases above contribute to
  the character stream.

## 2. White space

- **HC-LEX-03.** `char_bmp_white_space` = {0x20 space, 0x09 tab, 0x0a LF, 0x0d CR,
  0x1f `CH_SHIFT_SPACE`} (`Kernel/StrA.HC` ~325–330). 0x0b (VT) and 0x0c (FF) are
  **not** white space in HolyC.
- **HC-LEX-04.** `char_bmp_non_eol_white_space` = {0x20, 0x09, 0x1f} (no CR/LF).
- **HC-LEX-05.** `char_bmp_non_eol` = every character except 0x00, 0x0a, 0x0d
  (`Kernel/StrA.HC`). Identifiers/strings cannot span a raw LF or CR.

## 3. Comments

- **HC-LEX-06.** `//` starts a comment to end-of-line (the line-scan path excludes
  CR/LF per HC-LEX-05).
- **HC-LEX-06a.** `/* */` comments exist and are **nestable**: `/*` is a dual token;
  the lexer keeps a depth counter `j`, incrementing on each `/*` and decrementing on
  each `*/` (including `//*`/`*/*` cross sequences via the `lex_check_comment`
  re-scan), and skips to EOF with an error if the comment is unterminated
  (`Compiler/Lex.HC` ~1119–1145). Unterminated comment at EOF returns `TK_EOF`
  silently (`return cc->token=TK_EOF`, :1125/:1128/:1131) — no diagnostic.
- **HC-LEX-06b.** A lone `$` not followed by `$` scans forward to the next `$` or
  EOF and discards the span (`Compiler/Lex.HC` ~1096–1113) — this is the doc-mode
  tag/skip mechanism leaking into the general lexer path.

## 4. Identifiers

- **HC-LEX-07.** First character: `A`–`Z`, `a`–`z`, `_`, or bytes 128–255
  (`Compiler/Lex.HC` ~465–472 `case 'A'...'Z': case 'a'...'z': case '_': case 128...255:`).
- **HC-LEX-08.** Continuation: `char_bmp_alpha_numeric`
  (`Kernel/StrA.HC`:330–333 — digits, `@`, `A`–`Z`, `[`–`_`, `a`–`z`, `{|}~`
  class bytes; notably **not** the literal `>`/`<`/`=` characters) plus the
  doc-mode script tokens re-mapped into identifiers: superscript (0x001)→`>`,
  subscript (0x002)→`<`, normalscript (0x003)→`=` (`Compiler/Lex.HC` ~478–492).
  This mapping applies only in `.DD` source mode where those token codes are
  synthesized; in plain text `a>b` is three tokens.
- **HC-LEX-09.** Identifier length is limited to `STR_LEN` characters; exceeding it
  raises `"Ident limited to STR_LEN chars at "` (`Compiler/Lex.HC`:476).
- **HC-LEX-10.** In `.DD` mode an identifier that resolves to a `HTT_DEFINE_STR`
  hash entry is expanded by `LexIncludeStr()` unless `CCF_NO_DEFINES` is set
  (`Compiler/Lex.HC` ~503–510). This is the `#define` mechanism — a lexer-level
  substitution, **not** a preprocessor pass.

## 5. Integer literals

- **HC-LEX-11.** Decimal: a run of `char_bmp_dec_numeric` digits; token `TK_I64`,
  value in `cc->cur_i64` (`Compiler/Lex.HC` ~548–557).
- **HC-LEX-12.** Hexadecimal: `0x`/`0X` prefix; **case-insensitive** digits (input
  is `ToUpper`-ed) (`Compiler/Lex.HC` ~515–534).
- **HC-LEX-13.** Binary: `0b`/`0B` prefix; digits `0`/`1` only (`Compiler/Lex.HC`
  ~535–546).
- **HC-LEX-14.** Integer literals have no suffixes and no type narrowing at the
  lexical level: the token is always 64-bit `TK_I64`.
- **HC-LEX-15.** A digit run followed by `.` or `e`/`E` becomes a float (HC-LEX-18).
  A digit run followed by `..` stays an integer: the lexer detects the second `.`
  (`ch=='.'` after consuming one `.`) and jumps to `lex_is_int` with
  `CCF_LAST_WAS_DOT` set (`Compiler/Lex.HC` ~559–566). This makes `case 1..5:` work
  (HC-STM-06).

## 6. Floating literals

- **HC-LEX-16.** There is exactly one floating type, `F64` (`Doc/HolyC.DD`:18–19
  "double / no F32 float"; `Compiler/CInit.HC` `internal_types_table` has no F32;
  `RT_F32` 12 / `RT_UF32` 13 are marked `//Not implemented` and `RT_UF64` 15
  `//Fictitious` in `Kernel/KernelA.HH`:1575–1578).
- **HC-LEX-17.** Float forms: `d+.d*`, `d.`, `.d` is **not** a form (a leading `.`
  is the member/case-range operator); exponent `e`/`E` with optional `-` only —
  a `+` exponent sign is **not** accepted (the exponent parser checks only `ch=='-'`,
  `Compiler/Lex.HC` ~580–604). Value computed as `mantissa * Pow10I64(±(exp-frac))`
  in `F64` arithmetic; token `TK_F64`, value in `cc->cur_f64`.
- **HC-LEX-18.** `1.` lexes as float `1.0`, not integer `1` (`Compiler/Lex.HC`
  ~559–570: single `.` enters `lex_float_start`).

## 7. String literals

- **HC-LEX-19.** `"..."` produces `TK_STR`; the content is accumulated across
  `LexInStr()` calls until `str_done` (`Compiler/Lex.HC` ~608–629). Escape handling
  is in `LexInStr` (`Compiler/LexLib.HC`): `\\`, `\"`, `\n`, `\r`, `\t`, `\0`,
  `\x`-style escapes and `$$`-dollar handling occur there.
- **HC-LEX-20.** `""` (empty string) is significant: it signals that a following
  string is a *variable* format string (`Doc/HolyC.DD`:35 area; consumed by the
  `Print`/`StrPrint` machinery, see `../06-functions.md`). At the lexical level it
  is a valid `TK_STR` of length 0.

## 8. Character constants

- **HC-LEX-21.** `'...'` produces `TK_CHAR_CONST`; up to **8 characters** are
  consumed; a 9th raises `"Char const limited to 8 chars at "`
  (`Compiler/Lex.HC` ~631–684). The 8 chars pack into a `U64`-shaped union `k`
  (byte-per-slot, `k.u8[j]`).
- **HC-LEX-22.** `''` (empty char const) is **valid** and has value 0: the loop
  breaks immediately on the closing `'` with `k` zero-initialized (`Compiler/Lex.HC`
  ~633–635, 684).
- **HC-LEX-23.** Escapes inside char consts: `\0 \' \` \" \\ \d`(=`$$`) `\n \r \t`
  and `\x`/`\X` with exactly two hex digits (fallback pushback on non-hex).
  An unknown escape yields a literal backslash and pushback of the escape character
  (`Compiler/Lex.HC` ~640–677 `default:` case).
- **HC-LEX-24.** `$$` inside a char const emits a literal `$` byte; a following `$$`
  is pushed back (`Compiler/Lex.HC` ~671–674).

## 9. Dollar-sign rules

- **HC-LEX-25.** `$$` is the escape for a literal `$`; a single `$` begins a
  system-symbol reference (`Fs->...`, `Gs->...`) resolved through the kernel hash
  table (`Doc/HolyC.DD`:222; `Compiler/Lex.HC` dollar handling).

## 10. Preprocessor-style directives (lexer-resolved)

These are **not** a preprocessing pass; they are recognized inline by the lexer
(`Compiler/Lex.HC`):

- **HC-LEX-26.** `#include "file"` — pushes a new lex file (`Compiler/Lex.HC`
  ~698–740). Reference-quirk: after a `Cd` command a `#include` needs a doubled
  semicolon (`Doc/Quirks.DD`).
- **HC-LEX-27.** `#define name value` — inserts a `HTT_DEFINE_STR` entry; textually
  substituted at HC-LEX-10.
- **HC-LEX-28.** `#assert expr` — evaluated at compile time (`Compiler/Lex.HC` ~1042).
- **HC-LEX-29.** Conditional compilation: `#if`, `#ifdef`, `#ifndef`, `#ifaot`,
  `#ifjit`, `#endif` — `#ifaot` true in AOT-compile mode, `#ifjit` true in JIT
  (interactive) mode (`Compiler/Lex.HC`:961, 990; `Adam/DolDoc/DocCodeTools.HC`:20
  confirms the set).
- **HC-LEX-30.** `#help_index "..."`, `#help_file "..."` — documentation metadata,
  no code effect (`Compiler/Lex.HC` ~1025, 1036).

## 11. Token inventory

- **HC-LEX-31.** The token set is the `TK_*` range 0x000–0x127
  (`Kernel/KernelA.HH` ~2079–2122), enumerated in
  `../appendices/tokens-keywords.md`. Conformance includes the doc-mode-only tokens
  `TK_SUPERSCRIPT` (0x001), `TK_SUBSCRIPT` (0x002), `TK_NORMALSCRIPT` (0x003),
  which re-map to `>`, `<`, `=` in ordinary mode (`Compiler/Lex.HC` ~452–458).
