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
| F11 | Inline asm is x86-specific: `OpCodes.DD`-driven assembler, `USE16/32/64`, `ALIGN`, `ORG`, `DU8/16/32/64`, `DUP()`, `@@` local labels, `RET1`, documented encoder quirks (U3 MOVHLPS/MOVLHPS `XMM128` kludge `OpCodes.DD`:315–316; U10 REX-from-register-number without clamping) **[S]** `holyc/10`, `zealc/03`, `ZC-INS-*`, `zealc/07` U3/U10 | Separate `holy-asm` crate; in-function blocks become out-of-line islands (§7.3); AArch64 targets reject `asm{}` with a documented diagnostic (arch separation) |
| F12 | ZealC adds builtin `PopCount` → `IC_POPCNT` `0xB9`, emitted `48 F3 48 0F B8 C0` by the reference compiler; no CPUID gating exists in either tree **[S]** `zealc/02` ZC-DIFF-06, `zealc/03`, U4 | Target capability table: `popcnt` instruction where available, software fallback otherwise; byte-exact reference emission is *not* a language requirement (§6.3) |
| F13 | Dialect deltas: `PTR_STARS_NUM` 4→3 (parser-enforced, `PrsVar.HC`:306,327 ↔ `ParseVar.ZC`:341,365); extensions `HC.Z→ZC`, `DD.Z→DD`, `PRJ.Z→PRJ`, `MAP.Z→MAP`, `BIN.Z→ZXE`, `OpCodes.DD.Z→OpCodes.DD`; `OPTf_DECIMAL_ONLY` lexer option (default off, opt-in; `0xFF` lexes as `0` then identifier `FF` — `Lex.ZC`:617–661); `#define NONE 0` kernel header; `KW_DFT`→`KW_DEFAULT` macro-level (id 24 both); diagnostic wording deltas (`#assert`/paren warnings gain file:line); module signature `TOSB`→`ZXE` (deferred) **[S]** `zealc/02` ZC-DIFF-01/02/03/07/09/10, `zealc/04` ZC-MOD-* | Dialect spec vs compiler option split (§4); single frontend |
| F14 | Core language is semantically identical between dialects (parsers/back ends 0-diff after rename normalization) **[S]** `zealc/01` §4, `zealc/02` ZC-DIFF-13, `zealc/05` | One frontend, one MIR, one codegen path; dialect affects lexer constants, builtins, extensions, and message templates only |
| F15 | Internal calling convention (stack args, caller cleanup, RAX return, `RET1`/`argpop`) is a compiler/IC-machine implementation detail; portability analysis treats it as implementation-specific **[S]** `holyc/07`, `holyc/13` | C ABI for all functions/externs (§8.1) **[P]**; internal ABI documented, not reproduced |
| F16 | Platform assumptions: x86-64, little-endian, 64-bit pointers, identity-mapped kernel memory, ring-0 **[S]** `holyc/12`, `holyc/13`, `HC-ARC-*` | LP64-LE assumed for AArch64 (layout-compatible); kernel-specific assumptions (ring-0, identity mapping) are *host* concerns outside the compiler (§6) |
| F17 | 82 diagnostic conditions identical across dialects; wording deltas catalogued; `no_warn` suppresses warnings in scope; error/warning counts drive compiler exit status **[S]** `zealc/02` ZC-DIFF-08/09/10, `holyc/05` (`no_warn`), `holyc/11`, `HC-ERR-*` | Diagnostics registry with stable IDs + per-dialect templates (§7) |
| F18 | `lock{}` applies `LOCK` prefixes to relevant instructions (x86-specific); `interrupt`/`haserrcode` function flags are x86 attribute-level **[S]** `holyc/05`, `holyc/README` note 4, `holyc/06` | Capability-gated codegen behavior; non-x86 targets: documented warning, semantics otherwise unchanged **[P]** |
| F19 | **Top-level statements auto-execute**: "There is no main() routine. Instead, stmts outside functions are automatically executed upon loading" **[S]** `Doc/Glossary.DD` via `holyc/08` §8.5 (**Verified**); JIT executes via `CmpJoin` (`CMain.HC` ~35–150); demos use it (`Demo/Carry.HC`: `BigCnt;`) | Synthetic init block; no mandatory entry symbol (§8.2) |
| F20 | The asm language is **non-standard by design**: "They're not standard. Some invalid insts are not flagged and some valid insts are not implemented"; `IMUL`/`IMUL2` arg-count split; `IEF_*` operand flags; type-prefixed operands (`I64 FS:DISP[RSI+RDI*8]`); 325 `OPCODE` entries in 1,297-line `OpCodes.DD` **[S]** `holyc/10` §10.1/§10.3, `Doc/Asm.DD` (**Verified**) | Custom table-driven assembler is *required* (`holy-asm`); permissiveness (accepting invalid forms silently) is a fidelity requirement (§7.3) |
| F21 | **Documented asm register contract**: preserve RBP, RSI, RDI, R10–R15 (reg vars); free to clobber RAX, RBX, RCX, RDX, R8, R9; `PUSH_C_REGS`/`POP_C_REGS` macros; masks `REGG_CLOBBERED 0x013F`, `REGG_LOCAL_VARS 0xCCC0`, `REGG_LOCAL_NON_PTR_VARS 0x3000` (`KernelA.HH`:1801–1805) **[S]** `Doc/GuideLines.DD` via `holyc/07` §7.5, §10.16 (**Verified**) | Island stub save policy (§7.3); `reg`/`noreg` are hints whose *binding* is asm-observable only (§7.3 constraints) |
| F22 | **Exceptions are library-level**: `throw` is an ordinary HolyC function (`KExcept.HC`:85–110); the compiler only emits `SysTry(catch_start, untry_start)`/`SysUntry()` around try blocks (`PrsTryBlk()` :830–880); state lives in the task struct (`Fs->except_ch`, `except_callers[8]`, `catch_except`, handler queue — innermost-first via `QueIns` head-insert); `TestExcept` restores RBP/RSI/RDI/R10–R15/RFLAGS → `hndlr_catch`; `TakeExcept` restores RSP → `hndlr_untry`; unhandled → `Panic("Unhandled Exception")` **[S]** `holyc/09` (re-verified line-level) | Runtime implements KExcept semantics; compiler job is label placement + two calls (§5.4) |
| F23 | User-defined variadics exist: `...` parameter marker with built-in `argc`/`argv[]` (I64s; `PrsVar.HC` `PrsDotDotDot()` :373–410) **[S]** `Doc/HolyC.DD` via `holyc/06` §6.4 (**Verified**); default args may be **non-trailing** with **empty slots** (`Test(I64 i=4,I64 j,I64 k=5)` called `Test(,3);`) and defaults are compile-time constant expressions compiled as code called via `Call()` (`PrsVar.HC`:625–645); paren-less calls (`Dir;`) for no-arg/default-only functions; return type may be a **class** (`holyc/06`:17) | Grammar + ABI rules (§8.1): hidden argc/argv vector, caller-side default materialization, class values ≤8 B scalar / >8 B platform convention |
| F24 | `Carry`, `GetRBP`, `GetRFlags` are `_intern`-bound compiler builtins: `KernelB.HH`:251/253/254 `public _intern IC_CARRY I64 Carry();` etc. (ZealOS `KernelB.HH`:204…); `IC_CARRY` emits `SETC AL; AND EAX,1` (`OptPass789A.HC`:752–755); the optimizer fuses flag branches (`OptLib.HC`:260–268/387–395 → `IC_BR_CARRY`/`IC_BR_NOT_CARRY`) — the IC machine models an implicit **flag contract** between flag-producing and flag-consuming ops **[S]** (citation corrected — see `05` §Area 3) | Flag-builtins family: x86-64 fusion-island lowering, T-class diagnostics elsewhere (§7.5) |
| F25 | Built-in float constants `pi`, `log2_10`, `log2_e`, `log10_2`, `loge_2` are compiler-provided (`ICBuiltInFloatConst`, `BackLib.HC` ~420–430; 10-byte x87 consts; `OPTf_NO_BUILTIN_CONST` disables) **[S]** `holyc/11` §11.2; float↔int is "normal C" with `ToI64()`/`ToBool()`/`ToF64()` overriders (**Verified** `Doc/HolyC.DD`) | Frontend injects the constant table; bit-pattern fidelity **[U]** (§5.5) |
| F26 | Value model: "All values are extended to 64-bit when accessed. Intermediate calculations are done with 64-bit values" (**Verified** `Doc/HolyC.DD` via `holyc/11` §11.1) — *not* C usual arithmetic conversions; `>>` arithmetic/logical by signedness, `<<` logical (`CInit.HC`:289–302); documented examples include a reg-var-retention case (`I32 i4=0x80000000; i4>>1` → `0x40000000`, "const is loaded into a 64-bit reg var") that a pure storage model cannot reproduce | Deterministic storage model + advisory fixtures (§5.5) |
| F27 | `$$` has three contexts: member-offset setter in classes (`$$=-16;`, HC-TYP-18), current asm instruction pointer in asm blocks (`aotc->rip`), current instruction address in HolyC expressions (HC-EXP-07: AOT link-time / JIT runtime) **[S]** `holyc/11` §11.10, `Doc/Asm.DD` | Sema-level (classes) is free; asm/island and expression contexts constrained/patch-point (§7.3, §13) |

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
 │            diagnostic emission (85-condition registry, F17)               │
 └──────────────────────────────────┬─────────────────────────────────────────┘
                                    ▼
 ┌──────────────────────────────── holyc-mir ─────────────────────────────────┐
 │ MIR build: typed CFG, explicit conversions/reinterprets, no-short-circuit  │
 │ lowering (F7), switch artifacts, SysTry/SysUntry calls, goto/label CFG    │
 │ passes: const-eval (global initializers, #assert, case ranges), layout     │
 │ verification, dead-code removal (minimal; no optimizer framework)          │
 └──────────────────────────────────┬─────────────────────────────────────────┘
                                    ▼
 ┌─────────────────────────────── holyc-codegen ──────────────────────────────┐
 │ per-function lowering to Cranelift IR → Cranelift optimizer (as-is)        │
 │ target capability table; asm islands (F11) via holy-asm stubs             │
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
`holy-asm` where byte-level output is the observable artifact) without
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
| Diagnostic templates | all 85 registry conditions (68 Language + 15 Compiler + 2 Target; the historical "82" was the M0 seed survey figure; retired codes 9/16/33/67/68 stay reserved — 67/68 were M2 return-value warnings the audit retired as invented conditions; M4 added HC-D073 `GotoIntoProtectedRegion` and HC-T002 `LockCapabilityGated`) identical; ZealC `#assert`/paren warnings append file:line; paren-warning pluralization (F17, ZC-DIFF-09/10) | per-dialect message table keyed by condition ID |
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
  computed (F5). Member access inside function bodies is lowered to pointer
  arithmetic + loads/stores at the documented packed offsets. **Correction
  (verification pass, `05` Area 3):** class values *do* cross the ABI
  boundary — a function's return type may be a class (`holyc/06`:17) — so
  MIR/codegen must handle class values at call/return boundaries: ≤ 8 bytes
  as scalar bit-cast, > 8 bytes via the platform convention (sret/memarg).
  The wire shape is compiler-internal; HolyC-observable semantics are
  unchanged.
