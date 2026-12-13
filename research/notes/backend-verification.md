# M0 Backend Feasibility Verification — Cranelift

**Date:** 2026-12-12 · **Scope:** M0 only (backend feasibility; no production compiler code).
**Question:** Can `cranelift-*` serve as the v1 backend for the HolyC/ZealC compiler as
specified in `docs/01`–`docs/05`, and are the architecture's assumptions invalidated anywhere?

> **Editorial note (2026-12-12, post-M0):** the crate planned as `holyc-asm` in this
> document was renamed to **`holy-asm`** (Holy Assembler) by owner direction and is
> specified as an independently usable assembler library. References to `holyc-asm`
> below are historical and read as `holy-asm`.

**Evidence classes**

- **[V]** Experimentally verified on this host (test executed, result observed).
- **[S]** Source-derived (read from the pinned crate sources in the local cargo registry).
- **[D]** Documentation/ecosystem-derived (release metadata, platform docs).
- **[U]** Unresolved from this environment.

Nothing below was verified on hardware other than this host; see *Limitations*.

---

## 1. Environment and pins

| Item | Value | Evidence |
|---|---|---|
| Host | `aarch64-apple-darwin` (Apple Silicon, macOS) | [V] |
| Toolchain | rustc/cargo **1.100.1**, edition 2024 | [V] |
| Cranelift pin | **0.138.1** (newest stable at verification time) | [D] |
| Other direct deps | `target-lexicon 0.13.6`, `libc 0.2.191` | [V] |
| Transitive closure | 66 crates (`cargo tree` count) | [V] |
| Cross-exec helper | Rosetta 2 (`arch -x86_64`) for x86-64 execution | [V] |
| Inspection tools | Homebrew LLVM 23.1.7 (`llvm-objdump`), `otool`, `clang`, `nm`, `file` | [V] |
| Prototype workspace | `verify/m0/` (throwaway; `probe` crate, tests `t01`–`t10`) | — |

**Version-pin correction.** The docs-era pin was `0.135.11`. crates.io shows newest stable
**0.138.1** (2026-12-04) and newest overall `0.139.0-rc.1` (2026-12-05). All probes were
re-run green on **0.138.1**; every finding below holds on both pins unless noted. **[V]**

**Reproduce:**

```sh
cd ~/Documents/GitHub/HolyC/verify/m0
cargo test                      # 21 tests, all pass on cranelift 0.138.1
cargo test --test t10_targets -- --exact --nocapture   # target matrix + popcnt disasm
```

---

## 2. Verdict summary

**Recommendation: PROCEED with Cranelift 0.138.1 as the v1 backend**, with the four
conditions in §9. No LLVM fallback trigger fired:

1. *`cranelift-object` can't support the AOT story* — **not fired** (Mach-O + ELF emit,
   link, and execute on two ISAs; §4.5).
2. *Native unwind/DWARF becomes a hard requirement* — **not fired** (D4 already specifies
   library-level KExcept, not native unwinding; the context-switch probe proves the
   library-level model works with Cranelift frames; §4.8).
3. *Governance/stagnation* — **not fired** (multiple stable releases per month through
   2026-12; §4.11).

Four architecture assumptions were **invalidated or sharpened** and must be carried into
`docs/` (§8).

---

## 3. Test inventory (all green on 0.138.1)

