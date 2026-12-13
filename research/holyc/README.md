# HolyC — Research Corpus

**Purpose.** Implementation-agnostic, evidence-backed research into the HolyC programming
language as implemented by the TempleOS toolchain, using `~/Documents/GitHub/TempleOS`
as the single authoritative, immutable reference. This corpus documents language
semantics, and explicitly separates them from compiler internals, runtime requirements,
operating-system dependencies, and architecture-specific behavior.

**Reference repository.**
`~/Documents/GitHub/TempleOS`
- Revision: `c26482bb6ad3f80106d28504ec5db3c6a360732c`
- Commit: `c26482b Fix corrupted Compiler.BIN, remove files that were not present in the final snapshot`
- Date: 2020-02-24
- The repository is **read-only** for the purposes of this corpus. Nothing under
  `research/holyc/` modifies, rewrites, or depends on any change to the reference tree.

**How to read this corpus.**
- Facts are tagged inline as **Verified** (confirmed by authoritative source or
  reproducible inspection), **Source-derived** (directly supported by inspected source),
  **Inferred** (reasoned from evidence), **Proposed** (recommended decision, not established),
  or **Unresolved** (insufficient evidence).
- Every consequential claim carries a source reference: file path, symbol, and line range.
- Examples are quoted or adapted from the reference tree; they are illustrative, not
  guaranteed to compile in isolation.
- Architecture-specific behavior is called out explicitly and isolated in
  `13-architecture-portability.md`. Nothing here should be read as "HolyC is an x86-64 language";
  the *language* is not, the *implementation* is.

**Corpus map**

| # | Document | Contents |
|---|----------|----------|
| 01 | [01-overview.md](01-overview.md) | What HolyC is, design philosophy, scope vs C/C++, repository/toolchain orientation |
| 02 | [02-lexical-grammar.md](02-lexical-grammar.md) | Lexer, tokens, identifiers, numbers, strings, char constants, comments, keywords, directives, `$$`, preprocessing semantics |
| 03 | [03-types-classes-layout.md](03-types-classes-layout.md) | Built-in types, classes, unions, arrays, memory layout, alignment, member offsets, `$$=`, meta-data, `sizeof`/`offset`, `lastclass` |
| 04 | [04-operators-expressions.md](04-operators-expressions.md) | Operator set, precedence, associativity, expressions, unary/binary/postfix, `$$`, casts, `defined()`, no-short-circuit booleans, range comparisons |
| 05 | [05-statements.md](05-statements.md) | Statements: blocks, if/else, for/while/do, switch (incl. sub-switch, null cases, ranges, unbound), goto, return, break, `lock{}`, `no_warn`, `try/catch`, asm blocks, labeled statements |
| 06 | [06-functions-scoping-linkage.md](06-functions-scoping-linkage.md) | Function declarations/definitions, return types, default args (incl. non-trailing), `...`/`argc`/`argv`, `static`, `public`, `extern`/`import`/`_extern`/`_import`, `_intern`, scoping rules, hash-table sym tables, `lastclass` |
| 07 | [07-calling-conventions.md](07-calling-conventions.md) | Argument passing (stack, caller-cleanup), return in RAX, `RET1`/`argpop`/`noargpop`, reg-var conventions, clobber masks, `interrupt`/`haserrcode`, calling external/JIT/AOT, `Call()`, `LastFun`, frame layout |
| 08 | [08-compile-time-execution.md](08-compile-time-execution.md) | `#exe {}` blocks, `StreamPrint`/`StreamExePrint`, compile-time execution semantics, `Option()`, JIT vs AOT, `.PRJ` → `.BIN`, hash-table semantics, `Cmp`/`ExePrint`/`ExeFile` |
| 09 | [09-exceptions-reflection.md](09-exceptions-reflection.md) | `throw`/`try`/`catch`, `Fs->except_ch`, `Fs->catch_except`, `PutExcept`, `Caller`, reflection (`ClassRep`, `DocForm`, `MemberMetaData`), `sizeof`/`offset`, `$$` in classes |
| 10 | [10-assembly.md](10-assembly.md) | Integrated asm: syntax, opcodes, labels, `USE16/32/64`, `ALIGN`, `ORG`, `DU8/16/32/64`, `DUP()`, `BINFILE`, `IMPORT`, `LIST/NOLIST`, `.BIN` format, `RET1`, `$$`, `@@` local labels, exports |
| 11 | [11-semantics-edge-cases.md](11-semantics-edge-cases.md) | Signedness/width rules, shifts, floats, `Carry`, undocumented behavior, quirks, warnings/errors, `no_warn`, function flags |
| 12 | [12-runtime-architecture.md](12-runtime-architecture.md) | Runtime requirements, OS dependencies, architecture (x86-64), ring-0, identity-mapped memory, heap/code-heap, JIT/AOT, .BIN loading, boot, tasks/threads, multi-core, interrupts |
| 13 | [13-architecture-portability.md](13-architecture-portability.md) | Which behaviors are language-intrinsic vs implementation-specific, portability constraints, instruction-set/register/width/endianness/alignment/calling-convention/memory-ordering/hardware assumptions |
| 14 | [14-compiler-pipeline.md](14-compiler-pipeline.md) | Compiler architecture: Lex → Prs → Opt → Back → Asm, intermediate codes, optimization passes, AOT/JIT paths, data structures |
| 15 | [15-examples.md](15-examples.md) | Minimal, documented HolyC examples demonstrating documented behavior |

