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
| R4 | Library-level exception model (§01 §5.4, revised) — **no** native unwinding needed; the reference mechanism is KExcept library code + `SysTry`/`SysUntry` compiler emission **[S]** `holyc/09` (re-verified), `HC-STM-12…15` | corpus | must |
| R5 | Raw x86-64 inline asm with byte-faithful encodings, quirks included (U3, U10), emitted as islands around Cranelift-style IR code. **The asm language is non-standard** ("They're not standard … will not report certain invalid forms", `Doc/Asm.DD`): custom parsing required regardless of backend; permissiveness (silent acceptance of invalid forms) must not be inverted by an external assembler | `holyc/10`, `zealc/03`, U3/U10; verification pass `05` Area 2 | must (x86-64 only) |
| R6 | Full control of packed-aggregate layout (classes packed; no bit fields) | F5 **[S]** | must — but layout is *our* job in any backend (aggregates never reach the backend, §01 §5.2) |
| R7 | F64 arithmetic only (no F32); C-like float semantics as documented | F6 **[S]** | must |
| R8 | `PopCount`: instruction where available, software fallback otherwise; no CPUID gating in either reference tree (U4 resolved) | F12 **[S]**, `zealc/03` | must |
| R9 | Diagnostic-quality integration (spans, stable IDs) — backend-agnostic | §01 §9 | must — frontend concern |
| R10 | Integer/syscall-centric code: no heavy vectorizer or loop-optimizer needed for v1; correctness of scalar codegen dominates | `holyc/12`, `holyc/13` | context |
| R11 | Dependency weight, build simplicity, Rust-native toolchain, auditability, Edition-2024 alignment | requirement statement | must |
| R12 | Debug info beyond symbol names | none in corpus (language documents no debug format) | won't-have (v1) |
| R13 | Flag-model builtins (`Carry`, `GetRFlags`, `GetRBP`, `SetRFlags` — `_intern IC_*`, `KernelB.HH`:251–254; IC machine models an implicit flag contract, `OptLib.HC`:260–268) | F24; verification pass `05` Area 3 | must on x86-64 (best-effort), T-class elsewhere |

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
| R4 | ✅ | the library-level exception model needs zero backend support; Cranelift's *lack* of native EH is irrelevant (and avoids importing DWARF semantics that would be less faithful) |
| R5 | ⚠️ no asm injection | Cranelift cannot inject raw bytes mid-function. Mitigation (§4): out-of-line islands + save/restore stubs + direct calls + adjacent-block fusion — works with stock Cranelift because an island is just an out-of-line code blob reached by a call. Constraints (T-class diagnostics): RET/IRET/RET1 and jmp-out in islands, USE16/32, absolute-RSP assumptions; `$$`-in-asm is island-local |
| R13 | ⚠️ no flag model | Cranelift IR has no flag values. Mitigation (§01 §7.5): flag-adjacent fusion islands on x86-64 (`add; setc al; and eax,1` as one raw blob); non-adjacent uses get T-class warnings. **LLVM has the same gap** (no flags as IR values) — not a differentiator |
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
| R4 | ✅ | the library-level exception model remains our choice for faithfulness; native unwind available but *unused* |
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
encodings — already isolated into `holy-asm` (§4), which is an assembler,
not a code generator.

**Verdict:** rejected for v1. Revisit only if a future requirement appears
(e.g. freestanding kernel-targeted HolyC with custom code models, or
byte-exact whole-program reproduction of reference output) that no existing
backend can meet.

## 4. Inline-asm integration analysis (the decisive technical risk)

The requirement (R5/F11, refined by the verification pass `05` Areas 1–2):
HolyC `asm{}` blocks contain raw x86 instructions in a **non-standard**
opcode language with register-level operand syntax, intra-block flags flow,
fall-through to the next statement, a documented register-preservation
contract (preserve RBP/RSI/RDI/R10–R15; free to clobber RAX/RBX/RCX/RDX/R8/R9
— `Doc/GuideLines.DD`), and documented encoder quirks (U3, U10) that are part
of the observable artifact for anyone comparing emitted bytes.