| Test | Probes | Result |
|---|---|---|
| `t01_jit_host` (2) | JIT compile+execute on host; `JITBuilder::symbol` static table + `symbol_lookup_fn` fallback | [V] pass |
| `t02_conversions` (1) | truncate-on-store, extend-on-load, signed/unsigned shift, F64↔I64 bitcast, int↔float cvt, popcnt | [V] pass |
| `t03_packed` (2) | unaligned i32/i16/u8 at odd offsets via `MemFlagsData::new()` | [V] pass |
| `t04_aggregates` (3) | flat two-word return == C `{long,long}`; 24 B `StructReturn` (sret) matches a **clang-built C dylib caller**; by-value struct **argument** panics finalize on aarch64 | [V] pass |
| `t05_frameptr` (2) | `preserve_frame_pointers=true` yields FP prologue on aarch64 (`stp x29,x30,...` = `fd 7b bf a9`) and x86-64 cross-codegen (`55 48 89 e5`); absent when false | [V] pass |
| `t06_aot` (4) | host Mach-O emit→relocs→clang link→**execute**; x86-64 Mach-O emit→link→**execute under Rosetta**; x86-64 Linux ELF emit; **s390x big-endian ELF emit** | [V] pass |
| `t07_islands` (1) | `mmap(PROT_READ\|WRITE\|EXEC)` (+`MAP_JIT`, `pthread_jit_write_protect_np` W^X toggle on macOS); hand-assembled `movz w0,#7; ret` island called from JIT code | [V] pass |
| `t08_dollar` (1) | `$$`-style patch point: `DataDescription::write_function_addr` into a JIT data cell resolves to the function's final address after finalize; cell remains writable | [V] pass |
| `t09_ctxswitch` (3) | setjmp/longjmp minimal; native-only wrapper cycle; **longjmp resumes inside a Cranelift JIT frame** with the native caller's callee-saved registers intact (0x1234 sentinel through the JIT epilogue) | [V] pass |
| `t10_targets` (2) | supported/unsupported target matrix; popcnt lowering observation on aarch64 + x86-64 | [V] pass |

---

## 4. Findings by area

### 4.1 JIT and host interop — V4 [V]

- `cranelift-jit` `JITBuilder` compiles and executes on the host.
- Two symbol-resolution mechanisms both work and compose: a static table
  (`builder.symbol(name, addr)`) and a dynamic `symbol_lookup_fn(name) -> Option<*const u8>`
  fallback. This is sufficient for the runtime host-hook ABI (`docs/01` §5.4, D5): the
  runtime registers hooks by name; the compiler emits `declare_function` + call.
- JIT-compiled code calling a native function pointer stored in a data cell works
  (`t07`), which is the island-call and host-call mechanism.
- Default builder settings that matter: `use_colocated_libcalls=false`, `is_pic=false`
  for JIT (fine — JIT has no linker constraint; AOT differs, §4.5). [S]

### 4.2 Data layout, conversions, bitcasts [V]

- All value-model operations of `docs/01` §5.5 map to Cranelift IR ops and execute
  correctly: truncate-on-store (`istore32`), zero/sign-extend-on-load (`uload32`/`sload32`,
  `uextend`/`sextend`), sign vs. logical shift (`sshr`/`ushr`), F64↔I64 `bitcast`,
  `fcvt_to_sint`/`fcvt_from_sint`. The deterministic value/conversion model (D13) is
  directly expressible.
- **Packed/unaligned access works**: loads/stores at odd offsets with `MemFlagsData::new()`
  (no alignment assumption) execute correctly for i32/i16/u8 at unaligned addresses on
  aarch64. HolyC packed classes are therefore representable without tricks.

### 4.3 Aggregates and the C ABI — significant constraint [V]

