# 04 — Phased development roadmap

Evidence tags: **[S]** corpus-derived, **[P]** proposed plan/decision,
**[V]** verify-at-M0. Milestone gates reference corpus IDs defined in
`03-conformance-and-testing.md` §2. Nothing here is started; this document is
the plan of record for review.

## 1. Milestone overview

| M | Name | Scope in one line | Primary gates |
|---|------|-------------------|---------------|
| M0 | Foundations | workspace, licenses, CI, diagnostics skeleton, harness skeleton, backend verification | V1–V7 closed; CI green |
| M1 | Lexer & parser (HolyC) | tokens, directives, full grammar with quirks → AST | HC-LEX-01…31 golden; parser snapshots |
| M2 | Semantic analysis | scopes, permissive types, layout, functions, diagnostics registry | HC-TYP/HC-FUN/HC-EXP (semantics)/HC-ERR; 82-condition triggers |
| M3 | MIR + x86-64 JIT | lowering, const-eval, Cranelift JIT, host ABI, entry shim | T1–T7 subset, HC-EXP-16a execution, HC-STM basic execution |
| M4 | Control flow & exceptions | goto, try/catch/throw software frames, switch completeness, lock | T8–T23 execution; HC-STM-05…16, 19, 05a; TZ-16 |
| M5 | AOT + AArch64 | object emission, system linking, `#ifaot/#ifjit`, AArch64 enablement | T-suite parity JIT vs AOT; AArch64 run of non-x86 tests |
| M6 | ZealC dialect | DialectSpec, PopCount, decimal-only, extensions, wording deltas | TZ-01…22; ZC-DIFF-01…16 coverage; differential suite |
| M7 | Inline asm (x86-64) | `holyc-asm`, island integration, quirk fidelity | ZC-INS-01…09; U3/U10 byte goldens; doc-10 examples |
| M8 | Hardening | cross-target polish, docs, (optional) `#exe` sketch review | full-suite green on both targets & dialects |

Dependencies are strictly linear M0→M4; M5 splits into AOT (x86-64) and
AArch64 tracks that can interleave; M6 needs M3+; M7 needs M4+M5 (islands in
both pipelines); M8 last.

## 2. Milestone detail

### M0 — Foundations  **[P]**

**Work items**

1. Cargo workspace; six crates per `01` §11 with dependency rules encoded
   (workspace lints / `cargo-deny` allow-list).
2. Licensing: SPDX headers — compiler crates `AGPL-3.0-only`,
   `holyc-runtime` `MIT OR Apache-2.0`; copyright notices; reconcile with the
   repo's unmodified AGPL-3.0 `LICENSE` (Q6). Dependency license audit
   (Cranelift family only at this stage).
3. CI: fmt/clippy/test, conformance fast lane (`--parse-only`), deterministic
   output policy; AArch64 runner provisioning (Q7).
4. Diagnostics skeleton: `Diagnostic { id, severity, span, args }`, JSON
   rendering, dialect template table seed (82 conditions from ZC-DIFF-08 +
   HC-ERR-*), `no_warn` scope placeholder.
5. Conformance harness skeleton: manifest schema (`03` §4), runner modes,
   report artifacts; **no tests migrated yet** (they arrive with their
   milestones).
6. Backend verification tasks V1–V7 (`02` §8) executed and recorded in
   `research/notes/backend-verification.md` (new directory; research corpus
   untouched).

**Exit criteria:** V1–V7 recorded; CI green on empty workspace; harness runs
a synthetic self-test manifest; license files in place.
**Risks:** `cranelift-object` inadequacy discovered here → invoke LLVM
fallback trigger 1 (`02` §6) *before* any language code exists — this is
exactly why V2 is an M0 task.

### M1 — Lexer & parser (HolyC)  **[P]**

**Scope:** lexer with char bitmaps, literals (decimal/hex/binary, char
constants, strings with documented escapes), nested `/* */` comments,
identifier rules; directive handling per `01` §7.1 (`#include`, `#define`
string consts, `#assert` parse, `#if`-family incl. `#ifaot/#ifjit`,
`#help_index/#help_file`), one-token-lookahead facade reproducing the
trailing-`;` quirk; recursive-descent parser for the full documented grammar
with quirks: postfix-only casts, no ternary, no `continue`, `do..while`
trailing `;`, bare-case switch entries, `start:`/`end:` groups, labeled
statements, `lock{}`, `asm{}` (parse-only at this stage; semantics M7),
`_extern`/`_import`/`_intern` keywords, default args incl. non-trailing,
`...`/`argc`/`argv` forms.

