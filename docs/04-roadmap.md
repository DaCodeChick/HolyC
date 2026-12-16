# 04 — Phased development roadmap

Evidence tags: **[S]** corpus-derived, **[P]** proposed plan/decision,
**[V]** verify-at-M0. Milestone gates reference corpus IDs defined in
`03-conformance-and-testing.md` §2. M0 and M1 are implemented (see the
per-milestone notes below and `research/notes/`); the remaining milestones
are the plan of record for review.

## 1. Milestone overview

| M | Name | Scope in one line | Primary gates |
|---|------|-------------------|---------------|
| M0 | Foundations | workspace, licenses, CI, diagnostics skeleton, harness skeleton, backend verification | V1–V7 closed ✅ 2026-12-12 (PROCEED); CI workflow in place (`.github/workflows/ci.yml`; unexecuted on GitHub — standing item, `m0-implementation.md` §12) |
| M1 | Lexer & parser (HolyC) | tokens, directives, full grammar with quirks → AST | HC-LEX-01…31 golden; parser snapshots |
| M2 | Semantic analysis | scopes, permissive types, layout, functions, diagnostics registry | HC-TYP/HC-FUN/HC-EXP (semantics)/HC-ERR; per-condition registry triggers |
| M3 | MIR + JIT (x86-64 **and AArch64**) | lowering, const-eval, Cranelift JIT, host ABI, top-level init execution | T1–T7 subset + T24, HC-EXP-16a execution, HC-STM basic execution — both targets |
| M4 | Control flow & exceptions | goto, library-level try/catch/throw (`SysTry`/`SysUntry` + runtime KExcept semantics), switch completeness, lock | T8–T23 execution; HC-STM-05…16, 19, 05a; TZ-16 — **implemented 2026-12-15, uncommitted pending owner review** (results in `research/notes/m4-implementation.md`; acceptance: AArch64 450/450, x86-64 via Rosetta 2 450/450) |
| M5 | AOT + cross-target parity | object emission, system linking, `#ifaot/#ifjit`, parity hardening | T-suite parity JIT vs AOT on both targets |
| M6 | ZealC dialect | DialectSpec, PopCount, decimal-only, extensions, wording deltas | TZ-01…22; ZC-DIFF-01…16 coverage; differential suite |
| M7 | Inline asm (x86-64) | `holy-asm`, island integration, quirk fidelity | ZC-INS-01…09; U3/U10 byte goldens; doc-10 examples |
| M8 | Hardening | cross-target polish, docs, (optional) `#exe` sketch review | full-suite green on both targets & dialects |

Dependencies are strictly linear M0→M4; M5 splits into AOT (x86-64) and
AArch64 tracks that can interleave; M6 needs M3+; M7 needs M4+M5 (islands in
both pipelines); M8 last.

## 2. Milestone detail

### M0 — Foundations  **[P — implemented 2026-12-12; results in `research/notes/m0-implementation.md`]**

**Work items**

1. Cargo workspace; six crates per `01` §11 with dependency rules encoded
   (workspace lints / `cargo-deny` allow-list). ✅ (rules enforced by
   `crates/holyc/tests/workspace_boundaries.rs`; `cargo-deny` not adopted — see notes §10.5)
2. Licensing: SPDX headers — compiler crates `AGPL-3.0-only`,
   `holyc-runtime` `MIT OR Apache-2.0`; copyright notices; reconcile with the
   repo's unmodified AGPL-3.0 `LICENSE` (Q6). Dependency license audit
   (Cranelift family only at this stage). ✅ SPDX in every source file +
   license split test-enforced; dependency audit done at M0 verification
   (all-permissive closure); license texts + SPDX verification landed in
   the finalization pass (Q6/Q14 resolved — see `research/notes/m0-implementation.md` §13).
3. CI: fmt/clippy/test, conformance fast lane (`--parse-only`), deterministic
   output policy; AArch64 runner provisioning (Q7). ✅ workflow written
   (both lanes + cross-checks + harness lane); local equivalents green;
   first GitHub execution + Q7 pending.
