# Portable HolyC/ZealC Compiler in Rust — Architecture & Roadmap

**Status:** M1 implemented (frontend complete: lexer, directives, full
documented grammar → AST; records: `../research/notes/m1-implementation.md`
and the corrective pass `../research/notes/m1-corrective-pass.md`, plus the
independent-audit remediation
`../research/notes/m1-audit-remediation.md`). M0 (2026-12-12) put the
workspace, crate boundaries, licensing metadata, diagnostics infrastructure,
conformance-harness skeleton, and CI in place. The
**M0 backend verification** passed first: 21 feasibility probes on Cranelift
**0.138.1** (host aarch64; x86-64 via Rosetta 2), recommendation **PROCEED**
(no LLVM fallback trigger fired); invariants in `01` §13.8, results in
`../research/notes/backend-verification.md`. The M0 implementation record is
`../research/notes/m0-implementation.md`. A **critical verification pass**
(`05`) re-checked the architecture against the corpora and reference trees
line-by-line and revised `01`–`04` accordingly (including two corrections to
the research corpus itself).

**Companion material.** All language facts cited here come from the research
corpus, which is the authoritative semantic baseline:

- `../research/holyc/` — HolyC language research (15 numbered docs, conformance
  spec `conformance/` with requirements `HC-LEX-*`, `HC-TYP-*`, `HC-EXP-*`,
  `HC-STM-*`, `HC-FUN-*`, `HC-ERR-*`, `HC-ARC-*` and test cases T1–T23), plus
  `AUDIT.md`.
- `../research/zealc/` — ZealC-vs-HolyC comparative research
  (`ZC-DIFF-*`, `ZC-INS-*`, `ZC-MOD-*`, `ZC-RT-*`, tests TZ-01…TZ-22,
  `07-unresolved.md` U1–U10), plus `AUDIT.md`.
- Reference trees `~/Documents/GitHub/TempleOS` @ `c26482b` and
  `~/Documents/GitHub/ZealOS` @ `15c29eb` remain strictly read-only. No source
  from either tree is incorporated into the compiler; the compiler is written
  from documented semantics only (see `01-architecture.md` §9).

## Documents

> **M0 backend verification (2026-12-12):** executed; results, limitations and the
> proceed recommendation are in `../research/notes/backend-verification.md`.
> Backend invariants it fixed are in `01` §13.8; V-item statuses in `02` §8.

| # | Document | Contents |
|---|----------|----------|
| 01 | [01-architecture.md](01-architecture.md) | Design drivers from the corpus, compiler stages, crate boundaries, IR design, dialect handling, runtime/OS/architecture layering, ABI & entry decisions, diagnostics, licensing & provenance |
| 02 | [02-backend-evaluation.md](02-backend-evaluation.md) | Requirement extraction, Cranelift vs LLVM vs custom codegen evaluation, inline-asm integration analysis, recommendation and fallback triggers |
| 03 | [03-conformance-and-testing.md](03-conformance-and-testing.md) | Test strategy, corpus-ID → milestone mapping, harness design, evidence-class handling, negative/differential testing, CI gates |
| 04 | [04-roadmap.md](04-roadmap.md) | Milestones M0–M8 with conformance gates and exit criteria, deferred features (+ design-now constraints), unresolved-research mapping, open questions for reviewers |
| 05 | [05-critical-verification.md](05-critical-verification.md) | Verification pass over the nine review areas: island semantics, assembler necessity, conversion model, diagnostic classes, top-level execution, ABI separation, target parity, exception fidelity, deferred-feature constraints; corpus corrections applied |

## Key decisions at a glance

