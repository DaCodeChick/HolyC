# M4 Implementation Notes — Control flow & exceptions

Status: implemented, **uncommitted pending owner review**. Process record:
`m4-ledger.md` (phases A–I with dates and evidence). Acceptance: 450/450
tests green on native AArch64 (debug + release) and via Rosetta 2 on
x86-64 (`--locked`, genuinely-x86-64 binaries; **not native x86-64
hardware**). Workspace rules held throughout: `holyc-runtime` stays
`no_std`, zero-dependency, permissive; no unsafe in frontend/MIR/codegen
(unsafe confined to `holyc-runtime` and the host boundary in
`holyc/src/exec.rs`); one semantic analyzer; MIR lowering never clones the
AST; no new dependencies.

## 1. Scope delivered

1. **Switch completeness** (HC-STM-05…11, 05a): bare-`case:` auto-numbering,
   duplicate/fallthrough semantics, and the reference's `start:`/`end:`
   sub-switch porch model (PrsSwitch :578–790, :630–660) reproduced without
   AST cloning — grouped cases re-lower placeholder blocks into porch entry
   stubs via `decl_fifo` re-splice, with two stub classes per grouped case
   (dispatch: all open porches outermost-first; fall-through: porches
   opened since the previous item). Group `break` targets the innermost
   group's `end:`; the epilogue follows. `end:` is mandatory only to close
   a `start:` group. Unreachable porch blocks are compacted in
   `FnBuilder::finish` so the verifier sees a dense CFG.