4. Diagnostics: ✅ implemented, then redesigned in the M1 corrective pass. A
   single typed `DiagId` registry (`diag/ids.rs`) is now the source of truth
   for each condition's stable code (`HC-D###` language / `HC-C###`
   compiler), governance class, severity, and original message — replacing the
   historical verbatim-message catalog, the `original_message` escape hatch,
   and hand-maintained numeric constants. 70 conditions are catalogued (62
   language + 8 compiler after the M1 audit-remediation passes: the
   duplicated system-label condition `HC-D016` was retired — code 16 stays
   reserved — `HC-C006` `nesting too deep` and `HC-C007` `expression
   structure too deep` (the AST structural-depth guard) were added; static
   unions are reclassified as an implementation limitation, `HC-C033`);
   conformance asserts diagnostic identity/condition/severity/span, never
   reference wording. Each rejection
   is classified as a language restriction or an implementation limitation.
   Remaining runtime messages land with M2 sema. See
   `research/notes/m1-corrective-pass.md`.
5. Conformance harness skeleton: manifest schema (`03` §4), runner modes,
   report artifacts; **no tests migrated yet** (they arrive with their
   milestones). ✅ `holyc-conformance` runs the strict-subset manifests with
   status gating + JSON reports; self-tests green. M1 adds the `unit`/`diag`
   `--parse-only` lane and 9 HolyC fixtures under `conformance/holyc/`.
6. Backend verification tasks V1–V7 (`02` §8) executed and recorded in
   `research/notes/backend-verification.md` (new directory; research corpus
   untouched). **DONE 2026-12-12 — extended beyond V1–V7 to the full
   verification brief (V1–V11 + JIT/AOT/aggregates/islands/EH/targets/
   licensing): 21 probes green on cranelift 0.138.1; recommendation
   PROCEED (no fallback trigger fired); four design invariants added to
   `01` §13.8 (PIC-on AOT, never `StructArgument`, FP preservation,
   `all-native-arch` feature) plus the whole-function-asm EH rule and the
   islands-only flag route. Carry-over: V7 (CI runner) open; Linux/x86-64
   hardware re-verification deferred to the CI milestone (host was
   aarch64 + Rosetta 2).**

**Exit criteria:** V1–V7 recorded ✅ (2026-12-12); CI green on empty workspace —
local equivalents ✅ (fmt/clippy/test/doc green; x86-64 lane via cross-target
check, AArch64 natively; the GitHub workflow itself awaits its first push — V7/Q7);
harness runs a synthetic self-test manifest ✅ (3 pass + 1 deferred skip, JSON
report); license metadata in place ✅ (per-crate SPDX headers + license split,
test-enforced; the repo `LICENSE` remains the pre-existing unmodified AGPL-3.0
text — no new license text files created; per-crate license-file formalities
closed in the finalization pass, Q6 resolved 2026-12-13 — see
`research/notes/m0-implementation.md` §13).
**Risks:** `cranelift-object` inadequacy discovered here → invoke LLVM
fallback trigger 1 (`02` §6) *before* any language code exists — this is
exactly why V2 is an M0 task. **M0 outcome: trigger 1 not fired —
`cranelift-object` emit/link/execute verified for Mach-O and ELF (incl.
x86-64 cross and s390x BE), conditional on PIC (`01` §13.8 item 8).**

### M1 — Lexer & parser (HolyC)  **[P — implemented 2026-12-13; results in `research/notes/m1-implementation.md`]**

> **M1 corrective pass (2026-12-13).** The frontend was decoupled from
> reference-implementation fidelity per the `AGENTS.md` design principles
> ("language compatibility is required; implementation fidelity is not").
> Done and verified: the diagnostics redesign (typed `DiagId` registry, own
> messages, identity-based conformance — see
> `research/notes/m1-corrective-pass.md`) and the governance-doc updates.
> The independent M1 acceptance audit and its remediation are recorded in
> `research/notes/m1-audit-remediation.md`. Remaining, recorded there with
> design and open decisions: the data-carrying `TokenKind` refactor (done —
> see the remediation record), the AST idiomatic-Rust audit, and the inline
> reference-citation cleanup of production comments (done in the remediation
> pass).