**Gates:** HC-LEX-01…31 golden token-stream tests; parser snapshot suite
(one fixture per grammar quirk, each citing its HC-* ID); rejection tests
(`dft` spelling, ternary, `continue`, bit fields, F32, function-macro
`#define`).
**Exit:** all M1 gates green; AST covers every `Demo/*.HC`-shaped snippet in
the corpus (used as parse smoke fixtures, original rewrites only).
**Risks:** directive/lookahead quirk fidelity — mitigated by keeping the
facade's lookahead depth explicit and tested (HC-LEX citations).

### M2 — Semantic analysis  **[P]**

**Scope:** scopes & symbol tables (hash-table semantics documented; Rust
HashMap internally — observables are the diagnostics, not the table
structure); permissive type assignment & conversion rules (`holyc/11`);
packed layout engine (classes, arrays, multi-level `sizeof`/`offset`,
`lastclass` metadata recorded); function signatures, linkage
(`static`/`public`/`extern`/`import`/`_extern`/`_import`/`_intern`),
duplicate-label detection; pointer-star count enforcement via `DialectSpec`
(`PTR_STARS_NUM`); full 82-condition diagnostic registry wired to parse
sites; `no_warn` scoping; warning/error counts → exit status.

**Gates:** HC-TYP-01…23 (+ZC-DIFF-01 amendment as differential seed);
HC-FUN-01…21 (sema-level); HC-EXP-01…19+16a (type/precedence level);
HC-ERR-01…03; ≥1 trigger test per catalogued condition with exact documented
message prefixes; layout goldens (`sizeof`/`offset` incl. note-1 multi-level
access); exit-status tests.
**Exit:** golden-diag suite green for the HolyC dialect; ZealC template
deltas stubbed but untested (M6).
**Risks:** permissive-typing edges where the corpus is silent → recorded
**[U]**, handled permissively (reinterpret, no warning) per `01` §5.3.

### M3 — MIR + x86-64 JIT  **[P]**

**Scope:** MIR construction (typed CFG, explicit conversions, no-short-circuit
lowering with the HC-EXP-16a guard comment, switch primitive, exception-frame
nodes, goto/label edges); const-eval (global initializers, `#assert`, case
ranges, array sizes, constant `sizeof`/`offset`); Cranelift lowering for the
core instruction set (integers, F64, comparisons, calls, memory); capability
table skeleton; `cranelift-jit` session with host-resolver hook; `_start`
shim + `--entry` (Q1); AOT/JIT mode plumbing for `#ifaot/#ifjit`.

**Gates (execution):** T1–T7 subset runnable under `--jit`; HC-EXP-16a
execution test (both operands of `&&`/`||`/`^^` observed to evaluate —
side-effect counters); precedence/assoc execution fixtures; HC-STM-01…04
(blocks/if/for/while/do) execution; function call/return/default-args
execution (HC-FUN subset); F64 arithmetic fixtures vs documented semantics.
**Exit:** JIT lane green; AOT lane stubbed.
**Risks:** Cranelift API churn (pinned versions, V1/V6); float edge behavior
vs `holyc/11` — fixtures added per documented rule, any mismatch investigated
against corpus before touching codegen.

### M4 — Control flow & exceptions  **[P]**

**Scope:** `goto`/labels (HC-STM-18/19 incl. duplicate-label diagnostic);
switch completeness: bare-case auto-numbering, range validation & clamp,
duplicate-case error, sub-switch group desugaring with epilogue fall-through
(HC-STM-05a), no-match/no-`default` resume-after-switch (T23), `lock{}`
capability-gated (HC-STM-16); software exception frames end-to-end
(HC-STM-12…15): frame chain, depth cap 8 (`TASK_EXCEPT_CALLERS`), payload
≤8 bytes, local spill in `try` (HC-STM-13), handler-selection behavior per
`holyc/09`; `throw` outside `try` behavior per corpus.

**Gates:** T8–T23 execution green (T9/T10 as diagnostics, T23 as execution);
TZ-16 differential seed; HC-STM-05…11, 19, 05a, 12…16 execution + diagnostic
tests; SubSwitch-shaped regression (original rewrite of `Demo/SubSwitch.HC`
semantics: bare cases print without epilogue, grouped cases fall through to
epilogue — citing HC-STM-05a).
**Exit:** full HolyC execution suite green under JIT; exception model matches
every documented observable.
**Risks:** exception observable-behavior gaps (corpus documents mechanism,
not every interleaving) → permissive choices recorded **[U]** + advisory
tests; ground-truth candidates for W-GT.

### M5 — AOT + AArch64  **[P]**

**Scope:** `cranelift-object` emission (ELF/Mach-O per host; coverage per V2),
system-linker integration, extern relocations, `--entry` in AOT; `#ifaot`
behavior tests; AArch64 enablement: capability table completion, run the
non-x86-gated suite on an aarch64 target (Q7); `popcnt` instruction-vs-
fallback selection per target; `LOCK`/`interrupt` capability handling
(HC-ARC §2 no-gating note respected: semantics identical, mechanisms differ).

