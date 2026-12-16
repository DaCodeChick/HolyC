# M4 working ledger — Advanced Control Flow and Exception Handling

Baseline: `bd89103` (independently accepted M3 closure; 422 tests green in
debug/release, x86-64 via Rosetta 2, native AArch64). Scope: `docs/04-roadmap.md`
§M4. All work stays **uncommitted** for owner review.

Reference pins (read-only): TempleOS `~/Documents/GitHub/TempleOS`, ZealOS
`~/Documents/GitHub/ZealOS`. Key reference facts gathered for M4:

- `Compiler/PrsStmt.HC` `PrsSwitch` :578–790 — case items, bare-case
  auto-numbering (`k_start==I64_MIN ? 0 : ++`), range swap, jump-table
  pre-fill with `lb_dft`, `0<lo<=16 → lo=0` clamp, `0<range<=0xFFFF`,
  duplicate-case error, default-after-cases guard jump, `}`-with-open-group
  → "Missing 'end'".
- Sub-switch mechanism (`PrsSwitch` :630–660): `start:` emits
  `JMP fwd; lb_start: <porch>`; at the group's next label: `RET;
  lb_fwd: SUB_CALL lb_start` (fall-through path calls the porch once);
  each `case` inside a group emits `JMP fwd2; lb_entry: SUB_CALL <each
  open group's porch>; fwd2:` — so **dispatch into any grouped case
  calls every open group's front porch (outermost first), and fall-through
  into the group region calls only the porches opened since the previous
  item**. `IC_SUB_CALL` lowers to a real `call` (OptPass4/789A :668–673).
  Group `break` label emitted at the `end:` position (sw_sub_end :747);
  epilogue = statements after `end:`; an epilogue/last-group `break`
  targets the switch-level label.
- `Demo/SubSwitch.HC`, `Demo/NullCase.HC` — observable anchors.
- `Compiler/PrsStmt.HC` `PrsTryBlk` :842–906 — `SysTry(catch_start,
  untry_start)` before the try body; `lb_untry: SysUntry(); JMP lb_done`;
  `lb_catch: <catch body>; RET` — **a caught exception terminates the
  enclosing function** (catch ends in RET); `CCF_NO_REG_OPT` for the
  function (HC-STM-13). `return` inside try calls `SysUntry` per open
  try (try_cnt rule, §5.9 of `research/holyc/05-statements.md`).
- `Kernel/KExcept.HC` — `throw(ch=0,no_log=FALSE)`: sets `Fs->except_ch`,
  captures `except_callers[i]=Caller(i+1)` for `i<8`, `catch_except=FALSE`,
  walks the handler queue innermost-first (`TestExcept` restores
  RBP/RSI/RDI/R10–R15/RFLAGS → `hndlr_catch`; `TakeExcept` restores RSP →
  `hndlr_untry`); unhandled → `Panic("Unhandled Exception")`. `SysTry`
  heap-frames {catch,untry,rsp,rbp,rflags,regs}, `QueIns` head = innermost.
- `Kernel/KDbg.HC` `Caller(num)`: walks the RBP chain `num` times from the
  Caller function's own frame with corruption guards, returns `[fp+8]`
  (return address) or NULL.
- `Compiler/PrsExp.HC`/`ParseExp.ZC` `PrsAddOp` — **byte-identical in both
  trees**: ADD scales a scalar operand when the result class is a pointer;
  SUB scales the scalar or divides (ptr−ptr) gated on the *result* class;
  integer-result subtraction is raw.
- M0 evidence: §4.8 V9 setjmp-style switch works end-to-end on AArch64
  (whole-function assembly mandatory; Mach-O underscored symbols; resume
  discriminates via return value; save x19–x28/x29/x30/SP/d8–d15); x86-64
  flavor unprobed → M4 probes it. V8 `preserve_frame_pointers=true` is a
  codegen invariant.

## Phase A — switch completeness (HC-STM-05…11, 05a)

- [x] A1. Reference analysis of `start:`/`end:` mechanism (above).
- [x] A2. Lower `NullCase` auto-numbering (shared rule with sema; HC-STM-06).
- [x] A3. Sub-switch desugaring: porch call model via reserved stub blocks
      (dispatch = all open porches; fall-through = porches opened since the
      previous item), group break → `end:` block, epilogue chaining, nested
      groups, porch re-walk with decl-fifo splice (no AST cloning).