**Scope:** lexer with char bitmaps, literals (decimal/hex/binary, char
constants, strings with documented escapes), nested `/* */` comments,
identifier rules; directive handling per `01` §7.1 (`#include`, `#define`
string consts, `#assert` parse, `#if`-family incl. `#ifaot/#ifjit`,
`#help_index/#help_file`), one-token-lookahead facade reproducing the
trailing-`;` quirk; recursive-descent parser for the full documented grammar
with quirks: postfix-only casts, no ternary, no `continue`, `do..while`
trailing `;`, bare-case switch entries, `start:`/`end:` groups, labeled
statements, `lock{}`, `asm{}` (parse-only at this stage; semantics M7),
`_extern`/`_import`/`_intern` keywords, default args incl. non-trailing with
**empty argument slots** (`Test(,3);` — F23), **paren-less calls** (`Dir;` —
F23, gap G2), **top-level statements** (F19/HC-STM-22 — parsed and collected;
execution lands in M3), and the lexer's **programmatically injectable
stream stack** (`01` §13.1, for deferred `#exe`).

**Gates:** HC-LEX-01…31 golden token-stream tests; parser snapshot suite
(one fixture per grammar quirk, each citing its HC-* ID); rejection tests
(ternary, bit fields, F32, function-macro `#define`); keyword-absence tests
(`dft` and `continue` are ordinary identifiers, not keywords — accepted as
such, never *rejected*: `dft:` parses as a label, `continue;` as an
expression statement).
**Exit:** all M1 gates green; AST covers every `Demo/*.HC`-shaped snippet in
the corpus (used as parse smoke fixtures, original rewrites only).
**Risks:** directive/lookahead quirk fidelity — mitigated by keeping the
facade's lookahead depth explicit and tested (HC-LEX citations).

### M2 — Semantic analysis  **[P]**

> **AST structural-depth invariant (M2 requirement).** Every
> parser-produced expression tree has bounded structural depth: the parser
> enforces `CompilerOptions::max_ast_depth` (default 512, `HC-C007`) at
> construction time, including for the iteratively parsed binary/postfix
> levels whose flat chains would otherwise build O(N)-deep left-deep trees.
> Recursive sema traversals, transforms, clones, comparisons, and
> formatting of parser-produced trees are stack-safe up to that limit — but
> the limit is the *only* depth guarantee: consumers must not assume
> unbounded structural depth (e.g. programmatically assembled trees) and
> must bound or iterate their own recursion where embedder-assembled trees
> can appear. See `parser/ast.rs` (`Expr` docs) and
> `research/notes/m1-audit-remediation.md` (second pass).

**Scope:** scopes & symbol tables (hash-table semantics documented; Rust
HashMap internally — observables are the diagnostics, not the table
structure); permissive type assignment & conversion rules (`holyc/11`) per the
**value & conversion model** (`01` §5.5: truncate-on-store / extend-on-load /
64-bit evaluation / signedness-driven shifts; `i4` reg-retention case
advisory); built-in float-constant table (`pi`, `log2_10`, `log2_e`,
`log10_2`, `loge_2` — F25, gap G6; bit patterns **[U]**); `To*` conversion
helper origin resolved (library vs builtin — **[U]** closed); packed layout
engine (classes, arrays, multi-level `sizeof`/`offset`, `$$=` member offsets
HC-TYP-18, `lastclass` metadata recorded — type names retained per `01`
§13.6); function signatures, linkage
(`static`/`public`/`extern`/`import`/`_extern`/`_import`/`_intern`),
`_intern` builtin table seeded with the register/flag family (`Carry`,
`GetRBP`, `GetRFlags`, `SetRFlags` — F24, HC-FUN-22); top-level statement
collection into the synthetic init block (F19); duplicate-label detection;
pointer-star count enforcement via `DialectSpec`
(`PTR_STARS_NUM`) — ✅ landed at M1 (the parser's type-declarator path
enforces the `DialectSpec` value; only the semantic *type* interactions
remain for M2); diagnostic registry (the historical "82-condition" figure
was the M0 seed survey count, per `m1-implementation.md`; the emitted
registry is **74 conditions** — 64 Language + 10 Compiler — with retired
codes 9/16/33/67/68 reserved; see `crates/holyc-frontend/src/diag/ids.rs`) wired
to parse and sema sites; `no_warn` scoping; warning/error counts → exit status;
diagnostic classes D/C/R/T per `01` §9.

