# 01 — Overview

## What HolyC is

HolyC is a small, modern, non-preemptive multi-tasking, ring-0-only systems language
used to write TempleOS itself. It is "more than C and less than C++"
(`Doc/Glossary.DD`, "HolyC" entry): it borrows C++-style default arguments, uses
`class` in place of `struct`, has **no `typedef`** (classes replace it), has different
operator precedence than C, has **no `main()`**, and has `sizeof()`/`offset()`
built-in helpers for classes. It is not a portability-first language; it is a
language built to be compiled by the TempleOS compiler into TempleOS, with JIT and AOT
modes.

**Verified** (`Doc/Glossary.DD`, "HolyC" entry): "HolyC is more than C and less than C++.
It has the default args of C++ and uses class in place of struct. It uses U0,U8,U16,U32,I64
and I0,I8,I16,I32,I64 for signed and unsigned ints. It has different operator precedence.
It has PASCAL-like function calls with no parens, but requires an & when referring to
function addresses."

### Design philosophy

- **No main().** Top-level statements are executed at start-up, in source order, for
  both JIT and AOT. (`Doc/HolyC.DD`; `Doc/Glossary.DD`, "AOT Compile Mode".)
- **JIT and AOT compilation.** Both modes are real compilers, not interpreters
  (`Doc/Features.DD`; `Doc/Glossary.DD`). JIT places code and data in heap-allocated
  memory ready for in-place execution; AOT produces a flat `.BIN` file with a 32-byte
  `CBinFile` header and a patch table trailing (`Compiler/CMain.HC`, `Cmp()`).
- **No type checking.** (`Doc/HolyC.DD`.) The compiler does not type-check expressions;
  it is a loose, dynamically-ish typed system with 64-bit arithmetic throughout.
- **No preprocessor pass.** The parser front-end calls `Lex()`, which has the
  preprocessor built in (`Doc/PreProcessor.DD`).
- **No `#define` functions.** "I'm not a fan" (`Doc/HolyC.DD`).
- **No bit fields**, but there are `U64i`-style sub-int unions and bit-access routines
  (`Doc/HolyC.DD`, `Doc/Bit.DD`).
- **No F32.** `F64` is the only floating type. (`Doc/HolyC.DD`:18–19;
  `RT_F32`/`RT_UF32` marked `//Not implemented` in `Kernel/KernelA.HH`:1575–1576;
  `F32` absent from the `internal_types_table`, `Compiler/CInit.HC`:1–17.)
- **No `continue` statement**; use `goto`. (`Doc/HolyC.DD`.)
- **No `typedef`**; use `class`. (`Doc/HolyC.DD`.)
- **No short-circuit `&&`/`||`**: the backend evaluates both operands before
  testing either (`Compiler/BackB.HC` `ICAndAnd`/`ICOrOr`). The docs' "short
  circuit logic is assumed" (`Doc/GuideLines.DD`:77) is a coding guideline, not a
  description of codegen. See [04-operators-expressions.md](04-operators-expressions.md).

### Relationship to C / C++

HolyC is *not* a superset of C or C++ in the C-family sense. It shares C's syntax family
(`{`, `}`, `;`, `for`, `while`, `if`, `switch`, `goto`, `return`, `break`, `case`, `default`,
`//` and `/* */` comments) but diverges in precedence, lacks `main()`, lacks `typedef`,
lacks `bit fields`, lacks `continue`, and lacks a preprocessor. It is closer to a Pascal-C
hybrid with C++-style default arguments.

### Repository orientation

The reference tree is a full operating system. The HolyC-relevant parts:

- `Compiler/` — the compiler itself, written in HolyC. This is the ground truth for
  language semantics.
- `Kernel/` — the TempleOS kernel (AOT compiled to `Kernel.BIN`).
- `Adam/` — the non-kernel OS layer (JIT compiled at boot).
- `Doc/` — HolyC documentation in a custom `.DD` format.
- `Demo/` — sample HolyC programs (e.g. `Demo/Exceptions.HC`, `Demo/SubIntAccess.HC`).
- `Kernel/KernelA.HH` — the built-in types, classes, hash-table structures, and the
  `CBinFile` header format.

**Verified** (`Compiler/Compiler.PRJ`): the compiler itself is compiled AOT via
`BootHDIns()` → `Cmp("/Compiler/Compiler")`.

## Scope of this corpus

This corpus documents **language semantics** — what the source code means — and, where
relevant, the compiler's implementation of those semantics. It does not document the
TempleOS operating system beyond what is needed to understand HolyC. It does not
prescribe implementation strategy.
