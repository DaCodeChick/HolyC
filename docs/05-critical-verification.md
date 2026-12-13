# 05 — Critical verification pass (architecture & roadmap vs corpus)

Date: 2026-12-12. Scope: the nine investigation areas requested for review of
`01`–`04`, checked against `../research/holyc/`, `../research/zealc/`, and the
read-only reference trees (TempleOS `c26482b`, ZealOS `15c29eb`). Method:
re-read the cited corpus sections, then re-verified every load-bearing claim
directly against the reference trees (line-level). Evidence tags as in `01`.
Both reference repos verified unmodified (`git status --short` empty).

**Outcome summary:** 3 architectural positions confirmed, 4 substantially
revised, 2 re-scoped; **2 errors found in the research corpus itself** (one
wrong citation, one wrong conformance requirement) — corrected with audit
trail; 7 conformance gaps logged for milestone ingestion. Details per area
below; the revisions are applied in `01`–`04` and `README`.

---

## Area 1 — Do out-of-line asm islands preserve observable inline-asm semantics?

**Verdict: viable, but the original island spec was incomplete. Five
corpus-driven corrections applied to `01` §7.3.**

Evidence and reasoning:

1. **The reference has a documented register contract for asm.**
   `Doc/GuideLines.DD` (**Verified**, `holyc/07` §7.5): *"When interacting with
   HolyC compiled code, preserve RBP, RSI, RDI, R10-R15 because the compiler
   uses these for reg vars. You are free to clobber RAX, RBX, RCX, RDX, R8 and
   R9."* plus `PUSH_C_REGS`/`POP_C_REGS` asm macros (`AsmInit.HC`, §10.16) and
   the masks `REGG_CLOBBERED 0x013F` / `REGG_LOCAL_VARS 0xCCC0` /
   `REGG_LOCAL_NON_PTR_VARS 0x3000` (`Kernel/KernelA.HH`:1801–1805). The
   island stub's save-all-GP+rflags policy is therefore *stronger* than the
   reference contract: compliant code behaves identically; contract-violating
   code (which corrupts reg vars in the reference) is instead protected —
   a leniency divergence, documented, not a fidelity loss for well-formed
   programs. **[P]**
2. **Frame-pointer prologues are reference behavior, not a cost.**
   `Doc/GuideLines.DD` frame layout `PUSH RBP; MOV RBP,RSP; SUB RSP,nnnn`
   (**Verified**, `holyc/07` §7.2; args at RBP+16+ per `PrsStmt.HC`:140–180).
   With FP prologues enforced everywhere, island code reaches locals/args via
   RBP exactly as inline code does, and the `Caller(i)` chain walk
   (`KExcept.HC`:92) works on the RBP chain. AArch64 analog: x29 FP chain.
   **[S]→[P]**
3. **Adjacent-block flow must be preserved by fusion.** The reference emits
   each block as `IC_ASM` *in place* in the code stream (compiled separately
   via `CmpJoin(cc,CMPF_ASM_BLK)` — `holyc/10` §10.17), so register/flag flow
   between two consecutive `asm{}` statements with no intervening statement
   survives in the reference. Discrete islands would break this. **Revision:**
   consecutive asm blocks in the same basic block fuse into one island.
   **[P]**