- [x] A4. Regressions: SubSwitch-shaped original program; bare vs grouped
      epilogue; nested groups; porch-with-decls; group break from default;
      fall-through into group; no-match-without-default (T23 behavior).

## Phase B — `holyc-runtime` exception machinery (HC-STM-12…15, F22)

**Status: COMPLETE (native AArch64; 7/7 runtime tests green; clippy -D
warnings clean; rustdoc clean incl. private items).** Design decisions
recorded here and to be mirrored in `m4-implementation.md`:

- **Frameless-capture discipline (hard rule)**: the capture assembly
  (`hc_ctx_capture`, `hc_try_begin`) records the link register / return
  address *at entry*, before establishing any frame, so a resume lands
  on the *caller's* continuation. No Rust wrapper may sit between the
  continuing frame and the capture entry on a resumed path — a wrapper
  frame is stale by resume time (empirically confirmed during B2: a
  `try_begin` wrapper produced a silent wrong-marker resume; the raw
  symbol fixed it). Hosts/tests declare the raw `extern "C"` symbol.
- `hc_try_begin` (asm) captures, then calls the Rust core
  `hc_install_core` on the first pass only; the resumed pass never
  re-enters it. Mach-O asm references to Rust cores carry the leading
  underscore.
- **Register set** (deliberate divergence from the reference's
  RSI/RDI/R10–R15/RFLAGS saves): only the ABI callee-saved set —
  AArch64 x19–x28/x29/x30/SP/d8–d15; x86-64 rbx/rbp/r12–r15/SP/retaddr —
  because caller-saved registers are not guaranteed across the Cranelift
  call the resume returns into.
- `hc_throw` establishes an anchor frame and hands `(ch, anchor)` to
  `hc_throw_core`, which never returns (resume or unhandled path); the
  trailing `brk`/`ud2` is a defensive trap only. x86-64 resume: restore
  callee-saved regs, `mov rsi→rax`, restore rsp, `ret` (pops the saved
  return address; marker rides in rax).
- Unhandled throw → host hook + session-root resume (never a Rust
  panic); `session_reset` clears handlers/payload/root for isolated
  JIT sessions and threads.

Tests (`crates/holyc-runtime/tests/except.rs`, backend-independent, all
pass on native AArch64): capture/resume primitive round trip;
throw-selects-own-handler + payload visible + handler popped; nested
regions innermost-first; unhandled → hook + root resume; session reset;
thread isolation; symbol resolution.

- [x] B1. Per-host-thread task state (fixed slot table keyed by
      `pthread_self`, spinlock, no allocator; non-unix single-slot fallback).
- [x] B2. Whole-function-assembly context capture/resume per target
      (AArch64 + x86-64; Mach-O underscore handling; no Rust `asm!` bodies).
- [x] B3. Handler stack: push on capture, unconditional innermost pop on
      untry, throw pops target+above and resumes with marker; root boundary.
- [x] B4. `throw` anchor-frame caller capture (≤8, reference arithmetic),
      `Caller(i)` FP-chain walk with guards, `ExceptCh()` accessor.
- [x] B5. Unhandled → host log hook + root resume (controlled, never a Rust
      panic); session begin/reset (no leakage across sessions/threads).
- [x] B6. Backend-independent runtime unit tests (state machine + real
      capture/resume round trip on the host architecture).

## Phase C — MIR/sema lowering of try/catch/throw

**Status: COMPLETE** (8 exception-model exec regressions green; sema/diag
gates green). Design: `hc_try_begin()` is argument-less — the capture
lives in the assembly's own stack scratch owned by the handler stack, so
no caller-side storage contract exists. `lower_try` mirrors the reference
layout: marker branch to the catch lane, `hc_untry()` on the normal-exit
block, **catch lane ends in `Return`** (a caught exception terminates the
enclosing function; a value-returning function returns the deterministic
zero word — the codegen contract demands a signature-matching return).
Exit-edge discipline: `return`/`break`/`goto`/fall-through each emit
`hc_untry()` for every protected region they leave (`untry_exit`); a
`goto` *into* a deeper protected region is rejected — new **HC-D073
`GotoIntoProtectedRegion`** (Language, Error) in sema (region analysis,
not lexical depth).

- [x] C1. Intrinsic surface: `throw(I64i)`, `Caller(I64i)`, `ExceptCh()`
      (sema-declared builtins; runtime symbols resolve in the JIT session).