Analysis of the three integration strategies:

1. **Decode-to-IR** (translate each x86 instruction into backend IR):
   rejected. Byte fidelity is lost immediately (U10's unclamped REX, U3's
   kludge second-arg encoding, ModRM edge cases), and the reference semantics
   *are* the bytes. This strategy fails R5 by construction.
2. **Backend asm injection** (insert raw bytes mid-function): LLVM's MC
   layer could do this; Cranelift cannot; custom could. Even with LLVM this
   means driving MC directly (FFI-heavy) because HolyC asm text is not LLVM
   asm-string syntax.
3. **Out-of-line islands + stubs** (chosen, **[P]**, refined by `05` Area 1):
   each `asm{}` block is assembled by `holy-asm` into a raw blob;
   codegen emits a call to an out-of-line stub that saves **all GP
   registers + `rflags`** (stronger than the documented contract — compliant
   code unaffected; contract violations protected instead of corrupting reg
   vars; leniency divergence documented), jumps to the blob, and restores.
   Intra-block flags/registers work natively (real machine code, real
   fixups). Works with stock Cranelift: an island is a separate code location
   reached by a normal call; JIT/AOT pipelines need no backend extension.
   Refinements from the verification pass:
   - **Frame-pointer prologues everywhere** (documented reference frame
     layout `PUSH RBP; MOV RBP,RSP`) → island code reaches locals/args via
     RBP exactly as inline code does; the RBP chain also backs `Caller(i)`.
   - **Adjacent-block fusion**: consecutive blocks in one basic block merge
     into a single island, preserving the register/flag flow the reference's
     in-place `IC_ASM` emission gives them.
   - **T-class constraints**: RET/IRET/RET1 and jumps out of the island
     rejected (they would act on the stub, not the function); USE16/USE32
     rejected in-function (image-mode concern, deferred); `$$`-in-asm
     island-local; stack balanced by the stub; XMM not saved by default
     (contract silent; Q11).
   - Precedent: the reference itself compiles blocks separately
     (`CmpJoin(cc,CMPF_ASM_BLK)` → `IC_ASM`) — islands differ in placement,
     not unit.

This strategy is backend-neutral (would work with LLVM or custom too) and
keeps `holy-asm` independently testable with byte-level goldens
(`ZC-INS-*`, U3/U10 fixtures).

## 5. Comparison summary

| Criterion (weight) | Cranelift | LLVM | Custom |
|--------------------|-----------|------|--------|
| R1 x86-64 + AArch64 | ✅ | ✅ | ✅ (years of work) |
| R2 JIT | ✅ design center | ⚠️ heavy | build-it |
| R3 AOT objects | ⚠️ verify `cranelift-object` | ✅ best | build-it |
| R4 library-level exceptions | ✅ (no support needed) | ✅ (unused) | ✅ |
| R5 asm islands | ✅ via §4 design | ⚠️ awkward/FFI | ✅ trivial |
| R13 flag builtins | ⚠️ fusion islands | ⚠️ same gap (no IR flags) | ✅ |
| R6/R7/R8 | ✅ | ✅ | ✅ |
| R10 scalar-centric fit | ✅ | overkill | ✅ |
| R11 deps/build/audit | ✅ best | ❌ | ✅ (but all cost is ours) |
| R12 debug info | ⚠️ | ✅ | build-it |
| License fit (AGPL-3.0-only compiler) | ✅ Apache-2.0+LLVM exc. | ✅ Apache-2.0+LLVM exc. | n/a |
| Total v1 cost | low | medium (deps) | very high |

## 6. Recommendation **[P → V: confirmed at M0, 2026-12-12]**