- **Spans**: every MIR node carries its source span (debug-info and ICE
  attribution are deferred features that must not require retrofitting —
  `05` Area 9).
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
- **Exceptions**: try/catch label structure, `SysTry`/`SysUntry` runtime
  calls, and local-spill markers only (F22, §5.4) — no heavyweight frame
  machinery in MIR.
- **Top-level init block**: top-level statements (F19) are collected by sema
  into a synthetic init function — a first-class MIR artifact executed by the
  driver (JIT) or runtime startup (AOT), §8.2.
- **Variadic argument vectors**: calls to user-defined `...` functions pass a
  hidden `(argc, argv)` pair (F23, §8.1) — compiler-internal, not part of
  HolyC-observable semantics.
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

### 5.4 Exception model (library-level, KExcept-compatible)

**Redesigned by the verification pass (`05` Area 8).** The reference
exception mechanism is *library* code, not compiler machinery (F22): `throw`
is an ordinary HolyC function with default args; the compiler only wraps
`try {A} catch {B}` with `SysTry(catch_start, untry_start)` / `SysUntry()`
calls around addressable label positions and forces locals to memory
(HC-STM-13). Native unwinding (DWARF/Win64 tables) would be *less* faithful
and is not needed. Design **[P]** — **implemented at M4** (the calls are
the runtime's `hc_try_begin`/`hc_untry`; the mechanism is whole-function
assembly per target in `holyc-runtime`, with the ABI callee-saved restore
set and the exit-edge untry discipline; see
`research/notes/m4-implementation.md`):