- [x] C2. Lower `try{A}catch{B}` as above; no jumps into expired frames.
- [x] C3. `return` inside a protected region untries (region analysis;
      catch bodies lower at the outer depth and never untry).
- [x] C4. Regressions (exec_jit): payload + termination, normal path,
      nested regions + rethrow, return/goto out of try, break inside try
      stays protected, caller chain (advisory), repeated handling,
      unhandled → controlled failure with payload. (Register/stack
      preservation is the runtime suite's B6 coverage; debug-vs-release
      parity and the both-architecture lanes run in Phase I.)

## Phase D — host wiring (exec lane)

**Status: COMPLETE (AArch64 lane).**

- [x] D1. Runtime symbols registered in the JIT session (`hc_try_begin`,
      `hc_untry`, `throw`, `Caller`, `ExceptCh`); the extern precheck
      exempts them.
- [x] D2. Session-root capture in the exec frame (raw symbol, no wrapper —
      the frameless-capture rule); an unhandled throw resumes at the root,
      the marker is detected **in the same frame**, and the run fails with
      a controlled `Err` naming payload + caller chain (never re-enters
      the entry, never a Rust panic). `session_reset` + unhandled hook per
      session; root cleared after every run.
- [x] D3. Probe harness: the exec lane runs each session in-process with
      per-test isolation (`session_reset`); audit probes live under
      `~/Documents/haudit/` (out-of-tree, read-only reference).
- [ ] D4. Both-architecture targeted exception/control-flow probes — the
      AArch64 lane is green; the x86-64-via-Rosetta lane runs in Phase I.

## Phase E — `lock{}` (HC-STM-16)

**Status: COMPLETE.**

- [x] E1. New **HC-T002 `LockCapabilityGated`** (Target, Warning): the
      LOCK-prefix class is x86-specific; this backend never emits it and
      never substitutes a general mutex — the block is diagnosed once and
      compiled with its ordinary semantics (MIR lowering; diag_matrix
      Trigger disposition; `lock_warns_and_stays_transparent` MIR shape
      test + `lock_block_runs_with_ordinary_semantics` exec test).

## Phase F — goto/labels (HC-STM-18/19)

**Status: COMPLETE — and it found two real lowering bugs (now fixed):**

1. A `label:` lowered in a *sealed* (dead-code) position was dropped, so
   the label's reserved block kept its epilogue return and forward jumps
   (`goto L; dead; L:`) landed on the epilogue instead of the label's
   body. Fixed in `lower_stmt_seq`: a label is a jump target even where
   the fall-through path is dead — its reserved block is activated.
2. The same dead-code skip applied to the `Label` statement arm; fixed
   consistently (rewalk/porch path keeps its jump-through behavior).

- [x] F1. Coverage: forward/backward jumps, function-scoped labels,
      labels in nested blocks, forward jump into a block, dead-code
      labels, duplicate/undefined labels (sema gates), jumps out of
      protected regions (C2 soundness, exec-pinned).

## Phase G — M3 backlog carry-forward

- [x] G1. F-A: **fixed a real divergence** — scalar-mixed subtraction
      (either direction) was scaled into pointer arithmetic; the reference
      (`PrsAddOp`, byte-identical in both trees) converts to element units
      **only** for pointer−pointer subtraction. Scalar-mixed subtraction
      now stays on the raw word path (addition still scales both ways).
      Address-independent shape contract pinned by
      `subtraction_conversion_shape_is_pointer_pointer_only` (holyc-mir).
- [x] G2. F-B: audited every static-initializer-conversion wording in the
      tracked docs (`docs/01` §5.2 const-eval claim, `const_eval` module
      docs, closure-ledger N-2 normalization wording) against the code —
      **no inaccurate statement found**; the documented claims match
      `array_init`'s element-class normalization. Closed as audited,
      no-action (re-openable if the owner recalls the original target).
- [x] G3. F-C: **multidimensional leading-`[]` inference implemented** —
      `I64i m[][2] = {{1,2},{3,4}};` infers 2 rows (row-major); the
      misleading "holds 0" HC-D072 disappears because the capacity now
      resolves. Record-typed aggregates (`P arr[][2]`) are a **recorded
      backlog item**: the word-level lane counts leaf constants, not
      record aggregates, so they now fail *controlled* (HC-C010 +
      zero-init) instead of silently under-initializing. Exec regression
      `multidimensional_leading_dim_infers_from_rows`.