- Cranelift IR has **no struct types**; aggregates must be flattened by the caller
  (`docs/01` D5's flatten/sret rule is not optional, it is forced).
- **Return**: a flat two-word return matches C `{long,long}` return conventions; a 24-byte
  `ArgumentPurpose::StructReturn` (sret) argument matches what **clang-compiled C** expects
  (differential test against a clang-built dylib caller). [V]
- **Arguments**: `ArgumentPurpose::StructArgument` **fails finalize on aarch64**
  ("not supported on arm64", `isa/aarch64/abi.rs`) and is **stack-passed on x86-64**
  (`isa/x64/abi.rs`) — the two disagree, and neither matches the platform C ABI for
  by-value structs in general. **Consequence:** the codegen layer must never emit
  `StructArgument`; class values must be scalarized (≤8 B, per D5) or passed/returned via
  sret pointers. The aarch64 behavior is now pinned by a test. [V]
- macOS `dlsym` quirk observed: exported symbols are stored mangled (`_name`) but
  `dlsym` resolves the **unmangled** name; `dlopen`/`dlsym` need NUL-terminated `CString`s.
  Relevant to any future `_extern`/`_import` dlopen-based loading. [V]

### 4.4 Calling conventions and frame pointers — V8 [V]

- Default call conv per target is platform-correct: x86_64 → SystemV, aarch64-apple-darwin
  → AppleAarch64, aarch64-linux → SystemV (`TargetIsa::default_call_conv`). [V]
- `settings.preserve_frame_pointers = true` produces a conventional FP prologue on both
  targets (aarch64: `stp x29, x30, [sp, #-16]!`; x86-64: `push rbp; mov rbp, rsp`);
  `false` omits it. The island/`GetRBP`/`GetRFlags` machinery (D6, D15) requires
  `preserve_frame_pointers=true` in the JIT/AOT config — recorded as a codegen-layer
  invariant. [V]
- Hidden `(argc, argv)` variadic vectors and caller-side default materialization are
  plain ABI facts implementable in the frontend→MIR lowering; nothing in Cranelift
  obstructs them. [S]

### 4.5 AOT: object emit, relocations, linking — V2 [V], **PIC is mandatory**

- `cranelift-object` emits **Mach-O (host), Mach-O (x86-64 cross), ELF (x86-64 Linux
  cross), ELF (s390x big-endian cross)**. Emit verified by `file`/`llvm-objdump`/`otool`. [V]
- **Executed end-to-end**: host aarch64 Mach-O and x86-64 Mach-O (under Rosetta 2) were
  emitted, linked with system `ld`/clang, and **run**. [V]
- **Significant finding:** with `is_pic=false`, calls to imported symbols emit **absolute
  text relocations** that modern ld64 rejects ("Illegal text-relocations"). With
  **`is_pic=true`** (GOT-indirect) the linked program links and runs. **The AOT config in
  `holyc-codegen` must default to PIC.** [V]
- `log2_min_function_alignment = 4` is needed to silence ld64 "alignment of atom too
  small / disabling chained fixups" warnings. [V]
- Relocation content verified with `otool -rv` (host) and `llvm-objdump -r` (ELF). [V]
- Big-endian headroom: the s390x ELF emitter produces correct BE relocations/symbols —
  the emitter is not hardwired little-endian. HolyC itself has no BE target, but this
  confirms no LE assumption is baked into the backend choice. [V]

### 4.6 Assembly islands and executable memory — V9-adjacent, D6 [V]

- Executable-memory management works on macOS: `mmap(PROT_READ|WRITE|EXEC)`, with the
  `MAP_JIT` + `pthread_jit_write_protect_np` W^X toggle path exercised as fallback.
  Linux `mmap`/`mprotect` is standard (not exercised here — host limitation). [V]
- A hand-assembled island (`movz w0, #7; ret`, 8 bytes) placed in such a page is callable
  from JIT-compiled code via the symbol table. The island→JIT interop path (raw bytes in,
  callable symbol out) is proven at the smallest possible scale. [V]
- The full custom assembler (`holyc-asm`) remains **required** per D6 — Cranelift provides
  no path for non-standard asm islands (see §4.9).

### 4.7 `$$` patch points — V10 [V]

- `DataDescription::write_function_addr` writes a function's address into a JIT data cell;
  after `finalize_definitions` the cell resolves to the function's **final** address
  (`get_finalized_function`), and the cell remains writable afterwards — i.e. patch-point
  semantics (write-then-patch, HC-EXP-07) are implementable on Cranelift data objects. [V]

### 4.8 Software exceptions / context switch — V9 [V], with an implementation lesson

The library-level KExcept model (D4) needs a setjmp-style switch that coexists with
Cranelift-compiled frames. Probed with hand-written AAPCS64 asm (the form
`holyc-runtime` will use):

- **Works end-to-end**: a JIT-compiled function calls "setjmp"; the native side
  "longjmp"s back **into the JIT frame**; the JIT function's prologue/epilogue correctly
  restore the *native caller's* callee-saved registers (sentinel `0x1234` in x19 survives;
  payload delivered in x0). This is exactly the KExcept observable contract. [V]