4. **Control-flow escapes are constrained.** `RET`(0xC3)/`IRET`(0xCF)/`RET1`
   (0xC2 imm16) inside a block return *from the function* in the reference
   (`OpCodes.DD` ~824/961–962; `holyc/10` §10.5). Under an island+stub, a RET
   would return from the stub — silently wrong. **Revision:** RET/IRET/RET1
   and jumps to labels outside the island are rejected in in-function islands
   with a compiler-original (T-class) diagnostic; `CALL` to `IMPORT`ed or
   module symbols is allowed (resolved via host/linker, C ABI). 16/32-bit
   modes (`USE16/USE32`) are constrained in in-function islands ("16-bit asm
   support is limited", `Doc/Asm.DD` **Verified**) — 64-bit only; USE16/32
   belongs to the deferred image (`.BIN`) mode. `$$` in asm yields the
   island-local position, which differs from the reference's inline
   `aotc->rip` — documented constraint (image-mode `$$`/`ORG` deferred).
   **[P]**
5. **Stack state.** Inline blocks must leave RSP balanced (subsequent ICs
   assume it); the stub enforces balance by construction. Self-contained
   push/pop sequences work; absolute-RSP assumptions are constrained
   (island RSP = stub frame). `$$`-in-expressions (HC-EXP-07) is a separate
   feature and stays required (see Area 9). XMM: the contract is silent and
   the reference gives no cross-statement XMM guarantee → stub does not save
   XMM by default (documented; opt-in later). **[P]**

**Residual trade-off:** islands are statement-granular; the reference is
byte-granular in-place. Fusion (3) recovers the common adjacent-block case;
everything else is a documented constraint. No backend alternative changes
this (see `02` §4).

## Area 2 — Is a custom assembler necessary?

**Verdict: yes — upgraded from "proposed" to "required", now with direct
evidence. The HolyC asm language is non-standard by design.**

- `Doc/Asm.DD` (**Verified**, `holyc/10` §10.1/§10.3): *"See
  ::/Compiler/OpCodes.DD for opcodes. **They're not standard.** Some invalid
  insts are not flagged and some valid insts are not implemented. 16-bit asm
  support is limited."* and the OpCodes.DD header itself: *"TempleOS uses
  nonstandard opcodes to make the assembler simpler. For opcodes which can
  have different numbers of args, I separated them out -- Like IMUL and
  IMUL2. The assembler will not report certain invalid forms. Get an Intel
  datasheet and learn which forms are valid."*
- Operand syntax is its own language: `ADD RAX,I64 FS:DISP[RSI+RDI*8]`
  (type-prefixed operands, segment overrides — `Doc/Asm.DD`), operand-form
  flags `IEF_DONT_SWITCH_MODES/DFT/NOT_IN_64_BIT/48_REX/REX_ONLY_R8_R15/
  REX_XOR_LIKE/STI_LIKE/ENDING_ZERO` (`OpCodes.DD` ~10–30), directives
  `LABEL::`/`@@LABEL:`/`DU8..64`/`DUP()`/`USE16/32/64`/`IMPORT`/`LIST`/
  `ALIGN`/`ORG`/`BINFILE`/`$$`.
- Scope is bounded and table-driven in the reference too: **325 `OPCODE`
  entries** in a 1,297-line `Compiler/OpCodes.DD` (verified by count), tables
  built in `AsmInit.HC`, two-pass resolution in `Asm.HC`.

Alternatives evaluated and rejected:

| Alternative | Why rejected |
|---|---|
| System assembler (`as`/`clang -c`) via text translation | HolyC asm text is not Intel/AT&T syntax — a custom parser is needed *anyway*; system assemblers **reject** invalid forms the reference accepts (permissiveness inversion, an observable behavior difference); no control over U3/U10 quirk encodings; external tool dependency breaks JIT self-containedness |
| Keystone (`keystone-engine` bindings) | Same syntax-mismatch and permissiveness problems; adds a C library dependency; license/maturity unverified (**[U]**); still no quirk control; directive layer custom regardless |
| `cranelift-assembler-x64` | Backend-internal encoding API, not an assembler: no text parsing, no directives, no permissiveness policy, no quirk control; surface not designed for external use (**[V]** at M7 if revisited) |

**Fidelity rule added to `01` §7.3/§9:** *permissiveness is a requirement* —
`holyc-asm` must not introduce validation errors the reference would not emit
("will not report certain invalid forms"); conformance includes accept-tests
for documented quirky forms (U3, U10) and permissive-form fixtures.

## Area 3 — What does permissive typing actually require?

**Verdict: a distinct, closed operation set — plus two fidelity traps the
original spec missed. `01` gains §5.5 (value & conversion model).**

The documented evaluation model (**Verified**, `Doc/HolyC.DD` via `holyc/11`
§11.1): *"All values are extended to 64-bit when accessed. Intermediate
calculations are done with 64-bit values."* This is **not** C's usual
arithmetic conversions. The operation set MIR needs:

| Operation | When | Evidence |
|---|---|---|
| `Trunc` (store to declared width) | assignment/store to narrow lvalue; struct/array/global members | `holyc/11` §11.1 example: `j1=i1=0x12345678` → i1 becomes 0x5678 |
| `SExt`/`ZExt` (load/extend by declared signedness) | read of narrow storage | "extended to 64-bit when accessed"; GuideLines signedness policy |
| Shift semantics | `>>` arithmetic (signed) / logical (unsigned); `<<` logical | `Compiler/CInit.HC`:289–302 (**Source-derived**) |
| `Bitcast` (reinterpret) | pointer↔integer, class↔integer, no type checking | HC-FUN-16 ("values are passed as 64-bit words"), `holyc/03` |
| Float↔int | "normal C float<->int conversion" (**Verified** `Doc/HolyC.DD`); `ToI64()`/`ToBool()`/`ToF64()` override builtins (`holyc/11` §11.2) | origin of To* helpers (library vs compiler builtin) **[U]** — verify at M2 |
| F64 only | no F32 (RT_F32 "Not implemented"/"Fictitious") | `holyc/README` note 2 |

**Trap 1 — the `i4` reg-var retention case ([U], fidelity-critical).**
`holyc/11` §11.1's documented examples are not all reproducible by one
deterministic storage model: `I32 i4=0x80000000; i4>>1` prints `0x40000000`
*only if* the value stays in a 64-bit register variable un-truncated — the
doc's own comment says "const is loaded into a 64-bit reg var" — while
`I16 i1=0x12345678` *is* truncated on read-back. The reference's reg/mem
retention decisions are opaque and optimization-dependent. **Decision [P]:**
implement the deterministic storage model (truncate on store, extend on load,
64-bit evaluation, signedness-driven shifts/comparisons); it reproduces 4 of
the 5 documented examples; the `i4` example becomes an **advisory** fixture
with the divergence explained; ground-truth candidate (W-GT).

**Trap 2 — built-in float constants are compiler-provided identifiers.**
`ICBuiltInFloatConst` (`Compiler/BackLib.HC` ~420–430, **Source-derived**):
`pi`, `log2_10`, `log2_e`, `log10_2`, `loge_2` are built-in F64 constants
(10-byte x87 consts; `OPTf_NO_BUILTIN_CONST` disables). Not in the
conformance spec (gap G6, logged). Frontend must inject them; exact bit
patterns **[U]** (x87 80-bit vs F64 rounding) — fixtures advisory.

**Register/flag builtins ([S], citation corrected).** `Carry`, `GetRBP`,
`GetRFlags` are `_intern`-bound compiler builtins:
`Kernel/KernelB.HH`:251/253/254 `public _intern IC_CARRY I64 Carry();`,
`IC_GET_RBP U8 *GetRBP();`, `IC_GET_RFLAGS I64 GetRFlags();` (ZealOS analog
`KernelB.HH`:204/…). Emission (`OptPass789A.HC`:748–765): `IC_CARRY` →
`SETC AL; AND EAX,1`; `IC_GET_RFLAGS` → `PUSHF; pop RAX`; `IC_SET_RFLAGS` →
`POPF`; `IC_GET_RBP` → `mov`. The optimizer even fuses branches on live
flags (`OptLib.HC`:260–268, 387–395: `IC_CARRY` after `IC_CALL_END` →
`IC_BR_CARRY`/`IC_BR_NOT_CARRY`). **Consequence:** the reference IC machine
models an implicit flag contract between flag-producing and flag-consuming
ops. Neither Cranelift nor LLVM IR has flags as values — this is a
cross-backend fidelity gap. **Decision [P]:** x86-64 lowers `Carry`/
`GetRFlags` via *flag-adjacent fusion islands* (MIR fuses a flag-producing
op + the flag read into one raw-code island when adjacent in the same block,
e.g. `add; setc al; and eax,1` — flags guaranteed adjacent inside the
island); non-adjacent uses get a T-class warning; AArch64: T-class diagnostic
(no flag-value model exposed). Fixtures: `Demo/Carry.HC` BigCnt/Branch
patterns, advisory. **Corpus error found & fixed:** `holyc/11` §11.3 and
`holyc/13`:150 attributed `Carry` to `Kernel/KernelA.HH` ("Verified") — the
symbol is not in KernelA.HH; the binding is `KernelB.HH`:251. Corrected with
audit note (see §Corpus corrections below). Note also: an initial grep in
this pass truncated at `head -8` briefly suggested `Carry` existed nowhere —
re-verified line-level before concluding (lesson recorded: no negative
conclusions from truncated greps).

**Variadics — conformance error found & fixed.** HC-FUN-17 claimed "HolyC has
no user-defined varargs … The `...` token appears in this context only".
Contradicted by `holyc/06` §6.4 (**Verified** `Doc/HolyC.DD`): user-defined
`I64 AddNums(...)` with built-in `argc`/`argv[]` (I64 array), and
`PrsVar.HC` `PrsDotDotDot()` :373–410. HC-FUN-17 rewritten; HC-FUN-22 added
(intern builtins); lowering decision: hidden `(argc, argv)` argument-vector
convention at the wire (platform C varargs rejected — zero named parameters,
all-I64 argv); compiler-internal, not HolyC-observable. **[P]**

**Default args — amended.** HC-FUN-03 said only "omit trailing defaulted
args"; `Doc/HolyC.DD` (**Verified**, `holyc/06` §6.3) documents
**non-trailing** defaults and **empty slots**: `U0 Test(I64 i=4,I64 j,I64
k=5)` called as `Test(,3);`. Grammar must accept empty argument slots;
caller materializes defaults (reference compiles each default as code called
via `Call()` — `PrsVar.HC`:625–645; ours: call-site const-eval/thunk).
`lastclass` default requires type-name metadata (sema keeps names).

**Class values cross the ABI boundary.** `holyc/06`:17 (**Source-derived**):
"the return type can be a class". The `01` §5.2 claim that aggregates never
reach the backend was wrong. Corrected: class values ≤ 8 bytes pass as
scalar bit-cast; > 8 bytes use the platform convention (sret/memarg).
HolyC-observable semantics unchanged; wire shape is compiler-internal.

**Paren-less calls.** `Dir;` for no-arg/default-arg-only functions
(**Verified** `Doc/HolyC.DD`, `holyc/06` §6.3, `holyc/07` §7.8) — grammar
requirement, logged as gap G2 for M1 (also exercised at top level by
`Demo/Carry.HC`).

## Area 4 — Diagnostic separation

**Verdict: the original spec mixed classes. `01` §9 now defines four
diagnostic classes with different governance:**

- **D-class (language/reference):** the 82 catalogued conditions + HC-ERR-*;
  stable IDs; per-dialect templates; conformance-tested with exact reference
  message prefixes.
- **C-class (compiler-original):** things the reference has no diagnostic for
  (ICEs, CLI/option errors, new permissive-typing edges). Never expected by
  D-class conformance tests; IDs marked `compiler-original`.
- **R-class (runtime):** exception reporting (`PutExcept`/Panic-shaped
  output via host hooks), unhandled-exception termination. Owned by
  `holyc-runtime` + host, not the compiler.
- **T-class (target/capability):** unsupported-feature diagnostics driven by
  the capability table (AArch64 `asm{}`/`interrupt`/flag builtins, USE16/32
  in islands, RET-in-island, non-adjacent `Carry` warning). Emitted only when
  the feature is actually used.

**Permissiveness rule added:** the reference silently accepts a great deal
(no type checking; asm "will not report certain invalid forms"; `%o` silently
discarded). Adding *new* warnings changes observable compiler output, so
D-class output stays exactly catalogued; C-class extras are opt-in
(`--extra-warnings`, off by default) so conformance goldens remain stable.

## Area 5 — Top-level execution without an explicit entry point

**Verdict: the original design was wrong. Fixed — `--entry` is no longer
required; top-level auto-execution is the documented default.**

Evidence (**Verified**, `Doc/Glossary.DD` via `holyc/08` §8.5): *"There is no
main() routine. Instead, stmts outside functions are automatically executed
upon loading. There is no way to unload except by killing the task."* JIT
mode: `#include`d files are "compiled function by function" and
`CmpJoin()` compiles statements into executable blocks immediately
(`Compiler/CMain.HC` ~35–150). Shipping demos use it: `Demo/Carry.HC` has
top-level paren-less calls (`BigCnt;`, `BigShift;`, `Branch;`).

**Revised design [P]:** sema collects top-level statements into a synthetic
*init block* (first-class MIR artifact). JIT: the driver executes the init
block after compilation (mirrors `CmpJoin`/`ExePrint`). AOT: the runtime
startup sequence executes it before handing control to the host (init-array
or `_start` sequence — mechanism per target). `--entry <symbol>` becomes an
*optional addition* (run an extra function after top-level, or standalone
when no top-level statements exist). Q1 in `04` §5 is resolved accordingly.

## Area 6 — Host-interop ABI vs HolyC/ZealC calling semantics

**Verdict: the C-ABI decision is confirmed and *strengthened* by newly
examined evidence, but the separation needed explicit rules (now in `01`
§8.1).**

- **Confirmation:** `_extern`/`_import` exist precisely to bind *C functions*
  to symbols (**Verified** `Doc/ScopingLinkage.DD`, `holyc/06` §6.12: "binds
  a C function to an asm label with a different name … must start with `_`
  to be recognized as asm-callable"). Host interop in the reference *is*
  C-ABI interop; the internal HolyC ABI (`holyc/07`: stack args pushed in
  reverse, RAX return, `RET1`/`argpop`/`noargpop`, reg vars, clobber masks)
  is compiler-internal and unobservable from portable source — `holyc/13`
  already classifies it as implementation-specific.
- **New explicit rules added:**
  1. Frame-pointer prologues everywhere (Area 1.2) — also makes `Caller(i)`
     (i-th return address, `KExcept.HC`:92) implementable on both targets.
  2. Variadic `...` functions: hidden `(argc, argv)` argument-vector wire
     convention (Area 3) — compiler-internal; asm/host interop with
     variadic functions is T-class constrained.
  3. Default args materialized by the caller (incl. empty slots,
     non-trailing); reference's "defaults are code called via `Call()`"
     (`PrsVar.HC`:625–645) has no observable counterpart.
  4. Class values: ≤ 8 B scalar, > 8 B platform sret/memarg (Area 3).
  5. Paren-less calls (`Dir;`) are grammar, not ABI.
  6. `&name` function addresses = C function pointers (HC-FUN-18 form
     `Type (*fp)(args)` already in conformance).
  7. Asm sees the compiler ABI (= C ABI): `CALL sym` inside islands follows
     the same rules as compiled calls — internally consistent; divergence
     from the reference's internal ABI is documented (prebuilt TOSB/ZXE
     module interop stays deferred).
  8. `interrupt`/`haserrcode` (IRET-based, `OptPass789A.HC` ~380–420) and
     flag builtins are x86 attribute-level → T-class on AArch64.

## Area 7 — First-class x86-64 + AArch64 from the earliest milestones

**Verdict: roadmap revised — both targets are first-class from M3 (first
codegen), not M5.**

Reasoning: with Cranelift, lowering is target-neutral by construction; the
x86-only surface is exactly the capability table (asm islands, `LOCK`
prefixes, `interrupt`, flag builtins, `popcnt` instruction selection).
Deferring AArch64 to M5 invited x86-centric assumptions in MIR/codegen that
would be paid for later. `Demo`-level evidence that semantics are
architecture-neutral: the core conformance suite (T1–T23 minus ⚠ items)
contains nothing x86-specific; `holyc/13` documents the LP64-LE assumptions
that AArch64 satisfies. **Revision:** M3 runs the JIT suite on both targets
(runner availability per Q7; if unavailable at M3, the AArch64 lane joins at
the first milestone with a runner and the deferral is recorded, not silent);
M5 is re-scoped to "AOT + cross-target parity hardening". FP prologues on
both targets (x29 chain) support `Caller()` and islands uniformly.

## Area 8 — Semantic fidelity of software exception frames

**Verdict: substantially redesigned — and *more* faithful. The exception
mechanism is library-level in the reference; the compiler's job is small.**

What the corpus actually documents (`holyc/09`, line-level re-verified):

- `throw` is an ordinary **HolyC function with default args**
  (`U0 throw(I64 ch=0,Bool no_log=FALSE)` — `Kernel/KExcept.HC`:85–110), not
  a compiler construct: it sets `Fs->except_ch`, captures `Caller(i+1)` for
  `i<TASK_EXCEPT_CALLERS`(=8), saves `Fs->except_rbp`, logs via `AdamLog`,
  then walks the handler queue (`Fs->next_except`) calling `TestExcept`/
  `TakeExcept`, and on no handler: `PutExcept(FALSE); Panic("Unhandled
  Exception")`.
- The **compiler** only wraps `try {A} catch {B}`: emits
  `SysTry(catch_start, untry_start)` before A and `SysUntry()` after
  (handler-block addresses as code labels; `PrsTryBlk()` :830–880), forces
  locals to `noreg` (HC-STM-13), and places the catch/untry blocks.
- `SysTry` (`KExcept.HC`:60–80) allocates a `CExcept` frame
  {hndlr_catch, hndlr_untry, rsp, rbp, rflags, saved regs} and `QueIns`es it
  at the head of `Fs->last_except` (→ **innermost-first** handler search);
  `TestExcept` restores RBP, RSI, RDI, R10–R15, RFLAGS and jumps to
  `hndlr_catch`; `TakeExcept` restores RSP and jumps to `hndlr_untry`.
- Catch-block observables: `Fs->except_ch` (payload), `Fs->except_callers[]`,
  `Fs->catch_except=TRUE` terminates the search, `PutExcept` usable as a
  handler (`KExcept.HC`:140–160; `Demo/Exceptions.HC`).

**Revised design [P]:** MIR keeps only try/catch label structure +
`SysTry`/`SysUntry` calls + local-spill marking (the heavy
"exception-frame nodes" of the original `01` §5.4 are deleted).
`holyc-runtime` (permissive, `no_std`) implements the KExcept semantics:
per-host-thread task state (except_ch, except_callers[8], catch_except,
handler queue), target context switch (setjmp-style; restore-set per
capability table — the documented x86 set RBP/RSI/RDI/R10–R15/RFLAGS maps
to the platform's callee-saved set + FP chain on AArch64), FP-chain `Caller`
walk, host hooks for logging/panic. `Fs->`-style direct state references are
Layer 2 (host) concerns. Fidelity is high because the semantics live in
portable runtime code transcribed from documented behavior, testable
independently of any backend. Residual **[U]**: exact `Caller(i)` semantics
("return address or function address" — `holyc/09` §9.1.4) at chain edges;
nested-throw-during-handling interleavings (advisory fixtures); AdamLog/
Panic host-hook shapes.

## Area 9 — Do deferred features constrain the architecture now?

**Verdict: yes — seven design-now constraints added to `01` §13.**

| Deferred feature | Constraint that must hold now |
|---|---|
| `#exe {}` execution | lexer file/stream stack must be programmatically injectable (StreamPrint-shaped service writes into the compile stream); `#exe` parse path exists from M1 |
| TOSB/ZXE module formats | symbol/extern model first-class from M2 (names, linkage classes, external refs) — the JIT resolver hook and AOT relocations consume it; module format is then a serializer over the same model |
| `.BIN` image generation (ORG/BINFILE/patch table) | `holyc-asm` API separates *island codegen* from *image-mode output* (ORIGIN base, raw data sinks, patch records) from M7; encoder reused, placement policy differs |
| Kernel-API shims (run existing HolyC programs) | runtime host-hook ABI (symbol resolve, task-state accessors, log/panic) frozen early and versioned; runtime stays `no_std` |
| Debug info | MIR nodes carry spans from M3 (cheap now, impossible to retrofit) |
| Reflection extras (`ClassRep`/`DocForm` layer) | sema retains type names + member metadata (also required *now* by `lastclass` default args — not actually deferrable) |
| — | `$$` in expressions (HC-EXP-07) is **not** deferrable: it is a conformance requirement; codegen must support position-patch points (V item for Cranelift patching; T-class constrained diagnostic only if verification fails) |

---

## Corpus corrections applied by this pass (audit trail)

Reference-tree errors found in `../research/holyc/` (corrected in place with
notes; policy: record, don't silently edit):

1. **`11-semantics-edge-cases.md` §11.3** — "`Carry` … **Verified**
   (`Kernel/KernelA.HH`)" → wrong citation; `Carry` is not in KernelA.HH.
   Corrected to `Kernel/KernelB.HH`:251 `public _intern IC_CARRY I64
   Carry();` + emission `OptPass789A.HC`:752–755 (`SETC AL; AND EAX,1`) +
   optimizer flag fusion `OptLib.HC`:260–268/387–395; ZealOS analog
   `KernelB.HH`:204. Semantics claim ("returns the CPU carry flag") stands.
2. **`13-architecture-portability.md`:150** — same attribution corrected.
3. **`15-examples.md` §15.2** — Carry example annotated with the corrected
   origin and the flag-adjacency caveat.
4. **`conformance/05-functions.md` HC-FUN-17** — wrong ("no user-defined
   varargs"): rewritten per `Doc/HolyC.DD`/`holyc/06` §6.4 (user-defined
   `...` + `argc`/`argv` builtins); **HC-FUN-22** added (intern-bound
   register/flag builtins); **HC-FUN-03** amended (non-trailing defaults,
   empty slots `Test(,3)`, paren-less calls).
5. **`conformance/04-statements.md` HC-STM-22** added (top-level statements
   auto-execute upon load/compile — `Doc/Glossary.DD` via `holyc/08` §8.5).
6. **`AUDIT.md` §7** appended recording this pass.

**Conformance gaps logged (ingest at the named milestone, with fixtures):**
G1 top-level-execution test T24 (M3; requirement HC-STM-22 added now),
G2 paren-less calls (M1 grammar; requirement text folded into HC-FUN-03
amendment), G6 built-in float constants (M2), G8 asm permissiveness +
non-standard opcode language (M7), variadic execution test (M3),
`Caller()`/exception interleaving advisories (M4), `$$`-in-expression
patch-point verification (M3, V item).

## What was confirmed unchanged

- Cranelift recommendation (Area 1/2 analysis strengthens the island design;
  the flag-builtins and `$$` gaps are **not** LLVM-solvable — LLVM IR has no
  flag values either — so they are not fallback triggers).
- D1 (single parameterized frontend), D9/D10 layering direction, D11
  licensing, crate boundaries (six crates unchanged).
- The switch/exception-statement diagnostic corpus corrected in the previous
  audit pass (HC-STM-05/05a, T8/T9/T10/T23) — re-checked, consistent.

## Revised open questions (in `04` §5)

Q1 resolved (top-level default; `--entry` optional). New: Q9 (accept
island constraints: RET/jmp-out/USE16-32/`$$`-in-asm diagnostics — proposed
yes), Q10 (Carry/flag-builtins best-effort+fusion on x86-64, T-class
diagnostic on AArch64 — proposed yes), Q11 (XMM not saved by island stubs —
proposed yes), Q12 (i4-style reg-retention fixtures advisory pending W-GT —
proposed yes).