- [x] G4. F-D: the Rosetta lane ran as
      `arch -x86_64 cargo test --workspace --release --locked --target
      x86_64-apple-darwin` (build via `--no-run`, then every test binary
      executed directly under `arch -x86_64` with a 30s ceiling each —
      `timeout` is installed at `/usr/bin/timeout`). Binaries verified
      genuinely x86-64 (`file`: "Mach-O 64-bit executable x86_64").
      **450/450 pass via Rosetta 2 (not native x86-64 hardware).** The
      x86-64 assembly executed for the first time ever and yielded five
      real fixes (see Phase I notes below).

## Phase H — conformance

**Status: COMPLETE** (exec lane 11 pass / 0 fail, parse lane 7 / 0,
sema lane 26 / 0 — including the new manifests).

- [x] H1. T8/T23 converted to **execution** manifests (output-pinned:
      auto-numbering `abddddddddjk`, no-match resume `after`); T9 stays a
      parse-lane diag; **new T10** (`sema` kind — HC-D019 at the range
      span; the range check is a semantic-lane diagnostic); **new T25**
      (advisory `Caller(i)` exec fixture).
- [x] H2. **TZ-16 / TZ-16b** ZealC differential seeds (bare-case switch
      without `end:` compiles; unclosed `start:` raises HC-D021) — both
      pass in the sema lane.
- [x] H3. HC-STM gates: sema manifests (HC-STM-04/06/07/08/19), exec_jit
      coverage (switch 05…11/05a, exceptions 12…15, lock 16, goto
      18/19), SubSwitch-shaped regression (Phase A), advisory Caller
      fixture (T25). **Fixed en route**: `hc_caller`'s chain walk
      dereferenced its loop counter as a pointer (latent segfault at
      `Caller(n)` beyond 1); regenerated for all four flavors to mirror
      the reference walk (`while (num--) rbp=*rbp` with NULL and
      non-decreasing-frame guards; `num<=0` → the entry's own return
      address; result `[fp+8]`).

## Phase I — acceptance battery + deliverable

**Status: COMPLETE.**

- [x] I1. `cargo fmt --all -- --check` clean; `cargo clippy --workspace
      --all-targets -- -D warnings` clean; `cargo doc --workspace --no-deps`
      clean **with and without** `--document-private-items`;
      `scripts/check-final-newline.sh` ok (251 text files). Debug:
      **450/450** (30 binaries, each under a 30s ceiling, 0 hangs);
      release: **450/450**. Conformance: exec lane 11/0, parse lane 7/0,
      sema lane 26/0 (+TZ seeds).
- [x] I2. Native AArch64: 450/450 (debug + release). x86-64 via Rosetta 2:
      **450/450** (release, `--locked`, genuinely-x86-64 binaries). The
      x86-64 assembly had never been assembled or executed before this
      lane; five real defects surfaced and were fixed:
      1. **Intel-syntax default**: this toolchain's assembly path defaults
         to Intel for x86-64-apple-darwin (AT&T `%rbx` operands fail to
         assemble); the x86-64 blocks are now Intel syntax with an
         explicit `.intel_syntax noprefix` directive (deterministic on
         AT&T-default toolchains too).
      2. **Reversed store direction** in the first Intel transcription
         (`mov rbx, [rsp]` loads; the capture must store).
      3. **Resume through a clobberable slot**: the continuing frame's
         own next call overwrites the saved return-address slot, so
         `ret` landed after the *resume* call. Resume now jumps through
         the saved address in a register (the x86-64 analogue of
         AArch64 `ret` jumping via the restored x30).
      4. **Post-`ret` stack point**: x86-64 `call` pushes the return
         address (AArch64 `bl` does not), so the captured stack point is
         `rsp+8` at capture; `hc_try_begin`'s scratch saves the same
         post-`ret` point in the ctx while its own epilogue steps back
         over the pushed address (`add rsp, 64; ret`).
      5. **`hc_caller` walk** dereferenced its loop counter as a pointer
         (latent segfault for `Caller(n>1)` on *both* architectures);
         regenerated to the reference walk with NULL and non-decreasing
         guards (Phase H note).
- [x] I3. `research/notes/m4-implementation.md` written; docs updated
      (01/03/04); Cranelift stays pinned `=0.138.1`; workspace boundaries
      test green (holyc-runtime stays zero-dependency, permissive);
      licensing metadata untouched; reference repos and `research/`
      corpora untouched (read-only).

## Acceptance run log (actual commands, actual outcomes)

(filled in at the end)