- **Lesson 1 (recorded for M4):** a Rust `core::arch::asm!` body gets a
  compiler-created stack frame (`sub sp, sp, #0x10` observed), so the SP captured inside
  the asm is off by the frame size after resume → stack corruption. The switch **must** be
  whole-function assembly (`global_asm!` / `.s`), never a Rust `asm!` block. [V]
- **Lesson 2:** on Mach-O, `global_asm!` must define the underscored symbol (`_name`) to
  match Rust `extern "C"` references. [V]
- **Lesson 3:** the native wrapper must discriminate first-pass from resumed-pass on the
  setjmp return value, or resume re-enters the longjmp call and loops forever. [V]
- Saved state per probe: x19–x28, x29/x30, SP, d8–d15 (AAPCS64 callee-saved set). The
  reference KExcept saves RBP/RSI/RDI/R10–R15/RFLAGS on x86-64; the aarch64 analogue above
  is the corresponding minimal set. [V for mechanism; S for the x86-64 register list]
- **Not verified:** x86-64 flavor of the switch (register list differs); RFLAGS restore
  semantics; interaction with the island register-save stubs (M7). [U]

### 4.9 Arithmetic carry / flag semantics — R13, V10 [S]+[V-negative]

- The **public** `cranelift-codegen` API exposes **no** carry-aware or flag-reading
  operations: no carry ops anywhere in `src/ir/` (grep-verified on 0.135.11 sources), and
  the per-arch instruction modules (`x64`, `aarch64`) are **not public** — raw
  `setc`/`adc` cannot be constructed through the stable API. [S]
- **Consequence (confirms D15 as the only route):** `Carry`/`GetRFlags`/flag-dependent
  branches must go through fusion islands — raw machine code emitted by `holyc-asm` — not
  through Cranelift IR. The docs' fusion-island design is therefore not merely preferred;
  it is the only available mechanism within the stable Cranelift API. [S]+[I]
- Standard comparison/branch lowering (`icmp`+`brif`) works and is what all non-flag
  semantics use. [V]

### 4.10 popcnt lowering — V3 [V]

- **aarch64:** lowers to a vector sequence (`fmov d2,x0; cnt v4.8b,v2.8b; addv b6,v4.8b;
  umov w0,v6.b[0]`) — not a single scalar instruction, but correct and feature-free. [V]
- **x86-64, default features (no `sse4.2`):** lowers to a ~20-instruction scalar SWAR
  sequence (shift/and/sub/imul), no libcall. With the `sse4.2` target feature it would use
  `popcnt`; the default baseline avoids the feature gate. [V]
- ZealC's `PopCount` (ZC-DIFF-06, `48 F3 48 0F B8 C0`) is semantically identical; the
  instruction-sequence difference is a `bytes`-test-class concern, not a semantic one. [S]

### 4.11 Target matrix and architecture headroom — V2-adjacent [V]

`isa::lookup` results on the pin (test-pinned so regressions fail loudly):

| Target class | Status | Notes |
|---|---|---|
| `x86_64-*-*(linux/apple)` | **supported** | ptr=64, SystemV, LE |
| `aarch64-apple-darwin` / `aarch64-unknown-linux-gnu` | **supported** | ptr=64, AppleAarch64/SystemV, LE |
| `riscv64gc-unknown-linux-gnu` | supported | ptr=64, LE |
| `s390x-unknown-linux-gnu` | supported | ptr=64, **Big-endian** |
| `i686`, `armv7`, `mips` (32-bit) | **not implemented** | "Support for this target has not been implemented yet" |
| `wasm32-unknown-unknown` | **not implemented** | — |
| `powerpc64-unknown-linux-gnu` | **not implemented** | — |

**Architecture consequence:** Cranelift 0.138.1 has **no 32-bit or BE general-purpose
support today**. The architecture's "don't preclude 32-bit/BE/other ISAs" requirement is
satisfied **at the MIR/sema level only** — the backend simply cannot target them yet.
Frame representation, pointer representation, ABI, and ISA capabilities stay
target-dependent via the capability table (`docs/01` §8.1, D10); nothing in the verified
layer bakes in 64-bit LE. If a 32-bit target ever matters, it is a backend swap decision,
not a frontend rewrite — which is the headroom the requirement asked to preserve. [V]+[I]

