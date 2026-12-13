# M0 Implementation Record

**Date:** 2026-12-12 · **Scope:** M0 (Foundations) per `docs/04-roadmap.md`.
No language-processing code exists; nothing here implements M1+ behavior.
Evidence classes: **[V]** executed here, **[S]** source/manifest-derived,
**[U]** unresolved.

---

## 1. What was built

### Workspace (`Cargo.toml`, `rust-toolchain.toml`)

- Edition 2024, `rust-version = "1.100"`, resolver 3, six members under
  `crates/`; `verify/` (M0 probes) excluded as its own workspace. **[V]**
  (`cargo check --workspace --all-targets` green.)
- Toolchain pinned to **1.100.1** (`rust-toolchain.toml`, components
  rustfmt+clippy); MSRV remains 1.100. **[V]**
- Cranelift pinned via `[workspace.dependencies]` at **0.138.1** with
  `cranelift-codegen` feature `all-native-arch` (verified invariant 11,
  `docs/01` §13.8). `thiserror = "2"` is the only other direct dependency
  family (auto-approved class). `target-lexicon 0.13.6` for triple parsing.
  **[V]** (lockfile + build.)

### Crates (`docs/01` §11 boundaries)

| Crate | License | M0 content |
|---|---|---|
| `holyc` | AGPL-3.0-only | CLI (`--version/--help`; compilation requests exit with an explicit not-implemented error — never faked); `conf` harness library; `holyc-conformance` binary; boundary/pin tests |
| `holyc-frontend` | AGPL-3.0-only | **Diagnostics infrastructure** (§2 below) |
| `holyc-mir` | AGPL-3.0-only | Boundary + fixed invariants as crate docs: target-independence, spans-from-M3, explicit conversions, and the **two carry layers** (§3 below). No placeholder node types. |
| `holyc-codegen` | AGPL-3.0-only | **Target layer** (`target` module, §4 below); Cranelift deps pinned+declared; `asm-x86` feature gate off |
| `holy-asm` | AGPL-3.0-only | **Holy Assembler** boundary (§5 below); zero dependencies; `asm-x86` feature declared |
| `holyc-runtime` | MIT OR Apache-2.0 | `#![no_std]`, zero dependencies; constraints + planned contents as crate docs (§6 below) |

### Dependency rules — mechanically enforced

`crates/holyc/tests/workspace_boundaries.rs` **[V]** (5 tests, green):

- `holy-asm` depends on no workspace crate (independence).
- `holyc-runtime` has exactly zero dependencies (freestanding/permissive).
- Arrows point downward: MIR ↛ codegen/driver; codegen ↛ frontend/driver.
- License split matches the manifest text (runtime declares directly;
  compiler crates inherit workspace `AGPL-3.0-only`).
- Every `.rs` file carries the SPDX header matching its license class.

`crates/holyc/tests/pins.rs` **[V]**: each pinned Cranelift crate declared
from M0 is touched at type level; the unused-dependency lint is downgraded
in `holyc`/`holyc-codegen` with an in-file rationale (deliberate pins,
consumed M1/M3+).

---

## 2. Diagnostics infrastructure (`holyc-frontend::diag`)

Per `docs/01` §9 / D9:

- `DiagnosticClass { Language(D), Compiler(C), Runtime(R), Target(T) }`,
  `Severity { Error, Warning }` (exactly the reference's two aggregated
  counters), `Span { file, start, end }` with 1-based positions.
- `Diagnostic { class, id, severity, span, args }` with `DiagnosticId(u16)`
  — project-assigned stable IDs (`HC-D001`…); the reference-observable
  artifact remains the message wording.
- **Catalog seed: 41 of the 82** reference conditions from
  `research/holyc/conformance/06-errors.md` §§2–6, verbatim (including
  trailing `"at "` fragments and the verbatim double space in
  `"Not in fun.  Can't return a val "`), each with condition + source
  citation. The one *verified* ZealC reword (postfix typecasting,
  ZC-DIFF-08) is recorded; other ZealC wordings are `None` = "assumed
  identical — verify at M2", not guesses. Reference-internal faults
  (corpus §7) deliberately excluded. The remaining 41 of 82 messages are
  enumerated at M1/M2 with the same citation discipline. **[S]**
