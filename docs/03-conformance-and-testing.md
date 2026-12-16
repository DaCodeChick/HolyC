# 03 — Conformance-driven development and testing

Evidence tags: **[S]** corpus/source-derived, **[P]** proposed design decision.

## 1. Foundational principle: what "conformance" means here

Every expected result in `../research/holyc/conformance/` and
`../research/zealc/06-test-cases.md` is **Source-derived** (traced through
reference-tree source) or **Inferred** — **nothing has been executed** against
a real HolyC/ZealC compiler (no compiler was run during research; both
reference trees are source-only and were never booted). Therefore:

- A green conformance run means *"this compiler matches the documented
  semantics as researched"*, **not** *"matches TempleOS/ZealOS behavior"*.
  The two can differ wherever the corpus records **[U]** items or
  doc-vs-source discrepancies (`holyc/README.md` notes 1–7).
- The harness records the evidence class of every expectation in test
  metadata and prints a standing banner: *expectations are Source-derived
  (provisional)*.
- **Promotion workflow:** an expectation may be promoted
  `source-derived → experimentally-verified` only by running the reference
  compiler on the same input (ground-truth workstream W-GT, §7) and recording
  the run (date, reference revision, observed output). Until then, tests
  whose expectations rest on **[U]** items carry an `unresolved-ref` tag and
  a non-failing "advisory" status where the corpus itself is uncertain.

This discipline is inherited from the research policy: never fabricate
evidence or expected results; record doc-vs-source discrepancies without
smoothing them.

## 2. Test corpus → requirement mapping

The corpora already enumerate the test surface; the harness consumes their
IDs directly so every failing test points at a cited requirement.

| Corpus IDs | Subject | Consumed at milestone (see `04-roadmap.md`) |
|------------|---------|---------------------------------------------|
| HC-LEX-01…31 | lexer, literals, comments, directives, lookahead quirk | M1 (golden); `#assert` condition *evaluation* is M3 const-eval (M2 folds only the documented constant subset — the deferred obligations are recorded in `research/notes/m2-audit-remediation.md`) |
| HC-TYP-01…23 (+ZC-DIFF-01 amendment) | types, packed layout, sizeof/offset, pointer stars | M2 |
| HC-EXP-01…19 + 16a | operators, precedence, casts, no-short-circuit, range comparisons | M2 (semantics), M3 (execution) |
| HC-STM-01…21 + 19a + 05a + 22 | statements, switch/sub-switch, goto, try/catch, lock, asm-in-fun, labeled stmts, **top-level auto-execution** | M3–M4 |
| HC-FUN-01…21 + 22 (03/17 amended) | functions, default args (incl. non-trailing/empty slots), linkage, **intern-bound register/flag builtins** | M2–M3 |
| HC-ERR-01…03 + registry conditions | diagnostics | M2 (golden), ongoing |
| HC-ARC-* / §2 no-gating note | runtime/OS/arch boundary behavior | M3+ (gating) |
| T1–T23 | minimal executable test cases (T8/T9/T10 post-audit; T23 added; M4: T8/T23 are execution gates, T10 runs in the `sema` lane — the range check is a semantic diagnostic) | M3–M4 execution gates |
| TZ-01…TZ-22 | dialect-contrast cases | M6 |
| ZC-DIFF-01…16 | dialect delta catalogue | M6 (each DIFF gets ≥1 test) |
| ZC-INS-01…09 | inline-asm opcode deltas, U3/U10 quirks | M7 (byte-level goldens) |
| ZC-MOD-01…03, ZC-RT-01…04 | module format/runtime deltas | deferred features; tests dormant until those land |

Rule: **no milestone closes with an unmapped, in-scope corpus ID.** Deferred
features (module formats, `#exe`, `.BIN` data generation) keep their IDs in
the manifest with `status: deferred` so coverage is visible, not lost.

## 3. Test kinds

