# 01 — Architecture

Evidence tags used throughout: **[S]** Source-derived (corpus citation to the
reference trees), **[I]** Inferred, **[P]** Proposed (engineering decision, not
established fact), **[U]** Unresolved.

## 1. Purpose and scope

A portable compiler for **HolyC** (primary dialect, TempleOS `c26482b`
semantics) and **ZealC** (ZealOS `15c29eb` semantics), written in idiomatic
Rust (Edition 2024), producing JIT and AOT code for x86-64 and AArch64.

**In scope:** the language as documented in `../research/holyc/` (lexer,
directives, types/layout, expressions, statements, functions/linkage,
exceptions, inline asm on x86-64), the ZealC deltas in `../research/zealc/`,
a permissive runtime support library, and a conformance harness driven by the
corpus test cases.

**Non-goals (v1):** OS kernels or ring-0 support; interop with prebuilt
TempleOS `.BIN`/ZealOS `.ZXE` modules; the `#exe {}` compile-time execution
feature (design sketch only, §7.4); global-asm `.BIN` data generation (doc
`10` `ORG`/`BINFILE` mode); `.PRJ`/`.MAP` project tooling; a HolyC standard
library beyond the minimal runtime (the original "standard library" is the
OS kernel — an embedder concern, §6); native debug info beyond symbol names;
LTO/PGO; fuzzing. Each deferred item is listed with rationale in
`04-roadmap.md` §3.

## 2. Design drivers from the research corpus

Every architectural consequence below is anchored to the corpus. Facts marked
**[S]** are documented in `../research/holyc/` with reference-tree citations;
their *expectations* remain Source-derived (not experimentally verified —
`03-conformance-and-testing.md` §1).