- Rendering: human (reference-wording prefix preserved for goldens;
  unfilled args appended, never silently dropped) and JSON (hand-rolled,
  deterministic key order, minimal escaping — no serialization
  dependency). Permissiveness rule encoded: no new warnings by default.
- Tests: 10 unit/integration tests **[V]** (catalog uniqueness/density,
  citation presence, conformance-critical spot checks, dialect reword,
  render goldens, JSON shape/escaping, class placeholder).

## 3. Carry semantics: the M0 distinction

Fixed in `holyc-mir` crate docs and `docs/01` §7.5:

1. **Arithmetic carry** (carry-out of n-bit add/borrow) is a pure function
   of operand values → representable **explicitly in MIR** (e.g. widening
   add whose high half is the carry-out); target-independent.
2. **Physical flag state** (`Carry`/`GetRFlags`/`SetRFlags`, IC flag
   fusion) depends on *how* the previous instruction was implemented →
   never a first-class MIR value; opaque fusion-eligible regions lowered
   only per-architecture (x86-64 fusion islands; T-class diagnostics
   elsewhere — M0-verified: no public Cranelift flag route exists).

## 4. Target data layout & capabilities (`holyc-codegen::target`)

- `TargetInfo::parse(triple)` — pointer width and endianness **derived from
  the triple** (target-lexicon); width `0` when the triple reports none —
  never guessed from host or arch names. `Arch` normalizes to
  `X86_64/AArch64/Riscv64/S390x/Other64/Other32`; `Other32` exists so the
  *representation* does not preclude 32-bit targets even though Cranelift
  0.138.1 lacks them (M0-verified §4.11). **[V]** (7 unit tests: x86-64,
  aarch64-darwin, s390x big-endian, i686 32-bit representation, invalid
  triples, capability whitelist, and a source-level guard that the module
  contains no `cfg!(target_*)` branching.)
- `Capabilities` — D10 "data, not `cfg`" whitelist table seeded only with
  M0-verified facts (`asm_islands`, `flag_builtins`, `popcnt` lowering
  class, `frame_pointers`); unlisted architectures get
  `Capabilities::none()` — an unverified target can never silently gain a
  feature. Table rows cite `backend-verification.md` sections.

## 5. `holy-asm` boundary (renamed from `holyc-asm`)

Owner direction: rename to **holy-asm** (Holy Assembler) and design as an
independently usable assembler library. Implemented at M0 as boundary +
documented constraints (no encoders — M7 work, no placeholders):

- zero workspace dependencies (test-enforced);
- ISA backends feature-gated (`asm-x86` declared, off);
- standalone CLI and additional instruction sets left open (not committed
  to, not precluded);
- island-codegen vs image-mode API split fixed as an M0 constraint
  (`docs/01` §13.3), fidelity/permissiveness requirement documented.

All `docs/` references updated (25 occurrences; 0 stale `holyc-asm`).
The historical `backend-verification.md` keeps its original wording under
an editorial note (audit-trail policy).

## 6. Runtime boundary (`holyc-runtime`)

`#![no_std]`, zero dependencies, `MIT OR Apache-2.0`. Documented
constraints: no TempleOS/ZealOS OS APIs (kernel-flavored semantics that the
language requires are reimplemented from documented behavior; OS services
arrive as versioned host hooks); no std/allocator/filesystem/hosted-OS
requirement (freestanding-capable); must never depend on Cranelift or any
AGPL crate (test-enforced). Planned M4/M5+ contents are listed in crate
docs, including the M0-verified whole-function-asm requirement for the EH
context switch.

## 7. Conformance harness skeleton

- Runner: `cargo run -p holyc --bin holyc-conformance -- <dir> [--report f]
  [--filter s]`; library in `crates/holyc/src/conf.rs`.
- Manifest: strict, documented **subset** of the `docs/03` §4 schema,
  parsed by a purpose-built reader — no TOML dependency at M0 (adopting
  one is an open decision, Q13 below). Unknown keys are errors.
- Status gating: only `active` gates; `deferred`/`advisory` reported.
- Compiler-driven modes (`--parse-only/--jit/--aot/--bytes`) and
  `--dialect/--target` filtering refuse to run before their milestones —
  explicitly, never faked.