| Kind | What it asserts | Runner mode | Example anchors |
|------|-----------------|-------------|-----------------|
| `unit` | lexer tokens, parser AST snapshots, sema symbol/layout tables | `--parse-only` / Rust unit tests | HC-LEX golden token streams; packed-layout offset tables (HC-TYP) |
| `diag` | exact diagnostic identities (stable codes — never message wording), conditions, spans, exit codes, `no_warn` suppression | `--parse-only`, JSON diagnostics compared | every catalogued registry condition ≥1 trigger each (ZC-DIFF-08); T9 (unclosed `start:` group), T10 (range limit), HC-ERR-* |
| `sema` | M2 semantic lane: diagnostic identities, conditions, spans, and exit status of lex+parse+sema (JIT mode) | default runner mode | `conformance/sema/` (HC-TYP/HC-FUN/HC-EXP/HC-STM/HC-ERR gates, ZC-DIFF seeds) |
| `run` | program stdout/exit status | `--jit` (M3: `kind = "exec"` manifests run the full JIT pipeline in-process with captured host-service output) and `--aot` (M5; both must pass) | T1–T4, T6, T7, T24 (`conformance/holyc/`; deferred T5 records the scalar sub-integer union-view frontend gap); TZ subset |
| `bytes` | exact emitted machine-code sequences | `holy-asm` goldens; optional `--emit-bytes` | ZC-INS-*, U3 kludge encoding, U10 REX-without-clamp fixtures, flag-fusion islands (`add; setc al; and eax,1`) |
| `advisory` | expectations resting on **[U]** items or known fidelity gaps — run and report, never fail the gate | any | `i4` reg-retention example (§01 §5.5), `Carry` non-adjacent uses, `$$`-in-asm island position |
| `differential` | same source under both dialects; output identical except the documented ZC-DIFF deltas | both dialects | `PTR_STARS_NUM` (`****p` legal HolyC / error ZealC), `PopCount` presence, `#assert` file:line wording |
| `layout` | `sizeof`/`offset`/member-offset goldens incl. multi-level access | unit | HC-TYP; `holyc/README` note 1 |
| `arch-gated` | behavior that exists only on one target | target-filtered | asm tests (x86-64 only), `popcnt` instruction vs fallback, `LOCK` prefixes, `interrupt` flag |

⚠-flagged corpus expectations (x86-64-hardware-dependent, e.g. TZ cases
depending on instruction behavior) run only on the gated target and keep the
corpus's ⚠ marker in metadata.

## 4. Harness design **[P]**

- **Manifest**: one TOML file per test (or a directory of small manifests)
  — *M1 status*: the implemented harness parses a strict, documented subset
  of this schema with a purpose-built reader (no TOML dependency; adopting
  one is an open decision) and executes `command`, `unit`, and `diag`
  manifests in-process. Runner: `holyc-conformance` binary; compiler
  modes refuse to run before their milestone instead of faking results
  (`conformance/README.md`):
  `{ id, dialect: holyC|zealc|both, source, kind, targets: [x86_64|aarch64|any],
  evidence: source-derived|verified, unresolved-ref?, expected: {stdout?,
  exit?, diagnostics?[], bytes?}, status: active|deferred|advisory }`.
  IDs are the corpus IDs verbatim — traceability is the point.
- **Runner** (`holyc-conformance` binary or `cargo xtask conformance`):
  modes `--parse-only` (unit/diag), `--jit`, `--aot`, `--bytes`,
  `--dialect`, `--target`; aggregates per-milestone gate reports; deterministic
  output ordering; JSON report artifact for CI.
- **Fixtures**: minimal original programs (like T1–T23), never OS source.
- **M4 additions**: T10 (`sema` lane, HC-D019 at the range span), T25
  (advisory `Caller(i)` exec fixture — liveness only, addresses never
  pinned), TZ-16/TZ-16b (ZealC differential seeds: bare-case switch
  without `end:` compiles; unclosed `start:` raises HC-D021).
  Each fixture cites its requirement ID in a header comment.
- **Differential harness**: runs the `both`-dialect tests twice and diffs
  against an expected-deltas list derived from `zealc/02` (ZC-DIFF catalogue);
  an *undocumented* delta fails the suite — this is the guard that keeps the
  two dialects from drifting apart accidentally.
- **Evidence promotion tooling**: `--record-verified <run-id>` writes the
  observed result + provenance into test metadata (W-GT only, §7).

## 5. Negative and diagnostic coverage policy

- Every catalogued language condition gets ≥1 trigger test that asserts the
  diagnostic **identity (`HC-D###` code), condition, severity, and source
  span** — never the reference message wording or its whitespace. Diagnostic
  messages are original and informative (AGENTS.md, Design principles);
  historical reference wording and citations live in `research/`, not in the
  test or in `src/`.