- **Compiler job (small):** emit the `SysTry`/`SysUntry` calls with catch and
  untry label addresses; place the blocks; mark locals spilled; lower
  `throw(expr)` to a call of the runtime's `throw` (same observable
  contract: `I64` payload ≤ 8 bytes, HC-STM-14).
- **Runtime job (`holyc-runtime`, permissive, `no_std`):** implement the
  KExcept semantics transcribed from documented behavior — per-host-thread
  task state (`except_ch`, `except_callers[8]` capped at
  `TASK_EXCEPT_CALLERS`, `catch_except` stop flag, innermost-first handler
  queue), context switch (setjmp-style; the documented x86 restore set
  RBP/RSI/RDI/R10–R15/RFLAGS maps to the platform callee-saved set + FP
  chain on AArch64 via the capability table), FP-chain `Caller(i)` walk,
  unhandled → host panic hook. `PutExcept`-shaped handler and logging go
  through host hooks (§6).
- **Host boundary:** `Fs->`-style direct task-state references are Layer 2
  (an Fs-compatible host exposes them); the runtime owns the equivalent
  state and exposes accessors.
- Backend-portable by construction; testable independently of any backend.
  Residual **[U]**: `Caller(i)` edge semantics, nested-throw interleavings
  (advisory fixtures), host-hook shapes (`05` Area 8).