- Self-tests `conformance/selftest/` (4 manifests): echo/exit-code/stderr
  separation + a deferred skip. **[V]** run: 3 pass, 1 deferred skip,
  exit 0, JSON report written.
- Real corpus tests (HC-*/T* IDs verbatim) migrate at their milestones.

## 8. CI (`.github/workflows/ci.yml`)

fmt + clippy (`-D warnings`) + test + doc on `ubuntu-latest` (x86-64) and
`ubuntu-24.04-arm` (AArch64); cross-target `cargo check` for the opposite
arch on each runner; harness self-test lane. **[U]** The workflow has not
executed on GitHub-hosted runners (no push yet; ARM runner availability is
the standing V7/Q7 item). Local equivalents below stand in for now.

## 9. Acceptance run (all on this host, 2026-12-12) **[V]**

| Check | Command | Result |
|---|---|---|
| Format | `cargo fmt --all -- --check` | pass |
| Compile | `cargo check --workspace --all-targets` | clean |
| Clippy | `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| Tests | `cargo test --workspace` | **all green** (frontend diag 10, codegen target 7, holyc conf 3 + boundaries 5 + pins 1, doc-tests 0) |
| Docs | `cargo doc --workspace --no-deps` | 0 warnings |
| AArch64 lane | native (host is aarch64) | covered by the rows above |
| x86-64 lane | `cargo check --workspace --target x86_64-apple-darwin` | clean (full Cranelift tree cross-checks) |
| Harness self-test | `holyc-conformance conformance/selftest` | 3 pass + 1 deferred, exit 0 |
| CLI | `holyc --version` / bare | version prints; compilation refused honestly |
| Backend probes | `verify/m0` (excluded workspace) | unchanged, still 21/21 (verified in the backend-verification pass) |

Reference repos untouched (read-only; no writes attempted).

## 10. Limitations & deviations

1. **CI unexecuted** on GitHub (V7/Q7 standing item); local equivalents ran.
2. **Catalog seed is 41/82** messages — the corpus groups only the
   conformance-relevant subset; the remainder needs a fresh extraction from
   the reference trees at M1/M2 (read-only work, already methodized).
3. **Manifest format is a strict subset**, not TOML (dependency
   minimalism); `docs/03` §4 annotated accordingly.
4. ~~No new license text files~~ **superseded by the finalization pass
   (§13): license texts added and SPDX-verified; Q6/Q14 resolved.**
5. `cargo-deny` (roadmap suggestion) not added — an external tool needing
   install; the boundary tests + metadata checks cover the M0 rules.
6. `holyc`/`holyc-codegen` declare not-yet-consumed pinned dependencies;
   the unused-dependency lint is downgraded **with in-file rationale**
   rather than deleting pins or faking usage beyond the `pins.rs` guard.

## 11. Decisions taken (delegated implementation choices, reported)

- **D16** `holy-asm` naming/independence (owner-directed; recorded in
  `docs/README.md`).
- Diagnostic IDs are project-assigned (`HC-Dnnn`); reference wording stays
  the conformance anchor.
- Harness manifest subset over TOML dependency (reversible at any time).
- ZealC catalog wordings left `None` (unverified) rather than guessed.
- `Capabilities::none()` default (whitelist) for unverified architectures.

## 12. Remaining open questions (unchanged unless noted)

Q2–Q12 as recorded in `docs/04-roadmap.md` §5, plus:

- ~~**Q13**~~ **RESOLVED 2026-12-13 (§13.4):** keep the subset reader for
  now; adoption triggers recorded.
- ~~**Q14**~~ **RESOLVED 2026-12-13 (§13.3):** license texts in place;
  copyright-attribution lines left as official placeholders (owner may fill).

---

## 13. Finalization pass (2026-12-13)

Repository hygiene and license formalities closing M0; no language code,
no M1 work.

### 13.1 Final-newline convention

- **`AGENTS.md`** adds the repository-wide rule: every non-empty,
  human-maintained text file ends with **exactly one LF** — no trailing
  blank lines, no CRLF. Exclusions: binaries, generated artifacts
  (`Cargo.lock`, `target/`), vendored dependencies (license texts stay
  byte-identical to upstream), the immutable reference repositories, empty
  files. Intentional internal whitespace is preserved (research corpora
  quote sources verbatim).
- **`.editorconfig`**: `end_of_line = lf`, `insert_final_newline = true`.
- **`scripts/check-final-newline.sh`**: portable check over git-tracked +
  untracked-non-ignored files (skips binaries via `grep -Iq .`, empties,
  `*.lock`); wired into CI as its own step and runnable locally. **[V]**
  — reports `ok (99+ text files)`.
- **Normalization [V]:** 39 project-owned files were missing the final
  newline (docs, corpora, manifests, probe sources, CI yaml); all fixed by
  appending exactly one LF — content otherwise untouched (verified: only
  end-of-file bytes changed; no file contained CR). `Cargo.lock`s and
  `.DS_Store` (git-ignored) excluded.

### 13.2 AGPL verification (root LICENSE)

The pre-existing root `LICENSE` was compared byte-for-byte against the
current canonical `https://www.gnu.org/licenses/agpl-3.0.txt` snapshot:
**identical except one cosmetic line-wrap** in the "How to Apply" appendix
(lines 636–637; same 34,523 bytes). Substantively the canonical GNU AGPL-3.0
text; left unmodified (owner's pre-existing file). **[V]**

### 13.3 Runtime license texts + SPDX verification (Q6/Q14 resolved)

- `crates/holyc-runtime/LICENSE-APACHE`: canonical Apache-2.0 text (copied
  byte-identical from a verified permissive upstream; contains no
  third-party attribution).
- `crates/holyc-runtime/LICENSE-MIT`: standard MIT permission text with the
  **official placeholder** attribution line (`Copyright (c) <year>
  <copyright holders>`) — filling in the copyright holder is an owner act;
  fabricating attribution is forbidden.
- `workspace_boundaries.rs::license_texts_match_spdx_identifiers` **[V]**
  verifies: root LICENSE is GNU AGPL v3; both runtime texts present and
  canonical; MIT keeps the placeholder; no third-party copyright rides along
  in our texts. This closes the SPDX-vs-texts consistency loop for the
  established boundary (compiler `AGPL-3.0-only` ↔ root text; runtime
  `MIT OR Apache-2.0` ↔ the two texts).
- Optional counsel review (old Q6 tail) remains available and non-blocking.

### 13.4 Q13 assessment: custom manifest reader vs maintained TOML parser

Measured footprint: the reader is ~185 lines of code (of a 503-line module
that also contains the runner and report writer) plus 3 unit tests, for a
**flat, strict 9-key schema** — unknown keys are hard errors, so it is not a
partial TOML implementation that can silently misparse; it is a different,
smaller format that merely wears a `.toml` extension.

- **Current burden: low and bounded.** The schema will not grow before M1
  (only `kind = "command"` is executable), and the strictness makes drift
  impossible.
- **Future risk: real.** Conformance manifests will eventually need
  diagnostics arrays, expected-delta lists, and possibly tables-of-tables
  (differential tests). Extending the hand-rolled reader past nesting is
  where maintenance cost turns nonlinear — reimplementing TOML badly.
- **TOML crate option:** `toml`/`toml_edit` are maintained and
  `MIT OR Apache-2.0` (compatible as a downstream dependency of the AGPL
  compiler; grows the transitive closure).

**Decision (recorded, reversible):** keep the subset reader through M0/M1;
adopt a maintained TOML crate — with owner dependency approval — at the
**first trigger**: (a) manifests need nested/array-of-table values or
multi-line strings, (b) a second consumer of manifests appears, or
(c) any parser bug is found. Extending the hand-rolled reader beyond the
flat schema is explicitly *not* an option.

### 13.5 Acceptance re-run (all gates, 2026-12-13) **[V]**

| Check | Result |
|---|---|
| `bash scripts/check-final-newline.sh` | ok (see §13.1) |
| `cargo fmt --all -- --check` | pass |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo test --workspace` | all green (incl. new license-text test) |
| `cargo doc --workspace --no-deps` | 0 warnings |
| `cargo check --workspace --target x86_64-apple-darwin` | clean |
| Harness self-test | 3 pass + 1 deferred, exit 0 |
| `verify/m0` probes (newline-normalized sources) | re-run, still 21/21 |
| TempleOS / ZealOS | 0 modified files (read-only respected) |