- Rejection tests mirror acceptance tests: the function-macro `#define` form
  is rejected; ternary/bit-fields/F32 are rejected per HC-LEX/HC-TYP.
  `dft` and `continue` are *not* rejections: neither is a keyword in the
  reference (`default` is keyword 24; there is no `continue` keyword —
  HC-STM-01), so both are ordinary identifiers and must be **accepted as
  such** (`dft:` parses as a label; `continue;` as an expression statement).
  These are keyword-absence tests, not rejection tests.
- Error-reporting policy: the parser latches at the first error (all parse
  levels unwind while the latch is set). The **lexer is the documented
  exception**: lexical conditions are per-instance — each offending literal
  or constant-expression identifier is reported, and a single run may carry
  several lexer diagnostics in source order. Conformance `expect_diag`
  lists pin the exact ordered list, so the exception is observable and
  tested, not incidental.
- **Permissiveness tests (fidelity, not laxity):** the reference silently
  accepts forms other toolchains reject — asm "will not report certain
  invalid forms" (`Doc/Asm.DD`), `%o` discarded silently, type mismatches
  reinterpreted. Accept-fixtures for documented quirky forms are required;
  adding *new* validation errors is a conformance violation (§01 §9 rule).
  T-class capability diagnostics are tested as emitted-only-on-use.
- Exit-status tests: error count > 0 → nonzero exit; warnings alone → zero
  exit (error/warning counts drive the compiler exit status).
- `no_warn` scope tests: warning suppressed in scope, errors not.

## 6. CI and gates

- Per-commit: `cargo fmt`, `clippy -D warnings`, unit tests, `--parse-only`
  conformance (fast lane).
- Per-milestone: full gates per `04-roadmap.md` (JIT + AOT execution,
  differential, bytes where applicable) on x86-64; AArch64 from M5 (Q7 runner
  availability).
- Determinism: no wall-clock/network dependence in conformance runs; JIT and
  AOT runs of the same test must produce identical stdout (code-layout
  differences are invisible to language-level output).
- Reference trees are never touched by CI (read-only guarantee enforced by
  path allow-lists in test fixtures).

## 7. Ground-truth workstream (W-GT) — optional, needs authorization

Promotion of expectations to experimentally-verified requires running the
*reference* compilers (TempleOS V5.03 / ZealOS builds) on test inputs — e.g.
in an emulator/VM. This is **out of current scope**: it needs separate
authorization, toolchain/emulator research, and produces artifacts outside
this repo's license story. Until W-GT runs:

- all expectations remain Source-derived (provisional),
- **[U]**-linked tests stay `advisory` where the corpus is genuinely unsure,
- the architecture avoids depending on any unresolved behavior where a
  permissive choice is documented (§01 §5.3).

Known **[U]** items that could force conformance revisions if W-GT contradicts
the corpus (tracked in `04-roadmap.md` §4): U2 (REX redundancy — asm bytes
only), U3 (MOVHLPS/MOVLHPS kludge — `bytes` tests), U10 (REX clamp matrix —
`bytes` tests), plus the corpus's own recorded doc-vs-source discrepancies
(`holyc/README` notes 1–7, e.g. the resolved `%o` discard behavior).

New fidelity-gap advisories added by the verification pass (`05`): the `i4`
reg-var-retention example (§01 §5.5 — deterministic storage model diverges,
fixture advisory), `Carry`/`GetRFlags` flag adjacency (best-effort via
fusion islands; non-adjacent uses advisory), `$$`-in-asm island-local
position, `Caller(i)` chain-edge semantics, built-in float-constant bit
patterns (x87 10-byte vs F64), `To*` conversion-helper origin (library vs
builtin — resolve at M2).

## 8. What is deliberately *not* tested in v1

- Performance/benchmark suites (no requirement; Cranelift optimizer assumed
  adequate — revisit only with evidence).
- Fuzzing (lexer/parser) — a reasonable post-v1 hardening step, not a v1 gate.
- Mutation testing — deferred; the `.gitignore` already anticipates
  `cargo-mutants`, no v1 commitment.
- Cross-target equivalence beyond stdout/exit parity (instruction-level
  differences are expected and invisible).
