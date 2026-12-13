# 02 — Backend evaluation: Cranelift vs LLVM vs custom codegen

Evidence tags: **[S]** corpus/source-derived, **[I]** inferred, **[P]**
proposed, **[V]** verify-at-M0 (fact from model knowledge that must be
confirmed against current crate/toolchain documentation before M0 closes —
see §8).

## 1. Requirements extracted from the corpus

| ID | Requirement | Source | Weight |
|----|-------------|--------|--------|
| R1 | Generate correct code for x86-64 **and** AArch64 | requirement statement; F16 (`holyc/13`) | must |
| R2 | In-process JIT with fast startup (HolyC culture is compile-and-run; the reference compiler JITs) | `holyc/08`, `holyc/12`, `HC-ARC-*` | must |
| R3 | AOT native object emission, linkable with a system toolchain | requirement statement | must |
| R4 | Software exception frames (§01 §5.4) — **no** native unwinding needed; the CExcept model is compiler/runtime-cooperative **[S]** `holyc/09`, `HC-STM-12…15` | corpus | must |
| R5 | Raw x86-64 inline asm with byte-faithful encodings, quirks included (U3, U10), emitted as islands around Cranelift-style IR code | `holyc/10`, `zealc/03`, U3/U10 | must (x86-64 only) |
| R6 | Full control of packed-aggregate layout (classes packed; no bit fields) | F5 **[S]** | must — but layout is *our* job in any backend (aggregates never reach the backend, §01 §5.2) |
| R7 | F64 arithmetic only (no F32); C-like float semantics as documented | F6 **[S]** | must |
| R8 | `PopCount`: instruction where available, software fallback otherwise; no CPUID gating in either reference tree (U4 resolved) | F12 **[S]**, `zealc/03` | must |
| R9 | Diagnostic-quality integration (spans, stable IDs) — backend-agnostic | §01 §9 | must — frontend concern |
| R10 | Integer/syscall-centric code: no heavy vectorizer or loop-optimizer needed for v1; correctness of scalar codegen dominates | `holyc/12`, `holyc/13` | context |
| R11 | Dependency weight, build simplicity, Rust-native toolchain, auditability, Edition-2024 alignment | requirement statement | must |
| R12 | Debug info beyond symbol names | none in corpus (language documents no debug format) | won't-have (v1) |

Note what is *not* required: native unwind tables (R4 removes the usual
LLVM ace), DWARF (R12), LTO/PGO (out of scope), SIMD intrinsics beyond
whatever asm provides, cross-endian or non-LP64 targets (F16).

## 2. Candidates

- **Cranelift** — Rust-native codegen framework (rust-lang governance;
  **[V]** current governance/version), dual Apache-2.0/MIT license, JIT-first
  design, x86-64 + AArch64 backends, `cranelift-object` for AOT object
  emission, moderate optimizer (inlining, simple dataflow), no C++ toolchain.
- **LLVM** — via Rust bindings (`inkwell` or direct FFI). Full-featured:
  both ISAs, native unwind, DWARF, mature optimizer, object emission via
  external `llc`/clang driver (LLVM's built-in object emitter is limited
  **[V]**). Cost: multi-GB C++ dependency, unsafe FFI surface, slower
  builds, governance far outside the project.
- **Custom** — write x86-64 and AArch64 emitters, register allocation,
  instruction selection, relocations, object formats, and (for AOT) linker
  integration from scratch.

## 3. Per-candidate evaluation

### 3.1 Cranelift