**Feature-gate finding [V]:** `cranelift-codegen` default features compile **host arch
only**; cross-ISA lookup returns `LookupError::SupportDisabled` unless
`features = ["all-native-arch"]` (or `x86`/`arm64`/...). The workspace manifest must set
this (or per-arch features) for M3's dual-target requirement (D14).

### 4.12 Licensing — V5 [S, local registry sources]

Full transitive license audit of the 66-crate closure (`cargo metadata`):

| Group | Crates (representative) |
|---|---|
| `Apache-2.0 WITH LLVM-exception` | all `cranelift-*` (codegen, jit, object, frontend, module, native, assembler-x64, isle, ...), `target-lexicon`, `regalloc2`, `wasmtime-internal-*` |
| `MIT OR Apache-2.0` | `libc`, `hashbrown`, `smallvec`, `bumpalo`, `gimli`, `serde`, `anyhow`, `log`, `memmap2`, ... |
| `MIT` | `libm`, `region` |
| `BSD-2-Clause OR MIT OR Apache-2.0` | `mach2` |
| `Apache-2.0 OR MIT` / `Apache-2.0 / MIT` | `object`, `indexmap`, `rustc-hash`, `equivalent`, `fnv` |
| `Zlib` / `Unlicense OR MIT` | `foldhash` / `memchr` |
| non-permissive | **none** |

- Apache-2.0-WITH-LLVM-exception code may be incorporated into the **AGPL-3.0-only**
  compiler crates (one-way compatible combination: AGPL is the more restrictive
  downstream license). The license split (D11) remains coherent: **compiler AGPL, runtime
  permissive** — and `holyc-runtime` must stay free of Cranelift dependencies to preserve
  its MIT/Apache status. [S]+[I]
- SPDX identifiers to use in manifests: Cranelift deps `Apache-2.0 WITH LLVM-exception`;
  this is a manifest *dependency* fact, not a relicensing of our crates. Formal
  compliance/counsel check remains owner item Q6. [U]

### 4.13 Governance and release cadence — V1 [D]

- cranelift-codegen: newest stable **0.138.1 (2026-12-04)**; `0.137.x` series Oct–Dec
  2026; `0.136.7`, `0.138.0`/`0.138.1` Nov–Dec 2026. Multiple stable releases per month —
  actively maintained; no stagnation trigger. [D]
- MSRV: 0.138.1 declares `rust-version = "1.97.0"` — below our 1.100 baseline. **[V]**
  (0.135.11 declared 1.95.0.)

### 4.14 CI runner availability — V7 [U, partial]

GitHub-hosted ARM runners (`ubuntu-24.04-arm` etc.) are widely available for public
repos, but CI availability cannot be verified from this host and was not configured.
**Remains an open item for the CI milestone**; if an AArch64 lane is unavailable, the
lane joins at the first milestone with a runner — recorded, not silent (docs/04 Q7). [U]

### 4.15 Keystone — V11

Already recorded and rejected in `docs/02` §7 (syntax/permissiveness/quirk grounds);
M0 verification did not revisit it. The custom `holyc-asm` requirement (D6) is
independently confirmed by §4.9 (no public Cranelift path for raw instructions). [S]

---

## 5. API knowledge for M1+ implementers (all [V] unless noted)

Stable-API facts learned the hard way; recorded so milestone work doesn't rediscover them:

- `Module::declare_function` returns `FuncId` (not a tuple); `Module::isa()` (not
  `target_isa()`); builder ends with `b.finalize(module.isa().frontend_config())`.
- `define_function` **must** run before `finalize_definitions`, or
  `get_finalized_function` panics.
