# HolyC Language Conformance Specification

**Status.** Research-stage conformance specification derived from the TempleOS
reference implementation. This is a *research artifact*, not an implementable
compiler design; it defines what a HolyC-conforming frontend must accept and how
observable behavior is defined, without proposing implementation strategies.

**Authoritative reference.** `~/Documents/GitHub/TempleOS` (read-only),
revision `c26482bb6ad3f80106d28504ec5db3c6a360732c` (commit `c26482b`, 2020-02-24).
All line numbers refer to that revision.

**Evidence standard.** Because no HolyC implementation was executed during this
research, **every expected result in this specification is Source-derived**, not
experimentally verified. Where the reference documentation (`Doc/*.DD`) and the
reference source (`Compiler/*`, `Kernel/*`) disagree, both are cited and the
discrepancy is recorded — the source is treated as the operative behavior of the
reference implementation, and the doc as intent. Nothing here has been run.

**Requirement IDs.** Each normative statement carries an ID of the form
`HC-<area>-<n>` (e.g. `HC-LEX-03`). Areas: `LEX` (lexical), `TYP` (types),
`EXP` (expressions/operators), `STM` (statements), `FUN` (functions/linkage),
`ERR` (error conditions), `ARC` (architecture/runtime dependencies).

**Scope boundary.** Requirements are split into:
- **Language-conformance** (architecture-independent): what the *language* defines.
- **Reference-implementation** (x86-64-specific): behavior of the TempleOS
  compiler/kernel that is not a language requirement (see `07-architecture.md`).

---

## Document map

| File | Content |
|------|---------|
| `01-lexical.md` | Tokens, literals, identifiers, preprocessing (`#`-directives), comments, char bitmap rules |
| `02-types.md` | Built-in types, classes, unions, packed layout, `sizeof`/`offset`, type names |
| `03-expressions.md` | Operators, precedence, associativity, evaluation-order observables, lvalues |
| `04-statements.md` | Every statement form: `if/else`, `while`, `do..while`, `for`, `switch/case..end`, `try/catch`, `throw`, `lock{}`, `asm`, labels/`goto`, `nowarn`, expression statements |
| `05-functions.md` | Function definitions, args, default args, `lastclass`, `extern`/`_extern`, linkage, scoping, flags (`argpop`, `interrupt`, …) |
| `06-errors.md` | Catalog of compile-time diagnostics and the conditions that raise them |
| `07-architecture.md` | What is language vs. x86-64 implementation vs. runtime/OS requirement |
| `08-test-cases.md` | Minimal test cases with expected results and citations |

## Conformance levels

1. **Level 0 — Lexical conformance**: a frontend tokenizes any valid HolyC stream
   exactly as `Compiler/Lex.HC` specifies.
2. **Level 1 — Syntactic conformance**: the frontend accepts/rejects exactly the
   grammar of `Compiler/PrsStmt.HC`, `PrsExp.HC`, `PrsVar.HC`.
3. **Level 2 — Semantic conformance**: names resolve, `sizeof`/`offset` compute,
   and diagnostics match `06-errors.md`.
4. **Level 3 — Behavioral conformance**: observable behavior matches the reference
   compiler's intermediate-code semantics as documented in the main corpus
   (`../07-calling-conventions.md`, `../11-semantics-edge-cases.md`). This level is
   only fully definable relative to an x86-64 code-generation target because the
   reference has no other backend.

A conforming implementation must satisfy Levels 0–2 fully; Level 3 requires an
agreement on the observable-behavior subset listed in `07-architecture.md`.

## Known conformance gaps in the reference itself

These are documented so that a conforming implementation is not forced to
reproduce bugs; each is a *reference-implementation* behavior, not a language rule:

- The lexer's hex digit accumulation `i<<4+ch-'0'` (`Compiler/Lex.HC` ~519) relies
  on HolyC precedence (`<<` binds tighter than `+`), so it computes `(i<<4)+(ch-'0')`
  — correct under HolyC rules, but it would be wrong under C precedence. The
  precedence table in `../appendices/operator-precedence.md` is therefore a
  conformance-relevant fact, not a curiosity.
- `Doc/HolyC.DD` states `sizeof`/`offset` accept "only one level of member vars"
  (:232), but `PrsSizeOf`/`PrsOffsetOf` (`Compiler/PrsExp.HC` ~303–381) loop over
  `.` and accept multiple levels. The corpus follows the source; implementations
  must pick one and document the choice. This spec marks the requirement
  `HC-TYP-08` as **source-authoritative with doc discrepancy**.
- `Doc/Quirks.DD` documents several behaviors that are limitations of the reference
  compiler (one `extern` per symbol; `Cd` + `#include` needing `;;`; `|=` on
  narrow hardware pointers coding a 32-bit `Bts`). These are recorded in
  `07-architecture.md` as reference-implementation notes.