| ID | Decision | Basis |
|----|----------|-------|
| D1 | One parameterized frontend (HolyC + ZealC dialects); dialect constants vs compiler options separated | `ZC-DIFF-13` core-language invariance; parsers/back ends are structural 0-diffs after rename normalization (`../research/zealc/01` §4) |
| D2 | Stage pipeline: lexer-with-directives → parser → sema → MIR → Cranelift IR → Cranelift backend | Corpus `02`,`05`,`06`,`14`; IC machine treated as compiler-internal, not semantics (`08`,`14`) |
| D3 | Custom typed MIR; no SSA framework, no custom optimizer; Cranelift's optimizer used as-is | Avoid unnecessary abstractions; language is integer/syscall-centric |
| D4 | Exceptions as **library-level KExcept-compatible machinery** (compiler emits `SysTry`/`SysUntry` + label placement; `holyc-runtime` implements the documented state machine), not native unwinding and not heavyweight MIR frames | `HC-STM-12…15`; `TempleOS/Kernel/KExcept.HC` re-verified line-level (`05` Area 8) |
| D5 | Platform C ABI for all functions and externs, with explicit separation rules (FP prologues everywhere, hidden argc/argv variadic vectors, caller-side default materialization, class values ≤8 B scalar / >8 B sret); internal HolyC ABI recorded as non-observable | Corpus `07`, `13`; `_extern`/`_import` are C bindings (`06` §6.12); `05` Area 6 |
| D6 | Inline asm: **custom assembler required** (the asm language is non-standard by design — "They're not standard…"; permissiveness must not be inverted); blocks emitted as out-of-line raw-code islands (save all GP+rflags, adjacent-block fusion, FP prologues) with T-class constraints; x86-64 targets only | Doc `10`, `Doc/Asm.DD`; `05` Areas 1–2 |
| D7 | JIT via Cranelift JIT; AOT via Cranelift object emission + system linker; HolyC-style relocatable module formats (TOSB/ZXE) deferred | `08`, `12`; module format fully documented (`../research/zealc/04`) for later |
| D8 | `#exe {}` compile-time execution deferred (JIT-reuse design sketch only); `#assert`/`#if*`/`#include`/`#define` are in-scope lexer-level features | Corpus `02` §2.10; no `HC-*` requirement covers `#exe` execution |
| D9 | Four diagnostic classes (D language / C compiler-original / R runtime / T target-capability); permissiveness rule: no new warnings beyond catalogued conditions by default | `ZC-DIFF-08/09/10`; `HC-ERR-*`; `05` Area 4 |
| D10 | Four-layer separation: permissive `no_std` language runtime / host-OS externs (embedder-provided) / compiler host services / target layer with capability table | Requirements; corpus `12`, `13`, `HC-ARC-*` |
| D11 | License split: compiler crates **AGPL-3.0-only**; `holyc-runtime` **MIT OR Apache-2.0**; no TempleOS/ZealOS code incorporated; conformance tests are original minimal programs | Requirement; repo `LICENSE` is the unmodified AGPL-3.0 text |
| D12 | **Top-level statements auto-execute** (synthetic init block; JIT runs after compile, AOT at startup); no mandatory entry symbol — `--entry` optional | `Doc/Glossary.DD` (**Verified**); `05` Area 5 — retracts the original `--entry`-required design |
| D13 | Deterministic value/conversion model: truncate-on-store, extend-on-load, 64-bit evaluation, signedness-driven shifts; `i4` reg-retention example advisory **[U]** | `Doc/HolyC.DD` via `holyc/11` §11.1; `05` Area 3 |
| D14 | Both x86-64 and AArch64 first-class from M3 (first codegen); x86-only surface confined to the capability table | `05` Area 7 |
| D15 | Flag-model builtins (`Carry`/`GetRFlags`/`GetRBP`/`SetRFlags`) via flag-adjacent fusion islands on x86-64; T-class elsewhere — cross-backend gap, not an LLVM fallback trigger. **M0-confirmed: fusion islands are the only route** (no public Cranelift carry/flag ops or arch instruction modules) | `KernelB.HH`:251–254, `OptPass789A.HC`:748–765; `05` Area 3; `../research/notes/backend-verification.md` §4.9 |
| D16 | `holy-asm` (**Holy Assembler**, renamed from planning-era `holyc-asm`) is an independently usable assembler library: zero workspace dependencies (test-enforced), ISA backends feature-gated, standalone CLI and further ISAs left open, island-vs-image API split fixed at M0 | Owner direction 2026-12-12; `01` §11/§13.3; M0 boundary test |

## Reading guide for reviewers

- What changed after the critical review, and why → `05-critical-verification.md`
  (nine areas, each with evidence and verdict).
- Semantic fidelity questions → `01-architecture.md` §2 (every design driver
  carries a corpus citation and an evidence tag).
- Backend choice → `02-backend-evaluation.md` §6 (recommendation) and §4
  (inline-asm integration, the least-settled area).
- "What does *tested* mean here" → `03-conformance-and-testing.md` §1: every
  expected result in the corpus is **Source-derived**, not experimentally
  verified; the harness records that status explicitly.
- Decisions needing your input → `04-roadmap.md` §5 (Q1 resolved; Q2–Q12 open).