**Gates:** HC-TYP-01…23 (+ZC-DIFF-01 amendment as differential seed);
HC-FUN-01…21 (sema-level); HC-EXP-01…19+16a (type/precedence level);
HC-ERR-01…03; ≥1 trigger test per catalogued condition asserting stable
diagnostic *identity* (code, class, severity), condition, arguments, and
exact spans — never message wording (messages are original and not part of
the conformance surface, `AGENTS.md` design principles); layout goldens
(`sizeof`/`offset` incl. note-1 multi-level access); exit-status tests.
**Exit:** golden-diag suite green for the HolyC dialect; ZealC template
deltas stubbed but untested (M6).
**Risks:** permissive-typing edges where the corpus is silent → recorded
**[U]**, handled permissively (reinterpret, no warning) per `01` §5.3.

### M3 — MIR + JIT (x86-64 and AArch64)  **[P — revised by `05` Area 7]**

> **DONE 2026-12-14** (landed as `48960b8`; audit remediation as
> `0599b3a`). Landed:
> MIR core + verify/render; three-way const-eval; full AST→MIR lowering
> (truncate/extend word model, non-short-circuit logicals, sret/variadic
> ABI materialization, `$$` patch points, top-level init F19);
> Cranelift 0.138.1 lowering on **both targets** (frame pointers on,
> per-function verifier with named failures); `cranelift-jit` session
> with embedder host services (`Print`/`PutChars`/`pow`, output
> captured); `holyc --jit [--entry fn]` CLI lane; `kind = "exec"`
> conformance lane. **Gates:** T1/T2/T3/T4/T6/T7 + T24 (top-level
> execution, gap G1) pass on aarch64 **and** x86-64 (Rosetta); the full
> workspace suite is green on both; HC-EXP-16a execution fixture
> (T3). **Recorded deviations/gaps:** T5 (scalar sub-integer union
> view) deferred — a frontend capability gap, not codegen (the T7
> deferral recorded at completion was re-examined by the independent
> audit: the three-dot range form was always supported; T7 is now
> active with the corrected three-dot fixture spelling — the corpus
> document's two-dot spelling is wrong versus the reference and stays
> untouched there); JIT builds without `is_pic` (cranelift-jit 0.138
> asserts PIC only on x86-64; the AOT lane at M5 keeps the `01` §13.8
> invariant); flag builtins remain controlled failures (M7);
> runtime arithmetic faults (e.g. integer division by zero) surface as
> process-level hardware traps, not controlled diagnostics. Details in
> `research/notes/m3-implementation.md`.
>
> **Independent audit + remediation** (`research/notes/
> m3-audit-remediation.md`): the completion claim above was audited
> against commit `48960b8` and found wanting in execution semantics
> (22 findings + observations — switch execution, variadic wire, the
> pointer-representation rule, class value semantics, diagnostics
> coverage). All findings are remediated and pinned by regression
> tests; the uniform variadic wire convention, the single-inheritance
> restriction (HC-D015 — both references hard-reject multiple bases;
> owner policy: preserved, no MI path exists or is proposed), and the
> variadic-extern ABI ruling (HolyC variadic ≠ C ABI; user variadic
> externs rejected HC-C013; host services keep the documented
> convention) are recorded in `01` §8.1 / this file. **Self-hosting is
> recorded as future work only** — no milestone claims it, and no
> M3 deliverable depends on it. Stage terminology (long-term direction,
> not a claim): **Stage 0** is this Rust-hosted compiler; the first
> HolyC-hosted compiler, whenever it is written, would itself be built
> by Stage 0; only later stages (a HolyC compiler built by a HolyC
> compiler) would *self-compile*.