**Gates:** T-suite parity: every `run` test green under both `--jit` and
`--aot` on x86-64; AArch64 lane green for all non-⚠/non-asm tests;
arch-gated tests correctly skipped (not failed) on AArch64.
**Exit:** "portable" claim demonstrated: same conformance corpus, two ISAs,
two output modes.
**Risks:** V2 outcome (if `cranelift-object` insufficient → LLVM fallback
trigger 1 now, with only codegen affected — the island/MIR design isolates
the blast radius); AArch64 float/ABI edges — fixtures per `holyc/13`
assumptions, mismatches investigated against corpus.

### M6 — ZealC dialect  **[P]**

**Scope:** `DialectSpec` wiring: extensions (`ZC`, `DD`; module ext deferred),
`PTR_STARS_NUM` 3, `PopCount` builtin (instruction via capability table,
software fallback in runtime — U4: no CPUID gating, semantics unconditional);
`--decimal-only` option (lexing fallback behavior exactly per the ZC-DIFF-03
trace: `0xFF` → `TK_I64 0` then identifier); ZealC diagnostic templates
(file:line on `#assert`/paren warnings, pluralization — ZC-DIFF-09/10);
`KW_DEFAULT` equivalence (no source change); ZC-DIFF-11 report-and-continue
behavior for the class-put threshold path; option table per ZC-DIFF-02.

**Gates:** TZ-01…22 (active subset); ≥1 test per ZC-DIFF-01…16 (deferred
DIFFs marked `status: deferred` with reason); differential suite green
(undocumented deltas fail); PopCount differential (absent in HolyC dialect,
present in ZealC; identical results both dialects where both compile it).
**Exit:** dialect divergence is *only* what `zealc/02` catalogues — enforced
by the differential harness.
**Risks:** wording-delta fidelity (exact message strings from corpus
citations); decimal-only lexing edge cases (the ZC-DIFF-03 trace is detailed —
transcribe into tests verbatim).

### M7 — Inline asm, x86-64  **[P]**

**Scope:** `holyc-asm`: opcode tables transcribed from `OpCodes.DD` semantics
(both trees; deltas per ZC-INS-*), operand syntax & register forms, `@@`
local labels, `USE16/32/64`, `ALIGN`, `DU8/16/32/64`, `DUP()`, two-pass
fixups; island integration per `01` §7.3 (stub save/restore of volatile GP
regs + `rflags`); quirk fidelity: U3 (MOVHLPS/MOVLHPS `XMM128` kludge) and
U10 (REX-from-register-number without clamp; `size_arg_mask` consumption)
reproduced by default with byte-level goldens; `LIST/NOLIST`, `IMPORT` per
doc `10`; AArch64 `asm{}` → documented diagnostic (arch separation);
constrained-interaction docs/tests (`RET1`/`argpop` inside asm).

**Gates:** ZC-INS-01…09; byte-golden fixtures for every documented quirk
encoding; doc-`10` example programs (original rewrites) assembling to
expected bytes; island execution tests (flags within block, fall-through to
next statement, register restoration); AArch64 rejection diagnostic.
**Exit:** x86-64 asm lane green in both JIT and AOT pipelines.
**Risks:** U10 matrix incompleteness (per-opcode XMM8–15 behavior unresolved
— `04` §4) → goldens cover documented cases only; undocumented combinations
stay **[U]**/advisory. Deferred within M7: global `.BIN` data-generation mode
(`ORG`/`BINFILE`/exports) — encoder reusable later.

### M8 — Hardening  **[P]**

**Scope:** full-suite green on {x86-64, AArch64} × {JIT, AOT} × {HolyC,
ZealC}; documentation pass (user-facing language reference generated from
corpus citations); review of **[U]**/advisory tests for W-GT candidacy;
optional: `#exe {}` design review against `01` §7.4 sketch (decision, not
commitment); performance sanity spot-checks only if a real workload appears.
**Exit:** v1 candidate tagged; deferred-feature list re-reviewed.

## 3. Explicitly deferred features (with rationale)