| Req | Status | Notes |
|-----|--------|-------|
| R1 | ✅ both ISAs | AArch64 backend mature for LP64-LE **[V]** |
| R2 | ✅ | `cranelift-jit` is the design center; finalize-to-buffer + symbol resolution fits our host-resolver hook (§01 §6.2) |
| R3 | ⚠️ usable | `cranelift-object` emits ELF/Mach-O/COFF **[V]**; maturity is moderate — M0 verification task; fallback: JIT-compile-then-dump is *not* acceptable, system-`cc` linking path must be proven at M5 |
| R4 | ✅ | software frames need zero backend support; Cranelift's *lack* of native EH is irrelevant (and avoids importing DWARF semantics that would be less faithful) |
| R5 | ⚠️ no asm injection | Cranelift cannot inject raw bytes mid-function. Mitigation (§4): out-of-line islands + save/restore stubs + direct calls — works with stock Cranelift because an island is just an out-of-line code blob reached by a call. Constraint: islands are statement-granular; `RET1`/`argpop`-style frame interaction inside asm is constrained and tested |
| R6 | ✅ | we own layout; MIR lowers aggregates to scalar ops before Cranelift IR |
| R7 | ✅ | f64 ops, documented float semantics implemented in lowering; Cranelift float behavior is IEEE — matches HolyC F64 expectations as documented (`holyc/11`); float edge conformance tests at M3+ |
| R8 | ✅ | Cranelift has a `popcnt`-class opcode or it lowers to a runtime call/software sequence **[V]**; capability table picks instruction vs fallback; software fallback is always available, so this is never a blocker |
| R9 | ✅ | Cranelift sources spans/locations well enough for ICE attribution |
| R10 | ✅ | scalar integer codegen is its strength; optimizer is adequate, and we add no optimizer of our own |
| R11 | ✅ best | pure Rust, one consistent license family (Apache-2.0 WITH LLVM-exception), fast builds, small dependency tree, auditable, Edition-2024-friendly |
| R12 | ⚠️ limited | some debug-info support exists but is not a priority; acceptable (R12 is won't-have) |

**Unsupported/constrained summary:** no mid-function asm injection (mitigated,
§4); AOT object emission less battle-tested than LLVM's (M0/M5 verification);
limited debug info; no LTO/PGO (out of scope anyway); aggregate/struct support
in IR is minimal (we never use it — by design).

### 3.2 LLVM

| Req | Status | Notes |
|-----|--------|-------|
| R1 | ✅ | both ISAs, best-in-class |
| R2 | ⚠️ | JIT possible (ORC/MCJIT) but heavyweight; startup and process-integration cost |
| R3 | ✅ best | object emission via `llc`/clang driver; however this pulls a C++ toolchain into the build/deploy story |
| R4 | ✅ | software frames still our choice for faithfulness; native unwind available but *unused* |
| R5 | ⚠️ | inline-asm *strings* exist, but HolyC asm is raw register-level text with its own operand syntax and quirk encodings; mapping it onto LLVM's constraint model loses byte fidelity (U3/U10) and adds a translation layer. MC-level raw emission is possible but means driving LLVM's MC layer directly — deep FFI |
| R6/R7/R8 | ✅ | trivially |
| R9 | ✅ | (frontend concern) |
| R10 | ✅ overkill | optimizer maturity irrelevant per R10 |
| R11 | ❌ | multi-GB C++ dependency, unsafe bindings (`inkwell`), slow CI builds, version churn; conflicts with "avoid unnecessary dependencies" |
| R12 | ✅ best | DWARF etc. — but R12 is won't-have |

**Unsupported/constrained summary:** nothing language-critical is unsupported;
the case against LLVM for v1 is R11 (dependency weight/build/auditability)
plus R5 fidelity awkwardness, while its advantages (R3 polish, R12) target
requirements we don't have.

### 3.3 Custom

Everything is "supported" — including byte-exact reproduction of the
reference encodings everywhere — at the cost of building and maintaining:
two ISAs, instruction selection, register allocation, peephole/opt,
relocation handling, object formats (ELF/Mach-O/COFF), JIT memory management,
and a test matrix that effectively re-creates a backend project. Estimated
effort: multiple engineer-years before M3-equivalent output, with the
highest correctness risk in the project (register allocation and ABI bugs).
The only requirements that *force* custom work are byte-exact asm
encodings — already isolated into `holyc-asm` (§4), which is an assembler,
not a code generator.

**Verdict:** rejected for v1. Revisit only if a future requirement appears
(e.g. freestanding kernel-targeted HolyC with custom code models, or
byte-exact whole-program reproduction of reference output) that no existing
backend can meet.

## 4. Inline-asm integration analysis (the decisive technical risk)

The requirement (R5/F11): HolyC `asm{}` blocks contain raw x86 instructions
with register-level operand syntax, intra-block flags flow, fall-through to
the next statement, and documented encoder quirks (U3, U10) that are part of
the observable artifact for anyone comparing emitted bytes.

Analysis of the three integration strategies:

1. **Decode-to-IR** (translate each x86 instruction into backend IR):
   rejected. Byte fidelity is lost immediately (U10's unclamped REX, U3's
   kludge second-arg encoding, ModRM edge cases), and the reference semantics
   *are* the bytes. This strategy fails R5 by construction.
2. **Backend asm injection** (insert raw bytes mid-function): LLVM's MC
   layer could do this; Cranelift cannot; custom could. Even with LLVM this
   means driving MC directly (FFI-heavy) because HolyC asm text is not LLVM
   asm-string syntax.
3. **Out-of-line islands + stubs** (chosen, **[P]**): each `asm{}` block is
   assembled by `holyc-asm` into a raw blob; codegen emits a call to an
   out-of-line stub that saves all volatile GP registers + `rflags`, jumps to
   the blob, and restores on completion. Intra-block flags/registers work
   natively (the blob is real machine code with real fixups). Cross-statement
   register/flag preservation is *stronger* than the reference (which does
   not model EFLAGS across ICs — **[I]**, flagged for ground truth). Works
   with stock Cranelift: an island is a separate code location reached by a
   normal call; the JIT/AOT pipelines need no backend extension. Constraint:
   statement granularity — asm that assumes it is inlined into the caller's
   frame (`RET1`, `argpop`, direct stack-frame manipulation) is documented as
   constrained, with dedicated conformance tests; `holyc/10`'s examples are
   the test seed.

This strategy is backend-neutral (would work with LLVM or custom too) and
keeps `holyc-asm` independently testable with byte-level goldens
(`ZC-INS-*`, U3/U10 fixtures).

## 5. Comparison summary

| Criterion (weight) | Cranelift | LLVM | Custom |
|--------------------|-----------|------|--------|
| R1 x86-64 + AArch64 | ✅ | ✅ | ✅ (years of work) |
| R2 JIT | ✅ design center | ⚠️ heavy | build-it |
| R3 AOT objects | ⚠️ verify `cranelift-object` | ✅ best | build-it |
| R4 software exceptions | ✅ (no support needed) | ✅ (unused) | ✅ |
| R5 asm islands | ✅ via §4 design | ⚠️ awkward/FFI | ✅ trivial |
| R6/R7/R8 | ✅ | ✅ | ✅ |
| R10 scalar-centric fit | ✅ | overkill | ✅ |
| R11 deps/build/audit | ✅ best | ❌ | ✅ (but all cost is ours) |
| R12 debug info | ⚠️ | ✅ | build-it |
| License fit (AGPL-3.0-only compiler) | ✅ Apache-2.0+LLVM exc. | ✅ Apache-2.0+LLVM exc. | n/a |
| Total v1 cost | low | medium (deps) | very high |

## 6. Recommendation **[P]**

**Cranelift** as the v1 backend, with:

- `holyc-asm` (own assembler) for R5 — backend-independent by the §4 design;
- software exception frames — backend-independent;
- AOT via `cranelift-object` + system linker, **gated on M0 verification**
  of object-format coverage (ELF on Linux, Mach-O on macOS) and M5 proof;
- capability table gating `popcnt`/asm/`LOCK`/`interrupt` per target.

**LLVM fallback triggers** (switch only if these materialize, documented so
the switch is a decision, not a drift):

1. M0/M5 verification shows `cranelift-object` output cannot support the
   AOT story we need (e.g. required object format or relocation type
   missing);
2. native unwind or DWARF-quality debug info becomes a hard requirement
   (currently won't-have, R12);
3. Cranelift governance/stagnation makes continued dependency unsafe
   (**[V]** current status at M0).

**Custom codegen**: rejected for v1 (§3.3); the §4 island design and
`holyc-asm` keep that door open without sunk cost — `holyc-asm` is reusable
under any backend.

## 7. What each choice does *not* buy

- Cranelift: no LTO/PGO, limited debug info, no mid-function asm injection
  (mitigated), AOT emitter less proven (verified at M0/M5).
- LLVM would add: DWARF, native EH, linker-driver polish — none required.
- Custom would add: total control — at the cost of the project's success
  probability.

## 8. Verify-at-M0 list (backend facts from model knowledge)

| # | Fact to verify | Method |
|---|----------------|--------|
| V1 | Current Cranelift version, governance, release cadence; AArch64 backend maturity | crates.io / rust-lang repo docs |
| V2 | `cranelift-object`: supported object formats (ELF/Mach-O/COFF), relocation coverage, maintenance status | repo docs + smoke test emitting a trivial object |
| V3 | Cranelift `popcnt`-class opcode availability per ISA (instruction vs runtime-call lowering) | IR reference docs + smoke test |
| V4 | Cranelift JIT symbol-resolution API shape for the host-resolver hook (§01 §6.2) | `cranelift-jit` docs |
| V5 | License texts: Cranelift Apache-2.0 WITH LLVM-exception; compatibility note for AGPL-3.0-only distribution | LICENSE files + counsel (Q6) |
| V6 | MSRV: Edition 2024 requires Rust ≥ 1.85; confirm Cranelift MSRV compatibility | crates.io metadata |
| V7 | AArch64 CI runner availability for gating (Q7) | CI provider docs |

Each verified fact gets recorded with date + source in
`research/notes/backend-verification.md` (created at M0; the research corpus
remains the semantic baseline and is not modified by verification notes).