**Appendix index**
- [appendices/operator-precedence.md](appendices/operator-precedence.md) — authoritative precedence table from `Compiler/CompilerA.HH` (PREC_*) + `Compiler/PrsExp.HC` (associativity)
- [appendices/tokens-keywords.md](appendices/tokens-keywords.md) — full token and keyword lists
- [appendices/asm-opcode-categories.md](appendices/asm-opcode-categories.md) — asm opcode families (summary)

**Audit report.** See [AUDIT.md](AUDIT.md) for the independent audit of this corpus
against the reference repository — corrections applied, additions made, and remaining
uncertainties.

**Provenance and fidelity.** All references cite `Compiler/`, `Kernel/`, `Adam/`, `Demo/`, `Doc/`, and `Kernel/KernelA.HH` of the reference tree. No claim is made beyond the inspected sources. Where the docs and the compiler disagree (e.g. float handling, the "no F32" note), the discrepancy is recorded, not smoothed over.

**Discrepancies and open questions**

The following discrepancies between the documentation and the compiler were recorded
during research and are documented in the relevant section:

1. **`sizeof`/`offset` levels** — `Doc/HolyC.DD` says both accept one level of member
   vars; the source in `Compiler/PrsExp.HC` (`PrsSizeOf()` and `PrsOffsetOf()`)
   allows multiple levels of member access via `while (Lex(cc)=='.')` loops.
2. **F32** — `Doc/HolyC.DD` says "no F32 float"; the source agrees in effect:
   `RT_F32`/`RT_UF32` are marked `//Not implemented`/`//Fictitious`
   (`Kernel/KernelA.HH`:1575–1576) and F32 is absent from `internal_types_table`
   (`Compiler/CInit.HC`:1–17). F64 is the only floating type. No discrepancy
   remains — resolved during the closure pass (AUDIT.md §3.3).
3. **`#define` directives and `#ifdef`/`#ifndef`** — the doc lists `#define` as a
   preprocessing directive; the source treats `#define` as a lexical extension, not
   a separate preprocessor pass.
4. **`lock{}`** — `Doc/HolyC.DD` says "a little shoddy"; the source applies `LOCK`
   prefixes to *relevant* instructions only.
5. **`try`/`catch`** — `try`/`catch` forces all local vars to `noreg`
   (`cc->flags|=CCF_NO_REG_OPT`); this is a TODO in the source and is not documented.
   The `interrupt` flag is NOT automatically set on try/catch functions — it is set
   by the `interrupt` keyword only.
6. **`#exe {}` block hash-table reset** — the `#exe` block sees a hash table that is
   reset to `Fs->hash_table` for locals, with `htc->next` pointing at the caller's
   context. This is undocumented.
7. **Short-circuit booleans** — `Doc/GuideLines.DD`:77,79 says "In-order, short
   circuit logic is assumed", but the backend evaluates **both** operands of
   `&&`/`||`/`^^` before testing either (`Compiler/BackB.HC` `ICAndAnd`/`ICOrOr`/
   `ICXorXor` ~30–100). No short-circuit exists in codegen. Resolved during the
   closure pass (AUDIT.md §3.7; `04-operators-expressions.md` §4.6;
   `conformance/03-expressions.md` HC-EXP-16a).

**Conformance specification.** A requirement-level conformance spec derived from
the same reference lives in [conformance/](conformance/README.md):
`01-lexical.md` (HC-LEX), `02-types.md` (HC-TYP), `03-expressions.md` (HC-EXP),
`04-statements.md` (HC-STM), `05-functions.md` (HC-FUN), `06-errors.md` (HC-ERR),
`07-architecture.md` (HC-ARC / runtime & OS boundaries), and
`08-test-cases.md` (22 minimal test cases with expected results and citations).
All expected results are Source-derived (no implementation was executed).

**Comparative follow-on.** A ZealC-vs-HolyC comparative research project built on
this baseline lives in [../zealc/](../zealc/README.md) (ZealOS `15c29eb0` vs
TempleOS `c26482b`): difference catalog (`ZC-DIFF-*`), inline-asm/opcode
deltas (`ZC-INS-*`), module/runtime deltas, a requirement-by-requirement mapping
of the `HC-*` specs below to ZealC status, comparative test cases (`TZ-*`), and
unresolved findings (audit closure in `../zealc/AUDIT.md`). Headline: the HolyC
language core is semantically identical in ZealC (parsers/back ends are
structural 0-diffs after rename normalization); all `HC-EXP-*`/`HC-STM-*`/`HC-FUN-*`
requirements and test cases T1–T23 carry over unchanged, with the exceptions
catalogued in `../zealc/05-conformance-impact.md`.