**Scope:** MIR construction (typed CFG **with spans**, explicit conversions
per `01` §5.5, no-short-circuit lowering with the HC-EXP-16a guard comment,
switch primitive, goto/label edges, top-level init block, variadic hidden
`(argc, argv)` argument vectors, class values ≤8 B scalar / >8 B sret);
const-eval (global initializers, `#assert`, case ranges, array sizes,
constant `sizeof`/`offset`); Cranelift lowering for the core instruction set
(integers, F64, comparisons, calls, memory) — **target-neutral by
construction; no x86-specific assumptions in MIR or lowering**; frame-pointer
prologues on both targets (V8); `$$`-in-expression patch-points (V10; T-class
constrained diagnostic only if verification fails); capability table
skeleton; `cranelift-jit` session with host-resolver hook; **top-level init
execution** (JIT: driver runs the init block after compilation — F19/HC-STM-
22; `--entry` optional addition, `01` §8.2); AOT/JIT mode plumbing for
`#ifaot/#ifjit`.

**Both targets from this milestone** (verification pass, `05` Area 7): the
JIT suite runs on x86-64 and AArch64 (runner availability per Q7; if
unavailable at M3, the AArch64 lane joins at the first milestone with a
runner and the deferral is recorded, not silent). Deferring AArch64 invited
x86-centric assumptions; capability-gated features (asm, flag builtins,
`LOCK`, `interrupt`, `popcnt` instruction selection) are the only x86
surface.

**Gates (execution):** T1–T7 subset runnable under `--jit` on both targets;
**T24 top-level execution** (gap G1); HC-EXP-16a
execution test (both operands of `&&`/`||`/`^^` observed to evaluate —
side-effect counters); precedence/assoc execution fixtures; HC-STM-01…04
(blocks/if/for/while/do) execution; function call/return/default-args
execution incl. non-trailing/empty-slot calls (HC-FUN subset); variadic
`...`/`argc`/`argv` execution; class return/pass fixtures; F64 arithmetic
fixtures vs documented semantics; `$$`-in-expression fixture (V10 outcome).
**Exit:** JIT lanes green on both targets; AOT lane stubbed.
**Risks:** Cranelift API churn (pinned versions, V1/V6); float edge behavior
vs `holyc/11` — fixtures added per documented rule, any mismatch investigated
against corpus before touching codegen; V10 (`$$` patch-points) may force the
T-class constrained diagnostic — recorded, not silent.

### M4 — Control flow & exceptions  **[P — revised by `05` Area 8]**

**Scope:** `goto`/labels (HC-STM-18/19 incl. duplicate-label diagnostic);
switch completeness: bare-case auto-numbering, range validation & clamp,
duplicate-case error, sub-switch group desugaring with epilogue fall-through
(HC-STM-05a), no-match/no-`default` resume-after-switch (T23), `lock{}`
capability-gated (HC-STM-16); **library-level exception model end-to-end**
(HC-STM-12…15, `01` §5.4): compiler emits `SysTry(catch,untry)`/`SysUntry()`
around try blocks with addressable labels + local-spill marking (HC-STM-13);
`holyc-runtime` implements KExcept semantics — per-host-thread task state
(`except_ch`, `except_callers[8]` cap, `catch_except` stop flag,
innermost-first handler queue), setjmp-style context switch with the
documented restore set (RBP/RSI/RDI/R10–R15/RFLAGS → platform callee-saved +
FP chain via capability table, V9), FP-chain `Caller(i)` walk, host
log/panic hooks; `throw` lowers to a runtime call (payload ≤ 8 bytes);
`throw` outside `try` behavior per corpus (unhandled → panic hook).

**Gates:** T8–T23 execution green (T9/T10 as diagnostics, T23 as execution);
TZ-16 differential seed; HC-STM-05…11, 19, 05a, 12…16 execution + diagnostic
tests; SubSwitch-shaped regression (original rewrite of `Demo/SubSwitch.HC`
semantics: bare cases print without epilogue, grouped cases fall through to
epilogue — citing HC-STM-05a); exception runtime unit tests independent of
any backend (handler order, payload, stop flag, caller capture, unhandled
path); `Caller()` edge semantics advisory fixtures.
**Exit:** full HolyC execution suite green under JIT on both targets;
exception model matches every documented observable.
**Risks:** exception observable-behavior gaps (corpus documents mechanism,
not every interleaving) → permissive choices recorded **[U]** + advisory
tests; ground-truth candidates for W-GT; AArch64 restore-set equivalence
(callee-saved + FP chain) verified by the same runtime unit tests.