| # | Language fact (citation) | Architectural consequence |
|---|--------------------------|---------------------------|
| F1 | No `main()`; programs are modules whose entry the OS calls **[S]** `holyc/01`, `HC-FUN-*` | Driver requires an explicit entry symbol (§8.2) **[P]** |
| F2 | No separate preprocessor pass; `#include`, `#define` (string consts only, `\` continuation, no function macros), `#assert`, `#if/#ifdef/#ifndef/#ifaot/#ifjit/#else/#endif`, `#help_index`, `#help_file` handled *inside the lexer*; one-token lookahead makes a trailing `;` after directives sometimes necessary **[S]** `holyc/02` §2.1, §2.10; `HC-LEX-26…28` | Directive handling lives in the lexer stage, faithfully including the lookahead quirk; `#ifaot`/`#ifjit` make compile mode a lexer-visible property (§3) |
| F3 | `#exe {}` bodies execute at compile time as `CmdLine`s; `StreamPrint` injects text into the stream being compiled; hash-table reset quirk **[S]** `holyc/02` §2.10.3, `holyc/08`, `holyc/README` note 6 | Deferred (D8). Design sketch: reuse the JIT with compiler-host services (§7.4) |
| F4 | No type checking; types drive layout and codegen, mismatches are reinterpreted, not rejected **[S]** `holyc/03`, `holyc/11`, `HC-TYP-*`, `HC-FUN-*` | Sema assigns types permissively; type mismatches produce warnings or implicit reinterpret nodes, never hard errors except the documented ones (§5.3) |
| F5 | Classes are **packed**; no bit fields; `sizeof`/`offset` accept multi-level member access **[S]** `holyc/03`, `holyc/README` note 1, `HC-TYP-*` | Layout engine in sema/MIR owns all struct layout; backend never sees aggregate layout decisions (§5.2) |
| F6 | F64 is the only float type (no F32) **[S]** `holyc/03`, `holyc/README` note 2 | One float width in IR; simplifies const-eval and lowering |
| F7 | No short-circuit `&&`/`||`/`^^` — both operands always evaluated **[S]** `holyc/04` §4.6, `HC-EXP-16a`, `BackB.HC` `ICAndAnd`/`ICOrOr`/`ICXorXor` ~30–100 | MIR emits both operand subexpressions unconditionally; *no* branch-shortcutting optimization may be added without a corpus re-check |
| F8 | No ternary, no `continue`; `do..while` requires trailing `;`; casts are postfix-only **[S]** `holyc/04`, `holyc/05`, `HC-STM-*`, `HC-EXP-*` | Parser grammar quirks; conformance tests enforce acceptance/rejection precisely |
| F9 | `switch`: bare auto-numbered cases, `lo..hi` ranges with `0 < hi-lo+1 <= 0xFFFF` and `lo` clamp when `0 < lo <= 16`, duplicate-case error, `default` spelling only, `start:`/`end:` sub-switch groups with epilogue fall-through, no-`default` resumes after the switch **[S]** `holyc/05` §5.7 (post-audit), `HC-STM-05…11, 19`, T8–T10, T23, TZ-16 | Switch semantics are frontend/MIR responsibilities (diagnostics + jump artifacts); codegen emits a table or branch tree — the *observable* behavior (range errors, epilogue fall-through, post-switch resume) is what conformance pins |
| F10 | `goto` with in-function labels; duplicate-label error; `try`/`catch`/`throw` (payload ≤ 8 bytes), `try` forces locals to memory, caller-capture depth `TASK_EXCEPT_CALLERS 8` in both trees **[S]** `holyc/05`, `holyc/09`, `HC-STM-12…15`, `ZC-DIFF-12` | Software exception frames (§5.4); label table in sema |
| F11 | Inline asm is x86-specific: `OpCodes.DD`-driven assembler, `USE16/32/64`, `ALIGN`, `ORG`, `DU8/16/32/64`, `DUP()`, `@@` local labels, `RET1`, documented encoder quirks (U3 MOVHLPS/MOVLHPS `XMM128` kludge `OpCodes.DD`:315–316; U10 REX-from-register-number without clamping) **[S]** `holyc/10`, `zealc/03`, `ZC-INS-*`, `zealc/07` U3/U10 | Separate `holyc-asm` crate; in-function blocks become out-of-line islands (§7.3); AArch64 targets reject `asm{}` with a documented diagnostic (arch separation) |
| F12 | ZealC adds builtin `PopCount` → `IC_POPCNT` `0xB9`, emitted `48 F3 48 0F B8 C0` by the reference compiler; no CPUID gating exists in either tree **[S]** `zealc/02` ZC-DIFF-06, `zealc/03`, U4 | Target capability table: `popcnt` instruction where available, software fallback otherwise; byte-exact reference emission is *not* a language requirement (§6.3) |
| F13 | Dialect deltas: `PTR_STARS_NUM` 4→3 (parser-enforced, `PrsVar.HC`:306,327 ↔ `ParseVar.ZC`:341,365); extensions `HC.Z→ZC`, `DD.Z→DD`, `PRJ.Z→PRJ`, `MAP.Z→MAP`, `BIN.Z→ZXE`, `OpCodes.DD.Z→OpCodes.DD`; `OPTf_DECIMAL_ONLY` lexer option (default off, opt-in; `0xFF` lexes as `0` then identifier `FF` — `Lex.ZC`:617–661); `#define NONE 0` kernel header; `KW_DFT`→`KW_DEFAULT` macro-level (id 24 both); diagnostic wording deltas (`#assert`/paren warnings gain file:line); module signature `TOSB`→`ZXE` (deferred) **[S]** `zealc/02` ZC-DIFF-01/02/03/07/09/10, `zealc/04` ZC-MOD-* | Dialect spec vs compiler option split (§4); single frontend |
| F14 | Core language is semantically identical between dialects (parsers/back ends 0-diff after rename normalization) **[S]** `zealc/01` §4, `zealc/02` ZC-DIFF-13, `zealc/05` | One frontend, one MIR, one codegen path; dialect affects lexer constants, builtins, extensions, and message templates only |
| F15 | Internal calling convention (stack args, caller cleanup, RAX return, `RET1`/`argpop`) is a compiler/IC-machine implementation detail; portability analysis treats it as implementation-specific **[S]** `holyc/07`, `holyc/13` | C ABI for all functions/externs (§8.1) **[P]**; internal ABI documented, not reproduced |
| F16 | Platform assumptions: x86-64, little-endian, 64-bit pointers, identity-mapped kernel memory, ring-0 **[S]** `holyc/12`, `holyc/13`, `HC-ARC-*` | LP64-LE assumed for AArch64 (layout-compatible); kernel-specific assumptions (ring-0, identity mapping) are *host* concerns outside the compiler (§6) |
| F17 | 82 diagnostic conditions identical across dialects; wording deltas catalogued; `no_warn` suppresses warnings in scope; error/warning counts drive compiler exit status **[S]** `zealc/02` ZC-DIFF-08/09/10, `holyc/05` (`no_warn`), `holyc/11`, `HC-ERR-*` | Diagnostics registry with stable IDs + per-dialect templates (§7) |
| F18 | `lock{}` applies `LOCK` prefixes to relevant instructions (x86-specific); `interrupt`/`haserrcode` function flags are x86 attribute-level **[S]** `holyc/05`, `holyc/README` note 4, `holyc/06` | Capability-gated codegen behavior; non-x86 targets: documented warning, semantics otherwise unchanged **[P]** |

## 3. Compiler stages

```
 source text
   │  dialect spec + compiler options (mode: jit|aot; target triple)
   ▼
 ┌────────────────────────────── holyc-frontend ──────────────────────────────┐
 │ LEXER      tokens, char bitmaps, literals, nested /* */ comments,          │
 │            directives (#include #define #assert #if-family #help_*),       │
 │            one-token-lookahead facade quirk (F2)                           │
 │   ▼                                                                        │
 │ PARSER     recursive-descent → AST (arena-allocated, spans on every node)  │
 │            grammar quirks: postfix casts, no ternary, do..while ';',       │
 │            bare-case switch, start:/end: groups, labeled statements        │
 │   ▼                                                                        │
 │ SEMA       scopes, symbol tables, permissive types & layout (F4/F5),       │
 │            function signatures & default args (incl. non-trailing),        │
 │            extern/import/_extern/_import/_intern, label tables,            │
 │            diagnostic emission (82-condition registry, F17)                │
 └──────────────────────────────────┬─────────────────────────────────────────┘
                                    ▼
 ┌──────────────────────────────── holyc-mir ─────────────────────────────────┐
 │ MIR build: typed CFG, explicit conversions/reinterprets, no-short-circuit  │
 │ lowering (F7), switch artifacts, exception-frame nodes, goto/label CFG     │
 │ passes: const-eval (global initializers, #assert, case ranges), layout     │
 │ verification, dead-code removal (minimal; no optimizer framework)          │
 └──────────────────────────────────┬─────────────────────────────────────────┘
                                    ▼
 ┌─────────────────────────────── holyc-codegen ──────────────────────────────┐
 │ per-function lowering to Cranelift IR → Cranelift optimizer (as-is)        │
 │ target capability table; asm islands (F11) via holyc-asm stubs             │
 └───────────────┬──────────────────────────────────────┬─────────────────────┘
                 ▼                                      ▼
        JIT: cranelift-jit                    AOT: cranelift-object
        (symbol resolver hook)                (+ system linker)
```

**Why not clone the IC machine.** The reference compiler's intermediate codes
(`IC_*`, `Back*.HC`, `OptPass*.HC`) are an internal implementation
**[S]** `holyc/14`. Observable language behavior is fully specified by the
corpus conformance requirements. Reproducing the IC machine would import its
accidents (e.g. the `%o` silently-discarded quirk is *documented behavior* and
is preserved; the encoder quirks U3/U10 are preserved *only* inside
`holyc-asm` where byte-level output is the observable artifact) without
buying fidelity elsewhere. **[P]**

**Directive/mode interaction.** `#ifaot`/`#ifjit` require the lexer to know
the compile mode (F2) — the mode is part of the `CompilerOptions` passed to
the frontend, not a global.

## 4. Dialect handling: one frontend, two specs

`ZC-DIFF-13`/`zealc/01` §4 establish that the two dialects share one grammar
and semantics; every catalogued difference is one of three kinds. The frontend
takes a `DialectSpec` (compile-time constant table) and a `CompilerOptions`
(struct); nothing else is dialect-aware.

| Kind | Contents | Mechanism |
|------|----------|-----------|
| Dialect constants | default source extensions (`HC`/`DD` vs `ZC`/`DD`; module ext `BIN`→`ZXE`, deferred), `PTR_STARS_NUM` 4 vs 3 (F13), extra builtins (ZealC: `PopCount`, F12) | `DialectSpec` table |
| Diagnostic templates | 82 conditions identical; ZealC `#assert`/paren warnings append file:line; paren-warning pluralization (F17, ZC-DIFF-09/10) | per-dialect message table keyed by condition ID |
| Compiler options | `OPTf_*` sets renumbered (ZC-DIFF-02); `--decimal-only` (ZealC-documented, default off; HolyC tree lacks the flag — exposing it for both is additive and non-breaking, F13) | `CompilerOptions` + per-dialect default/acceptance table |

Deliberately **not** dialect-switched: grammar, precedence, layout rules,
statement semantics, exception model, ABI. `KW_DFT` vs `KW_DEFAULT` is a C
macro-name difference only; the accepted source spelling is `default` in both
( keyword id 24 both, ZC-DIFF-07). The ZealC kernel-header `#define NONE 0`
is a *kernel header* fact, not compiler behavior, and is out of scope.

Differential testing (same source under both dialects, expected-diff list per
ZC-DIFF catalogue) is specified in `03-conformance-and-testing.md` §5.

## 5. Intermediate representations

### 5.1 AST

Arena-allocated, every node carries a `Span { file, line, col }` (diagnostics
and the doubled-semicolon directive quirk depend on exact spans). The AST
preserves source shape: bare-case switch entries, sub-switch group structure,
`_`-prefixed keywords, default-argument positions (including non-trailing,
HC-FUN), label definitions.

### 5.2 MIR

A typed, block-structured CFG IR — deliberately small:

- **Types** exist only to drive layout and codegen (F4): integer widths +
  signedness, pointer, F64, and *packed* aggregates whose layout sema already
  computed (F5). No aggregate-typed operations reach MIR — member access is
  lowered to pointer arithmetic + loads/stores at the documented packed
  offsets, so the backend never needs struct arguments/returns beyond
  ≤ 8-byte scalar ABI shapes.
- **Explicit conversions**: every implicit conversion documented in `holyc/11`
  (signedness/width rules) is a visible MIR node (`SExt`/`ZExt`/`Trunc`/
  `Bitcast`). Nothing is implicit downstream — this is where "no type
  checking" (F4) becomes "reinterpretation is explicit".
- **No short-circuit** (F7): `a && b` lowers to `eval a; eval b; combine`
  with both evaluations always present. A comment in the lowering code links
  to `HC-EXP-16a` and forbids branch-shortcutting.
- **Switch**: frontend/sema enforce the observable diagnostics (range limit,
  duplicate cases, clamp rules — F9); MIR represents the switch as a
  documented-behavior primitive (match table with default slot) that codegen
  may render as a jump table or branch tree. The epilogue fall-through of
  sub-switch groups (HC-STM-05a) is *desugared in MIR build* into ordinary
  blocks/labels — no special backend knowledge.
- **Exceptions**: `TryBlock { handler }`, `Throw { payload ≤ 8 bytes }`,
  frame setup/teardown markers (F10, §5.4).
- **Control flow**: `goto`/labels are first-class MIR edges (no structured
  control-flow assumption anywhere downstream).

Const-eval runs on MIR for: global/static initializers, `#assert` expressions,
switch case ranges/labels, array sizes, and `sizeof`/`offset` of constant
types. This covers the compile-time-evaluation behavior that is observable in
the language without reproducing `#exe` (F3, deferred).

### 5.3 Permissive typing policy

Sema assigns every expression a type using the documented rules; where the
reference compiler would silently reinterpret a mismatch, sema emits an
*optional* warning (suppressible via `no_warn`, F17) and MIR receives an
explicit reinterpret node. Hard errors are emitted **only** for the 82
catalogued diagnostic conditions (ZC-DIFF-08) — inventing new type errors
would violate F4. Any place where the corpus does not document the reference
behavior for a mismatch is recorded **[U]** and handled permissively
(reinterpret + no warning) until ground truth exists.

### 5.4 Exception model (software frames)

The reference exceptions are a compiler/runtime-cooperative state machine
(`CExcept.HC`; caller capture `TASK_EXCEPT_CALLERS 8`; `try` forces locals to
memory; payload ≤ 8 bytes — F10, HC-STM-12…15). Native unwinding (DWARF/
Win64 tables) would be *less* faithful and is not needed. Design **[P]**:

- Sema/MIR emit per-function exception-frame metadata: try-range table,
  handler list, local-variable spill list (locals forced to stack — HC-STM-13).
- `holyc-runtime` implements the frame chain: on `try` entry push a frame
  (handler address, spill area, caller-chain slot capped at depth 8);
  `throw(payload)` walks the chain, runs handlers, and reproduces the
  documented observable behavior (which handler wins, what the catch block
  sees). Payload passing uses a register-sized (≤ 8-byte) slot, HC-STM-14.
- The OS-level services (`Fs->except_ch`, `PutExcept`, `Caller`) are host
  concerns; the runtime exposes hooks an embedder can bind (§6).
- Backend-portable by construction: works on any Cranelift target with no
  unwind-table support.

## 6. Runtime / OS / architecture separation

Four layers, with hard boundaries:

### 6.1 Layer 1 — language runtime (`holyc-runtime`, permissive license)

`#![no_std]`-compatible, links into *compiled programs* (never into the
compiler). Contains only language-mandated support:

- exception frame machinery (§5.4),
- `PopCount` software fallback (used when the target capability table says
  no instruction; F12),
- startup shim (`_start` → entry symbol, §8.2),
- host-ABI glue types (symbol-resolver hook signatures for the JIT).

Everything else the original programs call (`OutStr`, `StrPrint`, memory
allocation, file I/O…) is **OS-provided**, not runtime-provided: in
TempleOS/ZealOS these are kernel APIs. A portable compiler must not smuggle
an OS into the runtime. **[S]** boundary documented in `holyc/12`,
`HC-ARC-*`.

### 6.2 Layer 2 — host/OS interface (embedder-provided)

Compiled code references extern symbols (HolyC `extern`/`import`/`_extern`/
`_import` declarations, HC-FUN). Resolution is the embedder's job:

- JIT: the host installs a `resolve(symbol) -> *mut c_void` hook (and may
  inject the runtime itself).
- AOT: unresolved externs remain external relocations for the system linker.

Kernel-API compatibility shims (e.g. a TempleOS-kernel-shaped host for
running existing HolyC programs) are a **separate future project** with its
own licensing analysis; explicitly out of scope here.

### 6.3 Layer 3 — compiler host services (AGPL, inside the compiler)

Driver I/O, diagnostics rendering, JIT session management, and (when D8 is
revisited) `#exe`/`StreamPrint` services. Not linked into compiled output.

### 6.4 Layer 4 — target layer (`holyc-codegen` capability table)

| Capability | x86-64 | AArch64 | Notes |
|------------|--------|---------|-------|
| word size / endianness | 64 / LE | 64 / LE (assumed) | F16; layout engine assumes LP64-LE for both |
| `popcnt` instruction | yes (capability-gated) | yes (NEON/`CNTPOPC`-class; *verify-at-M0*) | semantics identical; emission bytes need not match reference (F12) |
| inline asm `asm{}` | yes (via `holyc-asm`) | **no** — documented diagnostic | F11 arch separation |
| `LOCK` prefixes (`lock{}`) | yes | mapped to acquire/release semantics or warned | F18, HC-STM-16 |
| `interrupt`/`haserrcode` flags | attribute-level | rejected/warned with documented diagnostic | F18 |
| `USE16/USE32` asm modes | within `holyc-asm` (data/16-32-bit codegen contexts per doc `10`) | n/a | doc `10` |

The capability table is data, not `cfg` branches scattered through codegen;
conformance tests are gated by it (`03-conformance-and-testing.md` §4).

## 7. Feature designs for the hard cases

### 7.1 Directives (F2)

Implemented inside the lexer stage as events on the token stream: `#include`
(pushes a file stack, `"file"` form only, default extension per dialect),
`#define` (string-constant substitution table with `\` continuation; no
function macros — a `#define name(args)` form is rejected with the documented
diagnostic if the corpus records one, else a new diagnostic ID is allocated
and marked **[P]**), `#assert` (const-eval; warning-only, file:line in ZealC
templates), `#if`-family (conditional token suppression incl. `#ifaot`/
`#ifjit`), `#help_index`/`#help_file` (parsed, recorded in metadata, no
behavior). The one-token-lookahead quirk (trailing `;` sometimes required
after directives) is reproduced by giving the lexer facade the same
lookahead depth — this is observable via the conformance tests, so the
lookahead structure is a fidelity requirement, not an optimization choice.

### 7.2 Switch (F9)

Frontend/sema own *all* observable switch behavior: bare-case auto-numbering,
range validation (`0 < hi-lo+1 <= 0xFFFF` → `"switch range error at "`), `lo`
clamp (`0 < lo <= 16` → `lo = 0`), duplicate-case detection, `default`
spelling, missing-`end:`-for-`start:`-group error, sub-switch epilogue
desugaring, and the no-match/no-`default` resume-after-switch semantics
(jump-table default-slot prefill equivalent). Codegen then has one simple
job. Test anchors: T8, T9, T10, T23, TZ-16, HC-STM-05…11, HC-STM-05a,
HC-STM-19.

### 7.3 Inline asm (F11)

`holyc-asm` is a self-contained x86-64 assembler driven by opcode tables
transcribed from `OpCodes.DD` (both trees; deltas per `ZC-INS-*`):

- Parsing/encoding of the documented operand syntax, `@@` local labels,
  `USE16/32/64`, `ALIGN`, `DU8/16/32/64`, `DUP()`, two-pass label resolution
  (mirroring the reference `AsmResolve` structure at the design level).
- **Quirk fidelity**: documented encoder quirks are reproduced by default —
  U3 (MOVHLPS/MOVLHPS `XMM XMM128` second-arg kludge, `OpCodes.DD`:315–316)
  and U10 (REX derived from register numbers with no 0–7 clamp,
  `Asm.ZC`:618–620/651–654/672–675, `size_arg_mask` consumption `Asm.ZC`:268,
  `AsmInit.ZC`:77). Byte-level golden tests assert these encodings. U2
  (redundant-REX decoding, `zealc/07`) affects only a hypothetical
  disassembler — out of scope. **[U]** items are tracked in
  `04-roadmap.md` §4.
- **Integration**: each in-function `asm{}` block becomes an out-of-line raw
  code island; the surrounding function calls it through a generated stub
  that saves all volatile GP registers + `rflags`, executes the island, and
  restores. Flags and registers therefore do not cross *statement*
  boundaries. **[I]** This matches the reference behavior as far as the
  corpus documents it (the IC machine does not model EFLAGS across ICs);
  flagged for ground-truth verification. Edge cases where asm interacts with
  caller frames (`RET1`/`argpop` inside asm) are documented as constrained
  and covered by dedicated tests.
- Global (non-function) asm blocks in `.BIN` data-generation mode (`ORG`,
  `BINFILE`, exports — doc `10`) are **deferred** (they are tooling, not
  in-function language semantics); `holyc-asm`'s encoder is reusable for them
  later.

### 7.4 `#exe {}` (deferred; design sketch)

If revisited: compile the block through the normal pipeline, JIT it in-process
with compiler-host services (`StreamPrint` writes into the lexer's include
stream), and reproduce the documented hash-table reset quirk (note 6) by
running the block against a fresh local symbol scope chained to the caller's.
No `HC-*` requirement exists for it, so deferral costs no conformance.

## 8. ABI, entry point, modules

### 8.1 Calling convention (F15) **[P]**

All HolyC/ZealC functions use the platform C ABI of the target (System V /
Win64 on x86-64; AAPCS on AArch64). Rationale: the internal HolyC ABI
(stack args, caller cleanup, RAX return, `RET1`/`argpop` — `holyc/07`) is an
IC-machine implementation detail that portable source code cannot observe
(F15); the C ABI maximizes host-interop value (Layer 2) at zero observable
semantic cost. Documented divergences: (a) asm islands that assume the
internal frame layout are constrained (§7.3); (b) interop with prebuilt
TOSB/ZXE modules (internal ABI) is deferred.

### 8.2 Entry point **[P]**

HolyC has no `main()` (F1). The driver takes `--entry <symbol>` (required for
AOT; for JIT the harness supplies it). `holyc-runtime` provides a minimal
`_start` that resolves and calls the entry symbol with no arguments, then
exits via a host hook. This is a proposed convention, not corpus fact, and is
listed as review question Q1.

### 8.3 Module formats (deferred)

The 32-byte packed `CBinFile` (`TOSB`) / `CZXE` (`ZXE`) module formats are
fully documented (`zealc/04` ZC-MOD-01…03) and are the natural future
"precompiled module" artifact, but v1 uses native objects (AOT) and
in-memory JIT code. Deferring avoids designing a loader, relocator, and
signature handling before any consumer exists.

## 9. Diagnostics infrastructure (F17)

- **Registry**: an enum of diagnostic conditions with stable IDs. Seeds: the
  82 conditions catalogued as identical across dialects (ZC-DIFF-08), the
  `HC-ERR-*` requirements, and conformance/06 trigger messages
  (`"Missing 'end' at "`, `"switch range error at "`, `"Too many *'s at "`,
  `"Duplicate case at "`, `"Expecting '(' or '[' at "`, …). New conditions
  (needed for permissivity edges, §5.3) get new IDs and are marked as
  compiler-original.
- **Structure**: `Diagnostic { id, severity, span, args }`; rendering is
  per-dialect (ZealC templates append file:line where ZC-DIFF-09/10 say so).
  Human output preserves the reference message wording as a prefix so
  golden tests can match documented strings exactly.
- **Machine output**: JSON diagnostics for the harness (`03` §3).
- **`no_warn`**: scope-based warning suppression parsed as a statement
  (HC-STM/`holyc/05`); error conditions are never suppressed.
- **Counts and exit status**: error/warning counters (the reference
  `CCmpCtrl`/`CCompCtrl` fields, proven field-identical across dialects)
  drive process exit status; the harness asserts them.

## 10. Licensing and provenance (D11)

- **Compiler crates** (`holyc`, `holyc-frontend`, `holyc-mir`,
  `holyc-codegen`, `holyc-asm`): **AGPL-3.0-only** (SPDX). The repo `LICENSE`
  is the unmodified AGPL-3.0 text; per-crate SPDX headers and copyright
  notices are an M0 action item (Q6).
- **`holyc-runtime`**: **MIT OR Apache-2.0**, `no_std`-capable. It links into
  compiled *programs*, so compiled outputs carry no AGPL obligation from the
  runtime; program licensing remains the user's choice. (Compiler→output is
  not a derivative-work relationship; the AGPL binds the compiler itself.)