### 5.5 Value & conversion model (F24–F26)

The documented evaluation model (**Verified**, `Doc/HolyC.DD` via `holyc/11`
§11.1): values are extended to 64-bit on access; all intermediate arithmetic
is 64-bit. This is **not** C's usual arithmetic conversions. The closed
operation set MIR needs:

| Operation | When | Evidence |
|---|---|---|
| `Trunc` | store to declared width (narrow lvalues, members, globals) | `holyc/11` §11.1 `i1` example |
| `SExt`/`ZExt` | load/extend per declared signedness | "extended to 64-bit when accessed" |
| shift semantics | `>>` arithmetic (signed) / logical (unsigned); `<<` logical | `CInit.HC`:289–302 |
| `Bitcast` | pointer↔integer, class↔integer reinterpretation (no type checking) | HC-FUN-16, `holyc/03` |
| float↔int | "normal C float<->int conversion"; `ToI64()`/`ToBool()`/`ToF64()` overriders (origin **[U]** — library vs builtin, verify M2) | `holyc/11` §11.2 |

**Deterministic storage model [P]:** locals/globals occupy declared-width
storage; stores truncate, loads extend per signedness; evaluation is 64-bit;
signedness drives shifts/comparisons. This reproduces 4 of the 5 documented
§11.1 examples. The fifth (`I32 i4=0x80000000; i4>>1` → `0x40000000`) is
reproducible only under the reference's opaque reg-var retention ("const is
loaded into a 64-bit reg var") — recorded **[U]**, fixture **advisory**,
W-GT candidate. Built-in float constants (F25) are injected by the frontend
from a constant table; exact bit patterns (x87 10-byte vs F64) are **[U]** —
fixtures advisory. The flag-builtins family (F24: `Carry`, `GetRFlags`,
`GetRBP`, `SetRFlags`) is handled in §7.5.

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
| inline asm `asm{}` | yes (via `holy-asm`) | **no** — documented diagnostic | F11 arch separation |
| `LOCK` prefixes (`lock{}`) | yes | mapped to acquire/release semantics or warned | F18, HC-STM-16 |
| `interrupt`/`haserrcode` flags | attribute-level | rejected/warned with documented diagnostic | F18 |
| `USE16/USE32` asm modes | within `holy-asm` (data/16-32-bit codegen contexts per doc `10`) | n/a | doc `10` |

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

### 7.3 Inline asm (F11, F20, F21)