### M5 — AOT + cross-target parity  **[P — re-scoped by `05` Area 7]**

AArch64 lowering/JIT landed in M3 (both targets first-class from first
codegen); M5 adds the AOT pipeline and hardens cross-target parity.

**Scope:** `cranelift-object` emission (ELF/Mach-O per host; coverage per V2),
system-linker integration, extern relocations, top-level init execution at
program start (runtime `_start` sequence / init array, `01` §8.2); `#ifaot`
behavior tests; parity hardening: run the full non-x86-gated suite on
AArch64 under both modes; `popcnt` instruction-vs-fallback selection per
target; `LOCK`/`interrupt` capability handling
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
ZealC `PTR_STARS_NUM` 3 behavior (the constant already lives in
`DialectSpec::zeal_c()` and the parser enforces it at M1; M6 covers the
message/behavior deltas), `PopCount` builtin (instruction via capability table,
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

### M7 — Inline asm, x86-64  **[P — refined by `05` Areas 1–2]**

**Scope:** `holy-asm` — a custom assembler is **required** (the asm language
is non-standard: "They're not standard … will not report certain invalid
forms", `Doc/Asm.DD`; system assemblers/Keystone cannot consume it without a
custom parser anyway and would invert permissiveness): opcode tables
transcribed from `OpCodes.DD` semantics (325 `OPCODE` entries, 1,297 lines;
both trees; deltas per ZC-INS-*), `IEF_*` operand-form flags, operand syntax
& register forms (type-prefixed, segment overrides), `LABEL:`/`LABEL::`/`@@`
local labels, `ALIGN`, `DU8/16/32/64`, `DUP()`, `IMPORT`, two-pass fixups;
**permissiveness fidelity**: no validation errors the reference would not
emit (gap G8 fixtures); island integration per `01` §7.3 (stub saves/restores
**all GP regs + `rflags`**; XMM not saved by default — Q11; adjacent-block
fusion; FP prologues); quirk fidelity: U3 (MOVHLPS/MOVLHPS `XMM128` kludge)
and U10 (REX-from-register-number without clamp; `size_arg_mask` consumption)
reproduced by default with byte-level goldens; flag-fusion islands for
`Carry`/`GetRFlags` (`01` §7.5); T-class constraints: RET/IRET/RET1 and
jmp-out rejected in islands, USE16/32 rejected in-function (image mode
defered), `$$`-in-asm island-local; `LIST/NOLIST` per doc `10`; AArch64
`asm{}` → documented diagnostic (arch separation); API separates island
codegen from image-mode output now (`01` §13.3).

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

Every deferral carries a **design-now constraint** (`01` §13, `05` Area 9):
lexer stream injectability, first-class symbol/extern model, island/image API
split in `holy-asm`, versioned runtime host-hook ABI, spans in MIR from M3,
type-name metadata, and `$$`-in-expression patch-points (not deferrable —
HC-EXP-07).

| Feature | Why deferred | Where documented for later |
|---------|--------------|---------------------------|
| `#exe {}` compile-time execution | no HC-* requirement; tooling-oriented; JIT-reuse sketch exists | `01` §7.4; `holyc/08` |
| Global asm `.BIN` data generation (`ORG`/`BINFILE`/exports) | tooling, not in-function language semantics; `holy-asm` encoder reusable | `holyc/10`; M7 note |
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
| `i4` reg-var retention (`I32 i4=0x80000000; i4>>1` → `0x40000000`) | NEW **[U]** (`05` Area 3) — reproducible only under opaque reg-var retention | M2/M3 advisory fixture | deterministic storage model (`01` §5.5) reproduces 4/5 documented examples; fixture advisory; W-GT candidate |
| Flag-builtins flag adjacency (`Carry`/`GetRFlags`) | NEW **[U]** — cross-backend gap (no IR flag model in Cranelift *or* LLVM) | M3/M7 | fusion islands on x86-64; T-class warning non-adjacent; diagnostic AArch64; advisory fixtures |
| `To*` conversion-helper origin (library vs builtin) | NEW **[U]** | M2 | resolve by inspecting `KernelA.HH`/library declarations at M2; either way Layer 1/2 placement documented |
| Built-in float-constant bit patterns (x87 10-byte vs F64) | NEW **[U]** | M2 | F64 approximations; fixtures advisory |
| `$$`-in-expression patch-points (HC-EXP-07) | NEW **[V]** (V10) | M3 | Cranelift finalize-time patching verified at M0; constrained diagnostic only if it fails |
| `Caller(i)` chain-edge semantics; nested-throw interleavings | NEW **[U]** (`05` Area 8) | M4 advisory fixtures | permissive choices recorded; W-GT candidates |
| `Carry` corpus citation (KernelA.HH → KernelB.HH:251) | CORRECTED (this pass) | — | corpus fixed with audit note (`holyc/AUDIT.md` §7) |
| Doc-vs-source discrepancies (holyc/README notes 1–7) | recorded | M1–M4 fixtures | each note maps to a fixture or a recorded permissive choice |
| All expectations Source-derived | standing caveat | harness metadata | `03` §1 banner + promotion workflow (W-GT, optional) |

## 5. Open questions for reviewers

| # | Question | Proposal |
|---|----------|----------|
| Q1 | ~~Entry-point convention~~ **RESOLVED by `05` Area 5**: top-level statements auto-execute (Verified, `Doc/Glossary.DD`); synthetic init block; `--entry` optional addition, no default symbol | `01` §8.2 (revised) |
| Q2 | C ABI for externs vs faithful internal ABI for prebuilt-module interop | C ABI now (strengthened: `_extern`/`_import` are C bindings); module interop deferred (`01` §8). Confirm deferral |
| Q3 | `#exe {}` in v1? | Defer to post-v1 decision (M8 review) |
| Q4 | Global asm `.BIN` data generation | Defer (M7 note) |
| Q5 | Byte-fidelity default in `holy-asm` | Reproduce documented quirks (U3/U10) by default; no "cleanup" mode |
| Q6 | ~~Licensing formalities~~ **RESOLVED 2026-12-13**: license texts in place (root AGPL-3.0 verified against the GNU text; `holyc-runtime` LICENSE-MIT/LICENSE-APACHE) and SPDX identifiers test-verified against them (`workspace_boundaries.rs`); copyright-attribution lines left as official placeholders for the owner; optional counsel review remains available, non-blocking | resolved |
| Q7 | AArch64 CI runner availability | Both targets first-class from M3 (`05` Area 7); provision at M0; if unavailable, the AArch64 lane joins at the first milestone with a runner — recorded, not silent |
| Q8 | Authorize W-GT (ground-truth runs of reference compilers in emulation) now or later? | Later; expectations stay Source-derived (provisional) meanwhile |
| Q9 | Accept island constraints as T-class diagnostics (RET/IRET/RET1, jmp-out, USE16/32 in-function, `$$`-in-asm island-local, `reg Rn`+asm warning)? | Proposed yes (`05` Area 1) — alternatives (in-place injection) require a backend change Cranelift doesn't offer |
| Q10 | `Carry`/flag-builtins: fusion-island best-effort on x86-64 + T-class warning when non-adjacent; T-class diagnostic on AArch64? | Proposed yes (`05` Area 3) — cross-backend gap, not LLVM-solvable |
| Q11 | Island stubs do not save XMM registers by default (documented contract is silent; reference gives no cross-statement XMM guarantee) | Proposed yes; opt-in save later if evidence appears |
| Q12 | `i4`-style reg-retention fixtures advisory (not gate-failing) pending W-GT | Proposed yes (`05` Area 3) |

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
   approval of the open questions (Q2–Q12; Q1 resolved by `05` Area 5) and
   the milestone gates above.