- **Dependencies**: Cranelift is Apache-2.0 WITH LLVM-exception — compatible
  for incorporation into an AGPL-3.0-only distributed work (one-way
  compatibility). To be confirmed by counsel at M0 (Q6); no GPL-family
  dependencies are permitted without review.
- **Provenance**: no TempleOS or ZealOS source code is copied into this
  project. The compiler is written from the research corpus's documented
  semantics (facts and interfaces are not copyrightable expression; the
  corpus itself contains only short quoted messages and line citations).
  Conformance tests (T1–T23, TZ-*, and future ones) are original minimal
  programs written against documented behavior, never OS source. Reference
  trees remain read-only throughout.

## 11. Crate boundaries

Six crates; dependency arrows point downward only; `holyc-runtime` depends on
nothing in the workspace.

| Crate | Contents | License | Key dependents |
|-------|----------|---------|----------------|
| `holyc` | CLI driver; JIT session; AOT pipeline orchestration; `#ifaot/#ifjit` mode plumbing | AGPL-3.0-only | — (binary) |
| `holyc-frontend` | lexer+directives, parser, AST, sema, layout, diagnostics registry/rendering; `DialectSpec`, `CompilerOptions`, public `Diagnostic` type | AGPL-3.0-only | `holyc`, `holyc-mir` (types only) |
| `holyc-mir` | MIR build/desugar, passes, const-eval | AGPL-3.0-only | `holyc-codegen` |
| `holyc-codegen` | Cranelift lowering, target capability table, asm-island stubs | AGPL-3.0-only | `holyc` |
| `holyc-asm` | x86-64 assembler: opcode tables (from `OpCodes.DD` semantics), encoder, two-pass fixups, byte-level goldens | AGPL-3.0-only | `holyc-codegen` (feature-gated `asm-x86`) |
| `holyc-runtime` | exception frames, PopCount fallback, `_start` shim, host-ABI glue; `no_std` | MIT OR Apache-2.0 | compiled programs (external) |

Rejected alternatives: merging frontend stages into one crate (slower
incremental builds, fuzzier test seams for the harness); a separate
`holyc-diagnostics` crate (the harness already depends on `holyc-frontend`;
splitting adds a versioning seam with no consumer); per-stage crates for
JIT/AOT (both are thin orchestrations over `holyc-codegen`).

## 12. Error handling and ICE policy

- User-code errors → diagnostics (§9), never panics.
- Frontend fatal conditions mirror the reference `LexExcept`/`PrsExcept`
  family: a documented fatal diagnostic aborts compilation of the current
  file with the documented message; compilation continues only where the
  reference does (e.g. ZC-DIFF-11: `ICClassPut` threshold hang →
  report-and-continue in ZealC — behavior is per-dialect and tested).
- Compiler-internal invariant violations are `unreachable!`/ICE with a
  diagnostic dump; ICEs are bugs, tracked, and never silently tolerated.
