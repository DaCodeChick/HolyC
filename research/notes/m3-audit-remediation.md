# M3 Audit Remediation Record

Audit target: commit `48960b83cd39efe8f1efc8cbb1e8e6c44ed99f82` ("Classify
duplicate members as language errors"), audited independently against
`/tmp/haudit/FINDINGS.md` (verdict FAIL despite 378 passing tests — the
suite did not cover the execution semantics that failed).

This record documents, for every finding: the **disposition**, **root
cause**, **fix**, **regression coverage**, **verification**, and remaining
**limitations**. All changes were committed as `0599b3a` (the
closure-round corrections follow in `m3-closure-remediation.md`).
Scratch work-tracking lived in `research/notes/m3-audit-ledger.md` (kept as
a working record).

The audit's probes (~60 `.hc` programs) were re-run after remediation in
**debug and release**, on the native aarch64 host and under **Rosetta 2**
for x86-64 **via Rosetta 2** (not native x86-64 hardware — the
`arch -x86_64` lane exercises the x86-64 codegen/JIT under translation).
Every probe now behaves as recorded below.

## 0. Owner decisions recorded (not invented here)

- **Single inheritance preserved** (HC-D015): both references hard-reject a
  second base; no MI path exists or is proposed; recorded in `docs/01`
  §8.1 rule 5.
- **Self-hosting is future work only**: no milestone deliverable depends on
  it; recorded in `docs/01` §8.1 rule 7 and `docs/04` M3.
- **HolyC variadic ≠ C ABI** (owner ruling): a genuine C variadic call is
  rejected with a classified diagnostic (HC-C013) — never passed the hidden
  argc/argv pair a C callee does not understand. The embedder host services
  (`Print`/`PutChars`) keep the documented internal convention. Recorded in
  `docs/01` §8.1 rule 2.
- The reference repos (`TempleOS`, `ZealOS`) and `research/` corpora stayed
  **read-only and unchanged** (verified: `git status` clean in the reference
  repo; only `research/notes/*` touched here). Reference citations live in
  `research/` and notes, never in production code.

## 1. Findings

### F-01 (High) — `^^` semantics inverted vs reference

- **Root cause**: the runtime lane computed the XNOR of the truth bits
  (`1 ^ (lt ^ rt)`, then `== 0`); the reference runtime (`BackB.HC`
  `ICXorXor`) XORs the `!= 0` bits. The reference's own fold lane
  (`OptPass012.HC:707`, raw bitwise) is internally inconsistent with its
  runtime — divergence documented; we follow the coherent logical XOR of
  the runtime lane.
- **Fix**: runtime `InstrKind::IntBin { Xor }` on the two truth bits, both
  const lanes (`sema/constfold.rs`, `mir/const_eval.rs`) fold
  `(a != 0) ^ (b != 0)`.
- **Regression**: `exec_jit::xor_xor_is_logical` (probe values).
- **Limitation**: none known; the reference fold-lane divergence is
  documented, not replicated.

### F-02 (High) — user variadic functions broken; compiler panics

- **Root cause**: `argc_pos` derived as `param_count - 2` **before** the
  hidden pair was pushed (underflow panic in debug); the caller pushed
  named + extras + pair onto the wire while the callee signature had
  named + pair (verifier/codegen mismatch); extras had no wire room.
- **Fix — the uniform variadic wire convention** (settled against the
  reference `AddNums(1,2,3)` → 6, `holyc/06` §6.4): the **declared**
  parameters ride their wire positions; every supplied argument — named
  positions and extras alike — rides the hidden argv vector; `argc` counts
  all supplied arguments. Extras never ride the wire. Callee wire =
  `[sret?] + named + (argc, argv)`; `variadic_positions` captured before
  the pair push.
- **Regression**: `exec_jit::variadic_convention` (Sum/AddNums/F), the
  probe battery (`var_direct` s=7, `var_zero` s=3, `var_argc` n=3).
- **Verification**: debug + release, both targets; the strengthened MIR
  verifier (`check_calls`) now *enforces* the convention structurally —
  a mismatched wire is a controlled `VerifyError`, not silent misexecution.

### F-03 (High) — indirect call returning >8-byte class: host corruption

- **Root cause**: the indirect path never materialized sret; the callee
  wrote through a garbage register (audit observed a SIGBUS inside the
  compiler process).
- **Fix**: the indirect ABI derives from the call site's **resolved**
  `TypeDef::FunPtr { ret, params, variadic }`: a big-class return
  materializes a caller-frame sret buffer (the call's result value *is*
  the buffer address); big-class parameters pass pointers to the caller's
  copies; a callee type that is not a plain (stars = 0) function pointer
  has no derivable ABI — controlled **HC-C015** diagnostic, never a guessed
  wire.
- **Regression**: `exec_jit::indirect_big`-shaped coverage
  (`indirect_big` probe: a=1 b=2), `lower.rs::indirect_call_without_signature_is_rejected`.

### F-04 (Medium-High) — indirect call to variadic callee: no hidden pair

- **Root cause**: `eval_indirect` never materialized `(argc, argv)`.
- **Fix**: the indirect variadic call materializes the same uniform wire
  (declared positions per the FunPtr signature, then the pair, bounded).
  `fp=Print; fp("hi %d\n",42)` and `fp=Sum; fp(7,1,2,3)` both execute
  correctly under one convention.
- **Regression**: `exec_jit::indirect_variadic_host_shape`; probes
  `indirect_var` s=7, `indirect_print` (U8\* shape) "hi 42".

### F-05 (High) — extern function name in value position → constant 0

- **Root cause**: bodyless targets mapped to `Const(0)`; a null indirect
  call crashed the compiler.
- **Fix**: `Module.extern_fns` (name, wire params, ret, variadic, span) is
  the single source of truth, populated from bodyless sema declarations;
  `InstrKind::FuncAddr { target: CallTarget }` — Local resolves through
  declared identities, Extern through the declared import identity. The
  codegen declares every extern from the table (call sites reuse by name);
  the JIT resolves `ModuleRelocTarget::User` via the symbol table with the
  dlsym fallback — `extern I64i abs(I64i); fp=abs; fp(-5)` → 5. An address
  of an undeclared extern is a controlled codegen error, never a fabricated
  null.
- **Regression**: `exec_jit::extern_function_address`; probe `externfp`.

### F-06 (CRITICAL) — switch bodies silently dropped (release) / panic (debug)

- **Root cause**: `lower_switch` deep-cloned the case statement trees; the
  semantic table is keyed by AST identity, so every cloned node missed its
  resolution (debug: assert panic; release: silent `Const(0)`).
- **Fix**: case bodies lower **by reference** through the shared
  `lower_stmt_seq` helper — the one-analyzer rule is now structural: MIR
  lowering never clones statement trees. The sealed-block discipline is
  shared with `lower_block` (see O-1).
- **Regression**: `exec_jit::switch_with_default`,
  `switch_no_match_resumes_after`, `switch_case_local_declaration` (a
  case-body local declaration keeps its identity), probes `sw`/`sw2`.

### F-07 (High) — no-match switch without default traps (SIGILL)

- **Root cause**: the `switch` terminator had no resume edge; codegen hit
  an `unreachable_trap`.
- **Fix**: `Term::Switch { next: BlockId }` — the resume block; codegen
  jumps there when no case matches and no default exists (the reference
  prefills the dispatch table's default leg, `jmp_table`).
- **Regression**: `exec_jit::switch_no_match_resumes_after`; probes
  `nomatch2`, T07 conformance.

### F-08 (High) — scalar-array global initializers written at 8 bytes/element

- **Root cause**: `fill_data` serialized every scalar at the full word.
- **Fix**: serialization at the element's **declared** width with LE
  truncation (`init_width`/`trunc_le`); loads extend back (the
  truncate-on-store rule, now applied to static data).
- **Regression**: `exec_jit::narrow_global_initializers`; probe `words`.

### F-09 (Medium) — extern variadic calls do not follow the C ABI

- **Disposition (owner ruling)**: the HolyC variadic convention is **not**
  the C ABI and is never passed as one. A user-declared variadic extern
  call is rejected with **HC-C013** (Compiler/Error) at the call span; the
  embedder host services (`Print`/`PutChars`) keep the documented internal
  convention under the uniform wire (F-02). Recorded in `docs/01` §8.1.
- **Regression**: `exec_jit::variadic_extern_call_rejected`,
  `lower.rs::variadic_extern_call_is_rejected`.

### F-10 (High) — mixed int/F64 arithmetic and comparison broken

- **Root cause**: no conversion lane for mixed operands.
- **Fix**: a `to_f64`-style coercion (now `as_f64`) converts each integer
  operand by its **own** declared signedness (STof/UTof; constants fold);
  applied to float arithmetic, comparisons, and compound assignment.
- **Regression**: `exec_jit::mixed_numeric_operands`; probes `mix1`–`mix3`.

### F-11 (Low) — verifier domain checks skip constants

- **Root cause**: lane checks ignored `Value::Const` operands; malformed
  MIR could reach Cranelift.
- **Fix**: the verifier models operand lanes (`MirLane { Word, Float, Ptr }`);
  constants carry lanes; Cmp/Load/Store/MemCpy/PtrDiff checked per domain;
  plus `check_calls` (wire arity + per-argument types against the callee's
  signature, sret-aware), storage-slot bounds, and return-value type checks
  (word-typed values legitimate for small-class returns — the documented
  value model). Falling off a value-returning function stays legal
  (HC-FUN-21: undefined value, no diagnostic).
- **Verification**: the verifier caught two real mismatches during this
  remediation (the variadic wire and the small-class return) — enforcement
  demonstrated, not asserted.

### F-12 (observation) — exec conformance lane runs the JIT in-process

- **Disposition**: accepted for the green fixtures (no crash-class tests
  exist — the crashing probes of the audit are all fixed and now run
  cleanly in-process). The lane's in-process design is recorded; a
  subprocess mode belongs with the M8 hardening lane if crash-expecting
  fixtures are ever added. No faked coverage: the regression suite runs the
  same in-process pipeline the CLI uses.

### F-13/F-14/F-15/F-16 (High) — the pointer-representation rule

- **Root cause**: three inconsistent representations (pointer variables
  loaded as bare i64; arrays not decaying; big-class arguments passing the
  object address with callee-side mutation leaking to the caller).
- **Fix — one rule, applied uniformly**: a **pointer-typed** variable's
  value form is the loaded pointer value (registers stay in the pointer
  domain; `word_ty(Ptr)` → `MirType::Ptr`); an **array-typed** variable's
  value form is its storage address (decay) in every consumer (variable
  evaluation, member/index bases, initializers, assignment);
  `base_addr`: a pointer-typed base contributes its pointer value, an
  array/object base its address. Big-class **arguments** pass a pointer to
  the **caller's copy** (`wire_ty` + `copy_to_caller_frame`) — true value
  semantics (architecture §8.1 rule 4): the callee's writes never reach the
  caller's object. Array operands also join pointer arithmetic and
  difference with their element stride (found during remediation:
  `p - array_var` misrouted to scalar pointer arithmetic).
- **Regression**: `exec_jit::pointer_forms`, `big_class_argument_is_value`,
  `nested_big_class_return_argument`; probes `ptr1`–`ptr7`, `cls*`.

### F-17 (High) — >127-argument variadic call overflows the argv frame slot

- **Root cause**: the fixed 127-word `$argv` local had no bound check —
  unbounded generated-code memory write from source input.
- **Fix**: the supplied count is bounded at `VARIADIC_ARGV_DIM` (127);
  overflow is the controlled **HC-C014** diagnostic at the call span, in
  debug **and** release.
- **Regression**: `exec_jit::variadic_argument_overflow_rejected` (200
  args → HC-C014, exit 1), `lower.rs::variadic_argument_overflow_is_rejected`;
  probe `varargs`.
- **Limitation**: the bound is an implementation limit (the reference's
  127 is itself arbitrary); documented as such.

### F-18 (Medium) — `lastclass` diverges from the reference

- **Root cause**: the default materialized the *declared* previous
  parameter's class name ("" for non-class types).
- **Fix**: `lastclass` materializes the previous **call-site argument's**
  base type name (stars peeled; builtin or class name), per
  `PrsExp.HC:458`; the declared-previous-parameter type is the fallback
  when the slot is empty.
- **Regression**: `exec_jit::lastclass_default`; probe `lastclass`
  (`ClassRep2(&d,"arg")` → `name=U8`).

### F-19 (Medium) — const-eval vs runtime shift divergence

- **Root cause**: shift counts ≥ 64 were `Erroneous` at constant positions
  while the runtime masks mod 64.
- **Fix**: both const lanes fold with the machine mask (`count & 63`);
  runtime unchanged. `I64i arr[1<<64];` now sizes 8 (one word) exactly as
  the machine would shift.
- **Regression**: `exec_jit::masked_shift_counts`; probes `sh64const`,
  `xorconst`, `sem2`.

### F-20 (Medium) — out-of-range float→int conversion traps (SIGILL)

- **Root cause**: bare `fcvt_to_sint` traps on out-of-range/NaN (x86
  semantics differ per ISA; the reference does not fault).
- **Fix**: emulate x86 `cvttsd2si` on **both** ISAs: in-range → native
  convert; out-of-range/NaN → `INT64_MIN` (the indefinite result) via a
  branch + one-argument phi merge. Never a trap.
- **Regression**: `exec_jit::float_to_int_indefinite`; probes `f2i`–`f2i3`
  (`1e30` → INT64_MIN; `-2.7` → -2).

### F-21 (High) — paren-less calls silently dropped

- **Root cause**: a bare fun ident in statement position lowered to a
  discarded function-address value.
- **Fix (statement position)**: sema `stmt()` recognizes a bare `Fun`
  ident and routes it through the full call machinery (defaults, arity);
  the call resolution is recorded on the ident's own semantic entry via
  the identity table; lowering honors `s.call` before the address form.
  `G;` calls `G`.
- **Scope note**: a fun ident in an *argument* position is an ordinary
  function **value** (its address) — consistent with the reference; not the
  paren-less call.
- **Regression**: `exec_jit::parenless_statement_call`,
  `default_arguments` (`Add3;` = 15, `Add3(,5)` = 15, `Add3(1)` = 12);
  probe `paren2` (cnt=1).

### F-22 (Medium) — PutChars does not expand multi-character constants

- **Root cause**: the host shim pushed only each word's low byte.
- **Fix**: each argument word's LE byte sequence is emitted, stopping when
  the remaining word is zero (reference `KeyDev.HC`: `while (ch) {
  PutKey(ch & 255); ch >>= 8; }`). `'ABC'` prints `ABC`.
- **Regression**: `exec_jit::putchars_expands_words`; probes `pc2`/`pc3`.
- **Note**: `PutChars("str")` (a pointer argument) expands the pointer
  word's bytes — the same shape the reference produces for a pointer
  passed to `PutChars(U64)`; recorded, not a defect.

### O-1 (observation) — dead-code VarDecl emits after the block terminator

- **Root cause**: sealed-block declarations kept emitting initializer
  instructions into terminated blocks (builder-contract violation).
- **Fix**: the declaration FIFO discipline is sealed-block safe: a
  declaration in a sealed block pops its FIFO entry (storage identity is
  preserved for the verifier) and emits nothing; lowering-by-reference
  (F-06) shares the same helper, so the discipline is uniform.
- **Regression**: `exec_jit::switch_case_local_declaration`; probe
  `deadcode` (compiled, ran, exit 0).

### F-12-adjacent quality review (task §7; the audit's Rust-quality pass)

- **Statement-tree clones**: none remain in the lowering (the F-06 clone
  was the only AST clone; the init-function path clones `Vec<&Stmt>`
  references — identity preserved).
- **Panics**: every remaining `expect`/`unreachable!` in production paths
  is a documented internal invariant (builder register allocation,
  `has_body` gating, caller-handled `Equ` dispatch); the audit's
  identity-unconstructability argument (no public constructors for
  `VRegId`/`BlockId`/`FuncId`/`TyId`/`StructId`) still holds — malformed
  MIR is unrepresentable through the public surface.
- **Unchecked indexing**: the remediation's own latent panics (an
  out-of-bounds `arg_tys[j-1]` in the default materialization, a
  two-argument jump into a one-parameter phi) were found by tests and
  fixed; no source-reachable unchecked index remains in the touched paths.
- **Recursion/depth**: the M1 parser nesting/AST-depth guarantees bound
  every downstream recursive pass (sema, const-eval, lowering) — unchanged.
- **Unsafe**: confined to the `exec.rs` host-service boundary (documented
  `# Safety` contracts, bounds-checked word reads); zero `unsafe` in
  frontend/MIR/codegen (verified by grep).
- **A regression this review caught in its own session**: the F-01 edit
  briefly collapsed the `&&`/`||` dispatch into the XOR path (logical AND
  inverted). Fixed and pinned by `logical_operators_evaluate_both` — the
  pre-remediation suite had no test observing the *value* of `&&` (only
  the side-effect counter), which is exactly the coverage gap the audit
  exposed. The new tests assert values, not just invocation.

## 2. New diagnostics (registry discipline)

| ID | Name | Class/Severity | Trigger |
|---|---|---|---|
| HC-C012 | `LoweringUnresolved` | Compiler/Error | an internal-invariant semantic miss in lowering (silent `Const(0)` fallbacks replaced; debug **and** release) |
| HC-C013 | `VariadicExternAbi` | Compiler/Error | call to a user-declared variadic extern (owner ruling) |
| HC-C014 | `VariadicArgOverflow` | Compiler/Error | supplied argument count > 127 |
| HC-C015 | `IndirectCallSignature` | Compiler/Error | indirect call whose callee type is not a plain function pointer |

Retired codes stay retired (HC-D009, HC-D016, HC-C011; Language 33/67/68
unused); no code was reused. Every registry ID has a matrix disposition
(`diag_matrix.rs` completeness test); triggers: `lower.rs` regression tests
plus the exec-lane rejection tests.

## 3. Conformance dispositions

- **T7 activated**: the deferral rationale was inaccurate (the parser
  always supported the three-dot range; execution was blocked by F-06).
  The corpus document's two-dot spelling (`1..3`) is wrong versus the
  reference (TK_ELLIPSIS required; `TK_DOT_DOT` never consumed) — the
  `research/` corpus is immutable and stays untouched; the executable
  fixture uses the corrected three-dot spelling with a deterministic
  expectation (`i` initialized; the `%d` of the float word is the bit
  pattern of 1.0). `T07.toml` is `active` and passes.
- **T5 justified deferral**: the corpus test needs the scalar sub-integer
  union view (`q.i16[2]` on an `I64i` — HC-TYP-05). In the reference,
  scalars carry an embedder-declared union class; here they are builtin
  scalars without that view — a frontend capability gap, recorded in
  `T05.toml`, not faked.
- **T23 commentary corrected**: the runtime fall-through (resume after a
  no-match switch) is implemented at M3 (F-07); the manifest comment no
  longer defers it to a later milestone.
- Exec lane now: **T1 T2 T3 T4 T6 T7 T24 pass** (7), T5 deferred, the
  unit/diag kinds skip outside `--parse-only` (9 pass there).

## 4. Documentation corrections

- `research/notes/m3-implementation.md`: the variadic wire claim
  ("pass only the pair"), the T7 rationale, and the indirect-call
  limitations are corrected inline (marked as audit corrections); the
  limitations section now separates fixed items from remaining ones.
- `docs/01-architecture.md` §8.1: the uniform variadic wire, the
  caller's-copy class argument rule, the single-inheritance owner policy,
  the paren-less call scope, and the self-hosting-future-work policy.
- `docs/04-roadmap.md` M3: the audit + remediation record, the corrected
  gate list (T7 active), and the owner-policy summary.

## 5. Verification matrix (executed; aarch64 macOS host, rustc 1.100)

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo check --workspace --all-targets --locked` | clean |
| `cargo test --workspace --locked` (debug) | **406 passed, 0 failed** (34 suites) |
| `cargo test --workspace --release --locked` | **406 passed, 0 failed** |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | 0 warnings |
| `cargo doc --workspace --no-deps` (+ `--document-private-items`) with `-D warnings` | 0 warnings |
| Conformance `conformance/holyc` exec lane | 7 pass / 0 fail (T5 deferred) |
| Conformance `conformance/holyc --parse-only` | 9 pass / 0 fail |
| Conformance `conformance/sema` | 24 pass / 0 fail |
| Conformance `conformance/selftest` | 3 pass / 0 fail |
| `scripts/check-final-newline.sh` | clean (236 files) |
| CLI (`--jit` top-level + `--entry`) | manual check, debug + release |
| Audit probe battery (~60 probes) | all behave as recorded, debug + release |
| x86-64 lane (`arch -x86_64`, **via Rosetta 2** — not native x86-64 hardware) | `cargo test --workspace --locked`: **406 passed, 0 failed**; exec lane 7/7; probe battery spot-checked |
| Reference repos / `research/` corpora | unchanged (read-only respected) |

Test count: 378 (audit baseline) → **406** (+24 exec-lane regression tests
pinned to this remediation, +4 MIR lowering rejection tests).

## 6. Remaining limitations (recorded, not silent)

1. Host `Print` implements the documented formatter subset (BELL-shaped
   `%e`/`%g`/`%n`/StrPrint behaviors await a StrPrint-compatible host —
   `docs/04` U5).
2. Non-const global initializers: controlled diagnostic + zero init.
3. Runtime arithmetic faults (integer division by zero, wild pointers)
   surface as process-level hardware traps; no trap-code mapping yet
   (M4+ robustness).
4. `VARIADIC_ARGV_DIM` = 127 bound (HC-C014) — an implementation limit.
5. JIT builds without `is_pic` (cranelift-jit 0.138 asserts PIC only on
   x86-64); the AOT lane at M5 keeps the `01` §13.8 invariant.
6. Mixed scalar−pointer subtraction (e.g. `p[3]-p`) keeps word semantics;
   the result embeds a runtime address and is therefore not deterministic
   across runs — excluded from pinned expectations. The closure round
   confirmed the reference behaves the same way: its binary-op lowering
   converts to element units only for pointer−pointer subtraction (both
   operands pointer-shaped); a scalar−pointer mixture is raw
   address-embedded arithmetic there as well. The well-defined
   pointer−pointer form (`(p+3)-p` → 3) is pinned by
   `pointer_difference_is_elementwise`.
7. T5 (scalar sub-integer union view) deferred as a frontend capability
   gap.
8. x86-64 verification ran **via Rosetta 2** (not native x86-64
   hardware); native-x86 verification remains outstanding (Q7-class
   runner gap — recorded, not claimed).

## 7. What was explicitly NOT done

- No M4 work (try/catch stays a controlled failure), no AOT, no
  self-hosting, no multiple inheritance, no new direct dependencies
  (cranelift stays pinned `=0.138.1`; `holyc-runtime` dependency-free).
- The research corpora and reference repositories were not modified.
- The remediation was committed as `0599b3a`; the closure round's
corrections land separately (`m3-closure-remediation.md`).