`holy-asm` is a self-contained x86-64 assembler driven by opcode tables
transcribed from `OpCodes.DD` (both trees; deltas per `ZC-INS-*`). **A custom
assembler is required, not merely preferred** (verification pass, `05` Area
2): the asm language is non-standard by design ("They're not standard … will
not report certain invalid forms" — `Doc/Asm.DD`), so no existing assembler
(GAS/Keystone/system `as`) can consume HolyC asm text without a custom parser
anyway, and all of them would *reject* forms the reference accepts
(permissiveness inversion) and none reproduces the quirk encodings. Scope is
bounded: 325 `OPCODE` entries, table-driven exactly as the reference is
(`AsmInit.HC`).

- Parsing/encoding of the documented operand syntax (type-prefixed operands,
  segment overrides, `IEF_*` operand-form flags), `LABEL:`/`LABEL::`/`@@`
  local labels, `ALIGN`, `DU8/16/32/64`, `DUP()`, `IMPORT`, `LIST/NOLIST`,
  two-pass label resolution (mirroring the reference `AsmResolve` structure
  at the design level). **Permissiveness is a fidelity requirement**: forms
  the reference does not flag are not flagged here; no new validation errors
  (§9 permissiveness rule).
- **Quirk fidelity**: documented encoder quirks are reproduced by default —
  U3 (MOVHLPS/MOVLHPS `XMM XMM128` second-arg kludge, `OpCodes.DD`:315–316)
  and U10 (REX derived from register numbers with no 0–7 clamp,
  `Asm.ZC`:618–620/651–654/672–675, `size_arg_mask` consumption `Asm.ZC`:268,
  `AsmInit.ZC`:77). Byte-level golden tests assert these encodings. U2
  (redundant-REX decoding, `zealc/07`) affects only a hypothetical
  disassembler — out of scope. **[U]** items are tracked in
  `04-roadmap.md` §4.
- **Island integration (revised, `05` Area 1):** each in-function `asm{}`
  block becomes an out-of-line raw code island called through a generated
  stub. The stub saves/restores **all GP registers + `rflags`** (stronger
  than the documented contract F21 — compliant code is unaffected; contract
  violations that corrupt reg vars in the reference are instead protected;
  leniency divergence documented). XMM registers are *not* saved by default
  (the contract is silent; no cross-statement XMM guarantee exists in the
  reference) — Q11. Precedent: the reference itself compiles each block
  separately (`CmpJoin(cc,CMPF_ASM_BLK)` → `IC_ASM`, `holyc/10` §10.17);
  islands differ in *placement*, not unit.
- **Frame-pointer prologues everywhere** (the reference frame layout `PUSH
  RBP; MOV RBP,RSP` is documented behavior, `holyc/07` §7.2): island code
  reaches locals/args via RBP exactly as inline code does; the RBP chain also
  backs `Caller(i)` (§5.4). AArch64: x29 FP chain.
- **Adjacent-block fusion**: consecutive `asm{}` blocks in the same basic
  block (no intervening statements) fuse into one island, preserving the
  register/flag flow the reference's in-place `IC_ASM` emission gives them.
- **Constraints (T-class diagnostics, Q9):** `RET`/`IRET`/`RET1` inside an
  in-function island would return from the stub, not the function — rejected;
  jumps to labels outside the island — rejected; `CALL`/`JMP` to `IMPORT`ed
  or module symbols — allowed (host-resolver / AOT relocations, C ABI);
  `USE16`/`USE32` in islands — rejected (64-bit mode only; "16-bit asm
  support is limited", `Doc/Asm.DD`; belongs to deferred image mode);
  `$$` in asm yields the island-local position (reference: inline `aotc->rip`)
  — documented; stack must be left balanced (stub enforces); absolute-RSP
  assumptions constrained.
- Global (non-function) asm blocks in `.BIN` image mode (`ORG`, `BINFILE`,
  exports — doc `10`) are **deferred**; `holy-asm`'s API separates island
  codegen from image-mode output now (§13) so the encoder is reusable.

### 7.4 `#exe {}` (deferred; design sketch)

If revisited: compile the block through the normal pipeline, JIT it in-process
with compiler-host services (`StreamPrint` writes into the lexer's include
stream), and reproduce the documented hash-table reset quirk (note 6) by
running the block against a fresh local symbol scope chained to the caller's.
No `HC-*` requirement exists for it, so deferral costs no conformance. The
lexer's file/stream stack must be programmatically injectable from M1 (§13).

### 7.5 Register/flag builtins (F24)

**Two carry layers (M0 decision, mirrored in `holyc-mir` crate docs).**
An arithmetic carry-out is a pure function of operand values and *is*
representable explicitly in MIR (e.g. a widening add whose high half is the
carry-out) — target-independent, no processor flags involved. Physical flag
state ("the condition codes as they exist after that specific instruction")
is *not* portable and is never a first-class MIR value: flag-dependent
constructs are opaque, fusion-eligible MIR regions lowered only by
architecture-specific mechanisms. Rule of thumb: computable from operands
alone → MIR; dependent on *how* the previous operation was implemented →
backend-only.

`Carry`, `GetRBP`, `GetRFlags`, `SetRFlags` are `_intern`-bound compiler
builtins (F24). The reference IC machine models an implicit flag contract
between flag-producing and flag-consuming operations (optimizer fusion
`IC_BR_CARRY`/`IC_BR_NOT_CARRY`, `OptLib.HC`:260–268). Neither Cranelift nor
LLVM IR models flags as values, so this is a **cross-backend** fidelity gap —
not an LLVM fallback trigger. Design **[P]**:

- x86-64: MIR performs *flag-adjacent fusion* — when `Carry`/`GetRFlags`
  immediately follows a flag-producing operation in the same basic block, the
  pair lowers into one raw-code island (e.g. `add; setc al; and eax,1`),
  guaranteeing flag adjacency inside the island. Non-adjacent uses: T-class
  warning ("flag state not guaranteed"); result best-effort.
- AArch64: T-class diagnostic (no flag-value model exposed through the
  backend).
- `reg`/`noreg` declarations (F21): honored as optimization hints; machine
  level *binding* to a named register is not supported by either backend
  (no stable physical-register assignment API) — asm that references reg-var
  registers (`MOV RAX,R15` on a `reg R15` variable) is constrained: T-class
  warning when `reg Rn` coexists with `asm{}` in one function (Q9).
- Conformance: `Demo/Carry.HC` BigCnt/Branch patterns as advisory fixtures;
  ground-truth candidates.

## 8. ABI, entry point, modules

### 8.1 Calling convention (F15, F23) **[P]**

All HolyC/ZealC functions use the platform C ABI of the target (System V /
Win64 on x86-64; AAPCS on AArch64). Rationale: the internal HolyC ABI
(stack args pushed in reverse, caller cleanup, RAX return, `RET1`/`argpop`/
`noargpop`, reg vars, clobber masks — `holyc/07`) is an IC-machine
implementation detail that portable source code cannot observe (F15), and
`holyc/13` already classifies it as implementation-specific. The C ABI choice
is *strengthened* by the reference's own host-interop mechanism: `_extern`/
`_import` exist to bind **C functions** to symbols (**Verified**
`Doc/ScopingLinkage.DD` via `holyc/06` §6.12). Explicit separation rules
(verification pass, `05` Area 6):

1. **Frame-pointer prologues everywhere** (documented reference frame layout;
   backs island RBP-relative access and `Caller(i)` FP-chain walks — §5.4,
   §7.3).
2. **User-defined variadic `...` functions**: the uniform hidden-variadic
   wire convention (F23, refined by the M3 audit remediation): the declared
   parameters ride their wire positions, then the hidden `(argc, argv)`
   pair; `argc` counts every supplied argument and `argv` carries them all
   (named positions included — the reference `AddNums(1,2,3)` → 6). The
   convention is identical for user variadic functions, variadic externs,
   and direct or indirect calls (the indirect ABI derives from the call
   site's resolved function-pointer signature; a callee type that is not a
   function pointer is a controlled HC-C015 diagnostic, never a guessed
   wire). **Owner ruling**: a user-declared variadic *extern* call is
   rejected (HC-C013) — the HolyC variadic convention is not the platform C
   ABI, and a genuine C variadic call would have to pass the hidden
   argc/argv pair the C callee does not understand; the embedder host
   services (`Print`/`PutChars`) keep this documented convention. Platform
   C varargs are rejected throughout: zero named parameters and an all-I64
   `argv` do not map onto `va_arg`. asm/host interop *with variadic
   functions* is T-class constrained.
3. **Default args are materialized by the caller** — including non-trailing
   defaults and empty slots (`Test(,3);`, F23). The reference compiles each
   default as code invoked via `Call()` (`PrsVar.HC`:625–645); ours uses
   call-site const-eval or a thunk — no observable difference. `lastclass`
   defaults require type-name metadata (sema retains names; also needed for
   deferred reflection).
4. **Class values**: ≤ 8 bytes pass/return as scalar bit-cast; > 8 bytes via
   the platform convention (sret/memarg). Wire shape internal; HolyC
   semantics unchanged. Refinement (M3 audit remediation): a > 8-byte class
   *argument* passes a pointer to the **caller's copy** — the callee's
   writes never reach the caller's object (true value semantics; the MIR
   materializes the copy frame and the pointer, verified end to end).
5. **Single inheritance only** (HC-D015): both references hard-reject a
   second base (`PrsStmt.HC` `PrsClass`: "Only one base class allowed at
   this time at "; ZealOS identically). **Owner policy**: the restriction
   is preserved — no multiple-inheritance path exists, is proposed, or is
   planned; multilevel chains are supported by the single-base slot. If MI
   were ever reconsidered it would be a non-standard, explicitly opt-in
   extension requiring a new owner decision.
6. **Paren-less calls** (`Dir;` for no-arg/default-only functions, F23) are
   grammar, resolved at call sites to full argument lists. Scope (M3
   remediation): the *statement* position is the call; a function name in
   an argument position is an ordinary function **value** (its address),
   consistent with the reference.
7. **Self-hosting is future work**: no milestone deliverable depends on the
   compiler compiling itself; recorded as a direction, not a claim.
8. **`&name` function addresses** are C function pointers (HC-FUN-18
   declarator form).
9. **Asm sees the compiler ABI (= C ABI)**: `CALL sym` inside islands follows
   the same rules as compiled calls — internally consistent; divergence from
   the reference's internal ABI is documented (prebuilt TOSB/ZXE interop
   deferred, §8.3).
10. **`interrupt`/`haserrcode`** (IRET-based, `OptPass789A.HC` ~380–420) are
   x86 attribute-level; T-class diagnostic on AArch64.

### 8.2 Execution model: top-level auto-execution (F19) **[P — revised]**

The documented behavior is unambiguous (**Verified**, `Doc/Glossary.DD` via
`holyc/08` §8.5): *"There is no main() routine. Instead, stmts outside
functions are automatically executed upon loading."* The original
`--entry`-required design violated this and is retracted (verification pass,
`05` Area 5).

- Sema collects top-level statements into a synthetic **init block** (a
  first-class MIR artifact, §5.2).
- **JIT**: the driver executes the init block immediately after compilation
  (mirrors `CmpJoin`/`ExePrint` behavior).
- **AOT**: the runtime startup sequence executes the init block before
  handing control to the host (init-array or `_start` sequence — mechanism
  per target; "no way to unload except by killing the task" has no portable
  counterpart and is not reproduced).
- `--entry <symbol>` is an **optional addition**: run an extra function
  after top-level statements (or standalone when no top-level statements
  exist). No default symbol name is imposed — HolyC has no `main()`.
- Q1 in `04` §5 is resolved by this design.

### 8.3 Module formats (deferred)

The 32-byte packed `CBinFile` (`TOSB`) / `CZXE` (`ZXE`) module formats are
fully documented (`zealc/04` ZC-MOD-01…03) and are the natural future
"precompiled module" artifact, but v1 uses native objects (AOT) and
in-memory JIT code. Deferring avoids designing a loader, relocator, and
signature handling before any consumer exists.

## 9. Diagnostics infrastructure (F17)

**Four diagnostic classes with different governance** (verification pass,
`05` Area 4):

| Class | Contents | Governance |
|---|---|---|
| **D — language** | the catalogued language conditions (HC-ERR-*, conformance triggers: unterminated `start:` group, switch-range limit, pointer-depth limit, duplicate case, …) | stable typed IDs and `HC-D###` codes; original, informative message wording (no verbatim reference text in production); conformance-tested by identity/condition/severity/span |
| **C — compiler-original** | ICEs, CLI/option errors, permissive-typing edges with no reference counterpart (§5.3) | IDs marked `compiler-original`; never expected by D-class tests |
| **R — runtime** | exception reporting (`PutExcept`/Panic-shaped output via host hooks), unhandled-exception termination | owned by `holyc-runtime` + host, not the compiler |
| **T — target/capability** | unsupported-feature diagnostics from the capability table (AArch64 `asm{}`/`interrupt`/flag builtins, USE16/32 + RET/jmp-out in islands, non-adjacent `Carry` warning, `reg Rn`+asm warning) | emitted only when the feature is used |

- **Permissiveness rule**: the language silently accepts a great deal (no
  type checking at parse time; some asm forms unchecked). Adding *new*
  warnings would change observable compiler output, so D-class conditions stay
  exactly catalogued and C-class extras are opt-in (`--extra-warnings`, off
  by default) — conformance goldens remain stable.
- **Structure**: `Diagnostic { class, id, severity, span, args }`, with
  diagnostic identities drawn from a single typed registry (no hand-synced
  numeric constants, so an emitter cannot drift from the catalog). Messages
  are original and informative; conformance asserts diagnostic
  **identity, condition, severity, and span** — never reference wording or
  whitespace. Reference message wording, citations, and per-dialect template
  deltas are research material (`research/`, `03`), not production output.
- **Restrictions are classified**: each rejection is a *language restriction*
  (HolyC lacks the construct — no ternary, no `continue`, no function-macro
  `#define`) or an *implementation limitation* (a feature this compiler has
  not implemented yet). Reference-implementation limitations are not adopted
  as language rules without an explicit, recorded decision.
- **Machine output**: JSON diagnostics for the harness (`03` §3).
- **`no_warn`**: scope-based warning suppression parsed as a statement
  (HC-STM/`holyc/05`); error conditions are never suppressed.
- **Counts and exit status**: error/warning counters (the reference
  `CCmpCtrl`/`CCompCtrl` fields, proven field-identical across dialects)
  drive process exit status; the harness asserts them.

## 10. Licensing and provenance (D11)

- **Compiler crates** (`holyc`, `holyc-frontend`, `holyc-mir`,
  `holyc-codegen`, `holy-asm`): **AGPL-3.0-only** (SPDX). The repo `LICENSE`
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
| `holyc-frontend` | lexer+directives, parser, AST, sema, layout, diagnostics registry/rendering; `DialectSpec`, `CompilerOptions`, public `Diagnostic` type | AGPL-3.0-only | `holyc`, `holyc-mir` (M3: the lowering consumes the AST and the resolved Analysis tables — the frontend remains the sole resolver) |
| `holyc-mir` | MIR build/desugar, passes, const-eval | AGPL-3.0-only | `holyc-codegen` |
| `holyc-codegen` | Cranelift lowering, target capability table, asm-island stubs | AGPL-3.0-only | `holyc` |
| `holy-asm` | **Holy Assembler** — an *independently usable* assembler library: x86-64 opcode tables (from `OpCodes.DD` semantics), encoder, two-pass fixups, byte-level goldens. Zero workspace dependencies (enforced by test); ISA backends are feature-gated so further instruction sets and a possible standalone CLI remain open | AGPL-3.0-only | `holyc-codegen` (feature-gated `asm-x86`) |
| `holyc-runtime` | exception frames, PopCount fallback, `_start` shim, host-ABI glue; `no_std` | MIT OR Apache-2.0 | compiled programs (external) |

`holy-asm` (renamed from the planning-era `holyc-asm`, M0 decision) is deliberately
*not* a HolyC-compiler crate that happens to live in the workspace: it depends on
nothing else here, models no compiler concepts, and could be extracted, reused, or
given its own CLI without touching the compiler.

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

## 13. Design-now constraints from deferred features

Deferred features must not force retrofits (verification pass, `05` Area 9).
These interfaces/shapes are fixed now, implemented later:

1. **Lexer stream stack is programmatically injectable** — `#exe {}`'s
   `StreamPrint` writes text into the compile stream; the file/stream stack
   supports embedder-driven injection from M1 even though `#exe` execution is
   deferred.
2. **Symbol/extern model is first-class from M2** — names, linkage classes
   (`static`/`public`/`extern`/`import`/`_extern`/`_import`/`_intern`),
   external references. The JIT resolver hook and AOT relocations consume it;
   a future TOSB/ZXE module format is then a serializer over the same model.
3. **`holy-asm` API separates island codegen from image-mode output** —
   origin base, raw data sinks (`DU*`/`DUP()`/`BINFILE`), and patch records
   exist in the API from M7; `.BIN` image generation (`ORG`/exports/patch
   table) is a placement policy added later over the same encoder.
4. **Runtime host-hook ABI frozen early and versioned** — symbol resolution,
   task-state accessors, log/panic hooks; the runtime stays `no_std` so a
   future kernel-API shim project can bind without touching the compiler.
5. **MIR nodes carry spans from M3** — debug info and precise ICE attribution
   are deferred; retrofitting spans is not.
6. **Type names and member metadata retained in sema** — required *now* by
   `lastclass` default args (F23) and by deferred reflection
   (`ClassRep`/`DocForm` layer).
7. **`$$` in expressions is not deferrable** — HC-EXP-07 is a conformance
   requirement (AOT link-time / JIT runtime address of the `$$` site);
   codegen must support position patch-points (V item in `02` §8; T-class
   constrained diagnostic only if verification fails). `$$` in classes
   (HC-TYP-18) is pure sema; `$$` in asm is island-local (§7.3 constraint).

### 13.8 Backend invariants fixed by M0 verification (2026-12-12)

`research/notes/backend-verification.md` [V] turns the following from assumptions into
verified constraints on `holyc-codegen`/`holyc-runtime`. They are not preferences:

8. **AOT output is PIC** — `is_pic=true` in the `cranelift-object` config. With
   `is_pic=false`, calls to imported symbols emit absolute text relocations that ld64
   rejects; PIC output links and runs (verified host aarch64 + x86-64/Rosetta). Also
   `log2_min_function_alignment=4` (silences ld64 chained-fixups warnings).
9. **Never emit `ArgumentPurpose::StructArgument`** — unsupported on aarch64 (finalize
   panics), stack-passed on x86-64; neither matches platform C. Class values follow D5
   exactly: scalarize ≤8 B, sret pointer >8 B. (Pinned by probe test.)
10. **`preserve_frame_pointers=true` is a codegen invariant** — required by island
    prologues, `GetRBP`/`GetRFlags`, and the runtime EH machinery; verified to produce
    conventional FP prologues on both targets.
11. **Cross-ISA codegen requires the `all-native-arch` cargo feature** (or explicit
    `x86`/`arm64` features) on `cranelift-codegen`; default features compile host arch
    only. The workspace manifest sets this for D14's dual-target requirement.
12. **Flag-model builtins have no public-Cranelift route** — no carry/flag ops in the
    public IR and no public arch instruction modules; fusion islands via `holy-asm`
    (D15) are the only mechanism. This upgrades D15 from "preferred design" to "forced
    design".
13. **The runtime EH context switch is whole-function assembly** (per-target `.s` /
    `global_asm!`), never a Rust `asm!` block: a Rust asm body gets a compiler-created
    stack frame, corrupting the SP captured for resume (observed: `sub sp, sp, #0x10`).
    Verified end-to-end on aarch64: longjmp resumes inside a Cranelift JIT frame with
    the native caller's callee-saved registers intact.
14. **Backend target floor is Cranelift's, not ours** — Cranelift 0.138.1 supports
    x86-64/aarch64/riscv64/s390x(BE) only; no 32-bit or wasm targets exist. The
    target-independence requirement is satisfied at the MIR/sema/capability-table level;
    a 32-bit or other ISA in the future is a backend-swap decision, which the crate
    boundaries (§11) keep cheap. Keep frame/pointer representation and ABI facts out of
    `holyc-mir` regardless.