- `settings::Builder::set` requires `use cranelift_codegen::settings::Configurable`.
- Inst-builder shapes: `popcnt(x)` (1 arg); `sshr/ushr/ishl_imm_s` (2 args);
  `uload8/16/32` need an extension result type; `bitcast(type, MemFlags, x)`;
  `store/load` take `MemFlagsData`; `StackSize = u32`; `types::F64`; `Linkage` lives in
  `cranelift_module`, not `ir`.
- `cranelift-jit` defaults: `use_colocated_libcalls=false`, `is_pic=false`.
- AOT config invariants discovered: **PIC on**, `log2_min_function_alignment=4`.
- Mach-O: `global_asm!` symbols need the `_` prefix; `dlsym` resolves unmangled names.

---

## 6. Discrepancies between docs and verification

| # | Doc assumption | Verification result |
|---|---|---|
| 1 | (`docs/02`) Cranelift pin era 0.135.x | Newest stable is 0.138.1; all findings re-verified on it |
| 2 | (implicit) Cranelift struct args usable for class values | `StructArgument` unsupported on aarch64, stack-passed on x64 — must never be emitted; scalarize/sret only (D5 confirmed, now forced) |
| 3 | (implicit) AOT object config unconstrained | `is_pic=false` produces unlinkable text relocations on ld64; PIC is mandatory |
| 4 | (implicit) cross-ISA codegen available | Requires `all-native-arch` (or per-arch) cargo features |
| 5 | (`docs/02` V3) popcnt "instruction available?" | Available as an IR op; lowers to vector sequence (aarch64) / SWAR (x86-64 baseline) — semantically fine, `bytes`-class concern only |
| 6 | (D15) flag builtins via fusion islands | Confirmed as the **only** route: no public carry/flag ops, no public arch instruction modules |
| 7 | (D4) library-level exception machinery | Mechanism proven with Cranelift frames; implementation must use whole-function asm for the switch |

---

## 7. Limitations of this verification

1. **Single host.** Everything executed on `aarch64-apple-darwin`. x86-64 execution went
   through **Rosetta 2**, not real x86-64 hardware or a Linux kernel. Linux `mprotect`
   W^X behavior, real x86-64 flag behavior, and Linux ld behavior are unexercised. [U]
2. **No x86-64 context-switch probe** (register list/RFLAGS restore differ from AAPCS64).
3. **No long-running/stress testing**; probes are minimal by design (M0 scope).
4. **Performance not measured** — M0 verified feasibility, not throughput.
5. **DWARF/debug info** quality from `cranelift-object` not probed (deferred feature per
   `docs/04` §3; native debug info is not a v1 requirement).
6. GitHub CI runner availability (V7) not verifiable from this host.

---

## 8. Documentation updates required (applied alongside this note)

- `docs/02-backend-evaluation.md`: V1–V11 status table → resolved/partial with pointers
  here; pin updated to 0.138.1; recommendation strengthened with M0 evidence.
- `docs/01-architecture.md` §13: add design-now constraints — PIC-on AOT config;
  never emit `StructArgument`; `preserve_frame_pointers=true` invariant; `all-native-arch`
  feature requirement; runtime EH switch as whole-function asm.
- `docs/04-roadmap.md`: M0 verification items marked with results; Q-items unaffected
  except V7 still open.

---

## 9. Proceed conditions (attached to the GO recommendation)

1. **Pin `cranelift-* = 0.138.1`** in the workspace manifest with
   `cranelift-codegen` feature `all-native-arch` (or explicit `x86`+`arm64`), and re-run
   this probe suite on any Cranelift upgrade (the tests are pinned-expectation by design).
2. **`holyc-codegen` config invariants:** `is_pic=true` (AOT),
   `preserve_frame_pointers=true`, `log2_min_function_alignment=4`; class values never
   use `StructArgument` (scalarize ≤8 B / sret >8 B).
3. **`holyc-runtime` stays Cranelift-free** (license split D11) and implements the EH
   context switch as whole-function assembly per-target.
4. **Re-verify on Linux/x86-64 hardware or VM** at the first CI milestone (closes the
   Rosetta/host limitation, §7.1) — recorded as an M0 carry-over, not a blocker.