**M0 verification outcome (`research/notes/backend-verification.md`):** all three LLVM
fallback triggers below were tested and **none fired**. Cranelift **0.138.1** (newest
stable at verification time; the former 0.135.x pin is superseded) compiles, links, and
executes HolyC-shaped code on host aarch64 and cross-target x86-64 (via Rosetta 2), with
21/21 feasibility probes passing. Four assumptions were sharpened and are recorded in
the notes §6/§9 — most importantly: **AOT output must be PIC** (absolute text
relocations are rejected by ld64), **by-value struct arguments must never be emitted**
(unsupported on aarch64, stack-passed on x64 — scalarize/sret only, per D5), cross-ISA
codegen requires the `all-native-arch` cargo feature, and the flag-model builtins (R13)
are confirmed to have **no** public-Cranelift route, making fusion islands the only
mechanism (D15).

**Cranelift** as the v1 backend, with:

- `holy-asm` (own assembler — *required*, not merely preferred: the asm
  language is non-standard, §3.1/R5) for R5 — backend-independent by the §4
  design;
- library-level exception model (§01 §5.4) — backend-independent;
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
`holy-asm` keep that door open without sunk cost — `holy-asm` is reusable
under any backend.

## 7. What each choice does *not* buy

- Cranelift: no LTO/PGO, limited debug info, no mid-function asm injection
  (mitigated), AOT emitter less proven (verified at M0/M5), no IR flag model
  (R13 mitigated by fusion islands).
- LLVM would add: DWARF, native EH, linker-driver polish — none required.
  It would **not** fix the three cross-backend fidelity gaps: flag-model
  builtins (LLVM IR has no flag values either), `$$`-in-expression
  patch-points (position values are backend-agnostic work), and physical
  register pinning for `reg Rn` + asm interaction (no stable public API in
  either). These are therefore **not** LLVM fallback triggers.
- Custom would add: total control — at the cost of the project's success
  probability.

## 8. Verify-at-M0 list — **executed 2026-12-12** (results in `research/notes/backend-verification.md`)

| # | Fact | Status at M0 | Result (evidence class) |
|---|------|--------------|-------------------------|
| V1 | Version/governance/cadence | **resolved [D]** | newest stable 0.138.1 (2026-12-04), multiple stable releases/month; no stagnation |
| V2 | Object formats/relocs | **resolved [V]** | Mach-O + ELF emitted; host + x86-64 (Rosetta) linked and executed; s390x BE ELF emitted; **PIC mandatory** for linkable output |
| V3 | `popcnt` lowering | **resolved [V]** | IR op available; aarch64 → vector sequence, x86-64 baseline → SWAR sequence; semantic, not `bytes`, concern |
| V4 | JIT symbol API | **resolved [V]** | static `symbol` table + `symbol_lookup_fn` fallback both work and compose |
| V5 | Licenses | **resolved [S]** | all 66 transitive crates permissive (Apache-2.0-WITH-LLVM-exception / MIT / BSD / Zlib / Unlicense); AGPL compiler + Apache deps coherent; `holyc-runtime` must stay Cranelift-free; Q6 license formalities resolved 2026-12-13 (texts + SPDX test-verified) |
| V6 | MSRV | **resolved [V]** | 0.138.1 declares `rust-version = 1.97.0` < our 1.100 baseline |
| V7 | AArch64 CI runner | **open [U]** | not verifiable from this host; deferred to CI milestone (Q7 rule: recorded, not silent) |
| V8 | Frame-pointer control | **resolved [V]** | `preserve_frame_pointers=true` yields FP prologues on both targets; must be a codegen invariant |
| V9 | Context switch per target | **resolved [V]** (aarch64) | setjmp/longjmp resumes inside a Cranelift JIT frame with callee-saved regs intact; **must be whole-function asm** (Rust `asm!` frames corrupt captured SP); x86-64 flavor unprobed |
| V10 | `$$` patch-points | **resolved [V]** | `write_function_addr` data cells resolve post-finalize and stay writable; no public flag/carry ops exist → fusion islands are the only route (confirms D15) |
| V11 | Keystone | **unchanged** | rejected on syntax/permissiveness/quirk grounds (`05` Area 2); M0 did not revisit |

Each verified fact is recorded with date + method + evidence class in
`research/notes/backend-verification.md` (the research corpus remains the semantic
baseline and is not modified by verification notes).