2. **Library-level exception model** (HC-STM-12…15, HC-EXP-16):
   `try {A} catch {B}` lowers to a call of the runtime's `hc_try_begin`
   (the `SysTry` stand-in — argument-less; the capture lives in the
   assembly entry's own stack scratch) with a catch lane that is a
   whole-function `Return`; the reference's "a caught exception terminates
   the enclosing function" (PrsTryBlk :842–906) is reproduced exactly.
   `break`/`goto`/`return` out of a protected region emit one `hc_untry()`
   per region left (`untry_exit`); `goto` *into* a deeper protected region
   is rejected with **HC-D073 `GotoIntoProtectedRegion`** (the reference's
   `Doc/HolyC.DD:128` rule). Builtin functions `throw(I64)`,
   `ExceptCh()`, `Caller(I64)` declared at sema. A caught exception with no
   live handler surfaces at the session root as a **controlled failure**
   (the driver reports payload + caller chain), never as a host crash.
3. **Runtime machinery** (`holyc-runtime/src/except.rs`): whole-function
   assembly per target (`global_asm!`, four cfg-gated flavors:
   aarch64/x86-64 × apple/elf), per-host-thread slot table (64 slots —
   sized for test harnesses, which parallelize to core count), KExcept
   state (`except_ch`, `catch_except`, `except_callers[8]`), innermost-
   first handler queue, `hc_caller` frame walk (the reference
   `KDbg.HC` `Caller(num)` :60–72, with NULL and non-decreasing-frame
   guards), and a dependency-free liveness probe (`pthread_kill(tid, 0)` /
   `ESRCH`, hand-declared) for slot recycling.
4. **`lock{}`** (HC-STM-16, F18): x86-specific `LOCK` prefixes are a
   capability, not semantics — non-x86 targets diagnose **HC-T002
   `LockCapabilityGated`** (Target, Warning) and the body runs with
   ordinary semantics. Never silently substitutes a mutex.
5. **goto/labels** (HC-STM-18/19): two real lowering bugs fixed — a
   `label:` in dead (sealed) code was dropped so its reserved block kept
   the epilogue return; and forward jumps past dead code landed on the
   epilogue instead of the label block. Both now rejoin correctly.
6. **M3 backlog**: F-A fixed (scalar−pointer subtraction was scaled into
   pointer arithmetic; the reference scales only pointer−pointer —
   `PrsAddOp` byte-identical across trees); F-C fixed (multidimensional
   leading-`[]` inference from row count; record-typed aggregates now fail
   controlled with HC-C010 instead of silently under-initializing); F-B
   audited, no inaccuracy found, closed no-action; F-D executed (below).
7. **Conformance**: T8 (NullCase) and T23 (switch with no match) converted
   to execution manifests; T10 added (`sema` lane, HC-D019 at span 8:21);
   T25 added (advisory `Caller(i)` exec fixture — liveness only, addresses
   never pinned); TZ-16/TZ-16b ZealC differential seeds (bare-case switch
   without `end:` compiles; unclosed `start:` → HC-D021).

## 2. The context-switch mechanism (and what it cost)

The mechanism is **whole-function assembly per target** — the M0 §4.8
lesson: a context switch may not be interrupted mid-sequence by any
Rust-generated frame. Saved state is exactly the ABI callee-saved set
(AArch64: x19–x30, SP, d8–d15; x86-64: rbx, rbp, r12–r15, SP; the return
address is saved separately, not via the stack slot — see below).

Discipline rules that emerged (recorded in the ledger as hard rules):

- **Frameless capture**: the capture entries record the link register /
  return address at entry; **no Rust wrapper may sit between the
  continuing frame and the capture symbol**. Only the host-side
  `resume_host_ctx` convenience remains, clearly marked.
- **Own epilogue before continuing**: `hc_try_begin` restores its own
  control flow *after* handing the scratch pointer to the Rust core;
  resuming into it would loop forever on the clobbered link register.
- **Mach-O internal references carry the leading underscore**
  (`_hc_install_core`, `_hc_throw_core`).

### Defects found by executing the x86-64 lane (F-D / I2)

The x86-64 assembly had never been assembled or run before Phase G4. Five
real defects surfaced; all fixed and regression-tested:

1. **Intel-syntax default**: the toolchain's assembler defaults to Intel
   for x86-64-apple-darwin; the blocks are now Intel syntax with an
   explicit `.intel_syntax noprefix` (deterministic on AT&T-default
   toolchains too).
2. **Reversed store direction** in the first Intel transcription
   (`mov rbx, [rsp]` loads; capture must store).
3. **Resume through a clobberable slot**: x86-64 `call` pushes the return
   address, and the continuing frame's *next call* overwrites that slot —
   `ret` then landed after the resume call itself. Resume now jumps
   through the saved return address held in a register (the x86-64
   analogue of AArch64 `ret` jumping via the restored x30). This is the
   subtle one; it also explains why a `println!` between capture and
   resume recursed forever.
4. **Post-`ret` stack point**: because of (3), the captured stack point
   must be the *post-`ret`* value (`rsp+8` at capture; scratch + 72 in
   `hc_try_begin`), while `hc_try_begin`'s own epilogue steps back over
   the pushed address (`add rsp, 64; ret`) — two different values, one
   field, two consumers.
5. **`hc_caller` walk** dereferenced its loop counter as a pointer
   (latent segfault for `Caller(n>1)` on *both* architectures);
   regenerated to mirror the reference walk with NULL and
   non-decreasing-frame guards, `num <= 0` → own return address.

### Slot-table deadlock found by the full suite (not by any unit test)

The 18-core test machine runs 18 harness threads; the slot table was
`MAX_THREADS = 8` and its exhaustion path halted **while holding the
global spinlock** — the 9th thread wedged every other thread. Fixes:
`MAX_THREADS = 64` (slot memory is BSS — touched pages only), slot
recycling via the `pthread_kill` liveness probe, and the halt path now
unlocks before halting. General rule adopted (AGENTS.md): a halting
thread must never hold a global lock; runtime resource limits must be
sized for the *test host*, not just the compiler's own threads.

## 3. Verification actually executed

All runs bounded (30 s ceiling per test binary; `timeout` per the
AGENTS.md rule; long builds detached and polled).

- `cargo fmt --all -- --check` — clean.
- `cargo clippy --workspace --all-targets -- -D warnings` — 0.
- `cargo doc --workspace --no-deps` — clean, with and without
  `--document-private-items`.
- `scripts/check-final-newline.sh` — ok (251 text files).
- Native AArch64: **450/450** debug and release (30 binaries, 0 hangs);
  x86-64 via Rosetta 2 (`arch -x86_64 … --target x86_64-apple-darwin
  --locked`, `file`-verified x86-64 binaries): **450/450** release.
- Conformance lanes: exec 11/0, parse 7/0, sema 26/0 (+TZ seeds).
- Test trajectory: 422 (M3 baseline) → 450 (M4: 7 runtime + switch +
  exception + lock + goto + conformance additions).

Diagnostic registry after M4: 85 conditions (68 Language + 15 Compiler +
2 Target). Retired codes (HC-D009, HC-D016, HC-C011; Language 33/67/68)
remain unassigned.

## 4. Known limitations / carried forward

- `Caller(i)` addresses are advisory; T25 asserts liveness, not values.
- The exception mechanism is verified on two ABIs through the runtime
  test suite and the exec lane; no OS/signal integration exists (by
  design — library-level model).
- x86-64 verification is **via Rosetta 2**, not native hardware; native
  x86-64 hosts remain unverified.
- try/catch (M4), inline asm (M7), flag builtins: until implemented,
  these fail with controlled diagnostics, never faked.
- `holyc-runtime`'s ELF x86-64 flavor is generated and assembles under
  the same script, but only the apple flavors have been executed.