| Feature | Why deferred | Where documented for later |
|---------|--------------|---------------------------|
| `#exe {}` compile-time execution | no HC-* requirement; tooling-oriented; JIT-reuse sketch exists | `01` §7.4; `holyc/08` |
| Global asm `.BIN` data generation (`ORG`/`BINFILE`/exports) | tooling, not in-function language semantics; `holyc-asm` encoder reusable | `holyc/10`; M7 note |
| TOSB/ZXE module formats, loader, relocations | no v1 consumer; format fully documented | `zealc/04` ZC-MOD-01…03 |
| `.PRJ`/`.MAP` project tooling | build-system concern; extensions already handled at lexer level | `zealc/04` ZC-MOD-02 |
| Kernel-API compatibility shims (run existing HolyC programs on a host OS) | separate project + licensing analysis | `01` §6.2 |
| Native debug info, LTO/PGO | no requirement (R12 won't-have) | `02` §1 |
| Fuzzing, mutation testing | post-v1 hardening | `03` §8 |
| F32, bit fields, ternary, `continue`, short-circuit booleans | **not deferrals — non-features**: rejected by grammar/diagnostics per corpus (never add) | HC-LEX/HC-TYP/HC-EXP |

## 4. Unresolved research findings → roadmap mapping

From `../research/zealc/07-unresolved.md` and `holyc/AUDIT.md` §6:

| Item | Status | Lands in | Mitigation |
|------|--------|----------|------------|
| U2 redundant-REX decoding (`48 F3 48 0F B8 C0`) | OPEN (hardware needed) | none (asm bytes only) | irrelevant to language semantics; revisit only if byte-exact POPCNT emission is ever required |
| U3 MOVHLPS/MOVLHPS `XMM128` kludge | PARTIAL (kludge still at HEAD, `OpCodes.DD`:315–316) | M7 | reproduce documented kludge; byte goldens; undocumented operand combos stay advisory |
| U4 CPUID gating | RESOLVED (no gating; `FXSAVE` unconditional) | M5/M6 | capability table selects mechanism, not semantics |
| U5 `%o` discard / no-default switch | RESOLVED | M2/M3 | T23 + StrPrint-shaped fixtures encode resolved behavior (`"%o %o\n",1,0` → `" \n"` is a *host StrPrint* behavior — only testable if/when a StrPrint-compatible host exists; marked accordingly) |
| U7 Zenith-era lineage | PARTIAL (git provenance pinned) | none | no compiler impact |
| U8 0xA9 separator (`⌐`, `20 a9 20`) | RESOLVED | none (OS logging) | host-service concern |
| U9 `BCnt`/`set_bits_table` | RESOLVED | none (kernel runtime) | runtime-adjacent; out of compiler scope |
| U10 REX-without-clamp matrix | PARTIAL (mechanism proven; per-opcode XMM8–15 matrix open) | M7 | goldens for documented cases; matrix gaps advisory |
| Doc-vs-source discrepancies (holyc/README notes 1–7) | recorded | M1–M4 fixtures | each note maps to a fixture or a recorded permissive choice |
| All expectations Source-derived | standing caveat | harness metadata | `03` §1 banner + promotion workflow (W-GT, optional) |

## 5. Open questions for reviewers

| # | Question | Proposal |
|---|----------|----------|
| Q1 | Entry-point convention (HolyC has no `main()`) | `--entry <symbol>` required; runtime `_start` shim calls it. Default symbol name? (`main` would collide with F1's spirit; propose no default — explicit flag only) |
| Q2 | C ABI for externs vs faithful internal ABI for prebuilt-module interop | C ABI now; module interop deferred (`01` §8). Confirm deferral |
| Q3 | `#exe {}` in v1? | Defer to post-v1 decision (M8 review) |
| Q4 | Global asm `.BIN` data generation | Defer (M7 note) |
| Q5 | Byte-fidelity default in `holyc-asm` | Reproduce documented quirks (U3/U10) by default; no "cleanup" mode |
| Q6 | Licensing formalities: SPDX `AGPL-3.0-only` per compiler crate + `MIT OR Apache-2.0` runtime; Cranelift compatibility confirmed by counsel | M0 action item |
| Q7 | AArch64 CI runner availability | Provision at M0; if unavailable, AArch64 gating moves to M5-with-local-runner and the claim narrows accordingly |
| Q8 | Authorize W-GT (ground-truth runs of reference compilers in emulation) now or later? | Later; expectations stay Source-derived (provisional) meanwhile |

## 6. Standing assumptions

1. `~/Documents/GitHub/TempleOS` and `~/Documents/GitHub/ZealOS` remain
   strictly read-only; no CI job or test touches them.
2. No compiler has been executed anywhere in this project so far; all
   semantic knowledge is Source-derived. The first executed artifacts are
   *our own* compiler's conformance runs (M1+).
3. Rust Edition 2024 (MSRV ≥ 1.85, V6); dependencies limited to the Cranelift
   family + standard CLI/serialization crates, license-audited at M0.
4. The research corpus (`research/`) is the semantic baseline and is not
   modified by implementation work; new verification notes go to
   `research/notes/` (created at M0).
5. This roadmap contains no implementation; commencement requires review
   approval of Q1–Q8 and the milestone gates above.
