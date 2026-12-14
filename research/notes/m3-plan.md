# M3 Working Plan (agent scratch — superseded by m3-implementation.md at sign-off)

Status tracking for the M3 milestone (MIR + native JIT execution). This file
is a working checklist; the final record is `research/notes/m3-implementation.md`.
Nothing is committed until owner review.

## Phase 0 — Context (mostly done)

- [x] AGENTS.md, docs/01, docs/04, docs/05, m2-implementation, m2-audit-remediation
- [x] backend-verification.md, docs/02/03, conf.rs, workspace boundaries, check.rs internals, cranelift 0.138.1 API checks
- [x] Frontend API surface: sema/mod.rs, sem.rs, check.rs (Analysis), ty.rs, symbols.rs, constfold.rs, ast.rs, dialect.rs, driver.rs, conf.rs, target.rs
- [x] research/notes/backend-verification.md (JIT/probe details, V10 $$)
- [x] docs/02, docs/03 (backend evaluation, conformance lanes)
- [x] rest of sema/check.rs (expression/statement lowering hooks: implicit calls, switch, variadics, casts)
- [x] conf.rs run_manifest + conformance/README (manifest schema for new exec lane)
- [x] research/holyc/07-calling-conventions.md, 08-compile-time-execution.md, conformance/03/04 (T7, T24, HC-STM-01..04)

## Phase 1 — M2 interface integration corrections (task §1)

- [x] Prevent public access to provisional member offsets as concrete values:
      audit `MemberInfo.offset` (pub) and any query exposing provisional
      offsets of deferred layouts; make offset state-propagating like size.
- [x] Aggregate-layout dependency completion (Phase 1: `complete_deferred_layouts`
      fixpoint in check.rs; done during M2 corrections)
- [x] sizeof_path documentation: fix doc to match actual contract.
- [x] Bodyless class declarations: verify language support; gate or document.
- [x] Forward-class regression-test comment: correct misleading comment; test
      actual dependent-layout completion.

## Phase 2 — MIR core (holyc-mir) — DONE (lower.rs/ir.rs/ty.rs/build.rs/verify.rs/render.rs + tests/lower.rs)

- [ ] Types: target-neutral `MirType` (Int{bits,signed}, F64, Ptr, Array,
      Struct/Union with published layout, Void/Never as needed); no pointer
      width hardcoding beyond documented LP64-LE assumption (recorded).
- [ ] Values: `Value` = VReg | Const; `ConstVal` reusing sema Const shape.
- [ ] Instructions with spans: binops (64-bit eval semantics), compares,
      conversions (Trunc/Sext/ZExt/Bitcast/FP<->int), Load/Store with
      truncate-on-store/extend-on-load, member addressing, indexing,
      call/indirect-call/return (+sret hidden pointer, hidden argc/argv),
      switch, branches, label/goto edges, `$$` patch-point operand.
- [ ] Function struct: params (with types), locals (declared types drive
      store/load widths), blocks, entry, spans.
- [ ] Global data section: globals with layouts, initializers (const-eval'd).
- [ ] Module struct: functions, globals, externs (from Analysis::externs).
- [ ] Verifier: typed operands, block edges, terminator uniqueness,
      lvalue/type invariants. Deterministic Display for inspection.
- [ ] HC-EXP-16a guard comment at logical-op lowering (no short-circuit).
- [ ] Operand evaluation order: left-to-right everywhere.

## Phase 3 — Const-eval engine — DONE (const_eval.rs; three-way Outcome; bounded; #assert + global-fold integration in frontend) (holyc-mir::const_eval or frontend reuse)

- [ ] Evaluate: global initializers, array dims, `$$=` offsets, switch case
      labels/ranges, sizeof/offset constants, default args, #assert.
- [ ] Reuse semantic identities (ExprSem table) and sema constfold rules
      where they apply; extend to full expression execution (function calls
      NOT executed — only compile-time expression subset; record).
- [ ] Distinguish Evaluated / Unresolved / Erroneous; cycle detection;
      bounded recursion (max steps / depth); checked arithmetic (wrap for
      ints, None for div0/shift-range per sema rules).
- [ ] Feed results back: publish layouts (Phase 1 completion machinery),
      dim states, case labels; do not expose incomplete layouts to lowering.
- [ ] HC-FUN-15 system-symbol-path dependency: document JIT/embedder
      boundary handling; record later-milestone remainder.

## Phase 4 — AST→MIR lowering — DONE (lower.rs; 8 MIR tests incl. HC-EXP-16a guard, sret/argv wiring, T001/C010 diagnostics) (holyc-mir::lower)

- [ ] Consume Analysis: expr identities, resolved idents, conversions,
      call targets, member identities, deferred obligations. NO second
      resolver.
- [ ] Statements: block, if, for, while, do/while, switch (desugar to
      branch tree + default), goto/label edges, break, return, expression
      stmts, VarDecl (locals with declared widths), top-level init block
      (synthetic function).
- [ ] Expressions: full set from AST; implicit Print/PutChars calls ( sema
      resolves target — extern symbol); casts postfix-only reinterpret;
      `$$` patch points; compound assignment; post/pre inc-dec.
- [ ] Calls: defaults materialized at call site (incl. non-trailing, empty
      slots, lastclass); variadic hidden (argc, argv) vector; indirect
      calls; intrinsic lowering hooks (ToBool/ToF64/ToI64 pure; flag family
      marked flag-dependent/opaque).
- [ ] Class values: ≤8 B scalar bit-cast; >8 B sret/memarg conventions
      documented and modeled in MIR function signatures.

## Phase 5 — Cranelift lowering (holyc-codegen) — DONE (codegen.rs; workspace acceptance green)

- [x] Per-function lowering through the generic `cranelift_module::Module`
      surface (JIT + future AOT share one path); I64-word/F64 value model
      (every integer register is `i64`; narrowness is a *storage* fact).
- [x] Comparisons (signedness-driven `icmp`/`fcmp`, boolean lane
      `uextend`ed to the word), conversions (`fcvt_to_sint/uint`,
      `fcvt_from_sint/uint`; width changes as shift/mask word ops —
      Cranelift has no scalar narrowing op), bitcasts for pointer↔int
      crossings (pointer subtraction never stays in the pointer domain).
- [x] Loads/stores: `sload8/16/32`+`uload8/16/32` (extend-on-load) and
      `istore8/16/32`+`store` (truncate-on-store) — the exact MIR rule.
- [x] Direct/indirect calls; sret leading pointer; variadic externs pass
      only `(argc, argv)` (uniform host shape); one declaration per extern
      name, conflicting shapes → `ExternSignatureMismatch`.
- [x] Globals: data declare/define (Bytes/Zero/Int/Float/Words images);
      `$$` patch cells via `write_function_addr` +
      `ModuleRelocTarget::FunctionOffset` (M0 t08/V10 mechanism).
- [x] Capability gating: every `FlagOp` → `CodegenError::FlagBuiltinUnsupported`
      (M7 fusion islands); arch whitelist X86_64|AArch64; 64-bit gate.
- [x] Config invariants at the JIT session: preserve_frame_pointers=true,
      log2_min_function_alignment=4; **is_pic dropped** (cranelift-jit
      0.138 asserts x86_64-only; JIT resolves via its symbol table —
      recorded deviation; AOT may need it).

### Cranelift 0.138.1 API facts learned (authoritative for M3)

- `Module::define_function(id, ctx)` has **no closure form**: build the
  function in a local `Context` (`ctx.func.signature` **must be set** —
  void functions pass by accident without it), then define.
- Symbol identity: `User{namespace:0,index:FuncId}` for functions,
  `User{namespace:1,index:DataId}` for data; mint `FuncRef`s/`GlobalValue`s
  inline via `func.declare_imported_user_function` +
  `func.import_function`/`create_global_value` (the
  `declare_func_in_func`/`declare_data_in_func` construction) — the
  encoder needs no module handle (borrow-friendly).
- Externs must be `declare_function(name, Linkage::Import, sig)`-ed on the
  module **before** the bodies (the JIT resolves User{0,id} through
  declarations → name → symbol table).
- `TrapCode` is a struct: reserved set has no "unreachable" — the
  no-default switch fall-through uses `TrapCode::user(250)`.
- Builder: `icmp`/`fcmp` return B1; `uextend(I64, b)` lifts to the word;
  `brif` needs a B1 condition; no `bint`/`signextend`/`zeroextend` names
  (`uextend`/`sextend` exist; narrowing does not).
- `sload32`/`uload32` have no `iExt` type parameter (fixed I64);
  `sload8/16`… do.
- `MemFlagsData::new()` (const) for plain memory ops; `Imm64: From<i64>`
  only (no `u64`).
- Per-function `ctx.verify(cl.isa())` before define names the failing
  function (module errors are anonymous otherwise) — kept permanently.

### Bugs found by the first real lowering runs (fixed)

- `FnBuilder::new_block` **switched** to the new block while the lowering's
  control-flow emission assumed creation-without-switch (conditions were
  emitted into the then-block; entry stayed unterminated → `finish`
  debug-assert panic). `new_block` now creates without switching; the
  lowering `activate`s explicitly.
- sema's `implicit_call` (statement-led `Print`/`PutChars`) recorded no
  `CallSem`, so the lowering's implicit path saw `call: None` and the
  call became a silent zero. It now records `CallTarget::Function(idx)`.
- `Lexer::push_diagnostic` is now `pub` (the M3 lowering forwards its
  diagnostics into the lexer's collector — one emission-ordered stream).

## Phase 6 — JIT + driver (holyc) — DONE (exec.rs; 6 e2e tests green)

- [x] `holyc::exec::exec_str(name, text, dialect, entry)` — the full
      pipeline: parse → sema → const-eval → MIR lower (diagnostics
      forwarded) → verify → Cranelift lower → JIT finalize → entry call.
- [x] Host services (Layer 3, embedder-provided): `Print` (minimal
      formatter: %d %i %u %x %X %f %s %c %%), `PutChars` (low byte per
      word), `pow` (f64); output captured to a thread-local buffer.
- [x] Entry contract: `__holyc_init` (F19) or a named test entry; must be
      `U0 f()` — checked against the MIR, controlled failure otherwise.
- [x] Exit status: error diagnostics or fatal pipeline failure ⇒ 1.
- [x] e2e tests (tests/exec_jit.rs): T1 power, T2 shift precedence,
      T3 no-short-circuit, loop/branch, narrow storage roundtrip,
      top-level init — all executed natively (aarch64 host).
- [x] CLI `--jit [--entry fn]` mode wiring (main.rs) — done.
- [x] x86-64 lane (Rosetta 2) — done: full workspace suite + exec
      conformance green under `--target x86_64-apple-darwin`.

## Phase 7 — Execution conformance — DONE (kind = "exec" lane; T1 T2 T3 T4 T6 T24 pass on both targets; T5 T7 deferred with recorded frontend gaps)

- [x] New conf lane `kind = "exec"` (JIT run; expect_stdout/expect_exit);
      runner invokes compiler in-process or via CLI binary.
- [x] Fixtures: runnable subset landed (T1–T4, T6, T24); T5/T7 deferred
      (frontend gaps: scalar union views, range `case` syntax) (T1 pow, T2 shift, T3 no-short-
      circuit, T4 packed sizeof/offset, T5 sub-integer unions, T6 char
      consts (parse+exec), T7 (?)), T24 top-level, HC-EXP-16/16a side
      effects, precedence/assoc, HC-STM-01..04, calls/returns, defaults/
      empty slots/non-trailing, variadic argc/argv, class arg/return ABI,
      F64 arith+conversions, trunc/ext/signedness, #assert, V10 $$.
- [x] Expected results derived from documented semantics (08-test-cases.md).
- [x] Ran on aarch64 natively and x86-64 via Rosetta 2; recorded in
      `m3-implementation.md` §5.

## Phase 8 — Verification & documentation — DONE

- [x] cargo fmt/check/test/clippy -D warnings/cargo doc — all green
      (both targets for the test suites).
- [x] Robustness: wrapping arithmetic (runtime + folding), deep recursion,
      controlled entry-contract/missing-entry/flag-builtin failures,
      malformed-CFG rejection (verifier tests), const-eval bounds
      (Phase 3 tests); division-by-zero recorded as a hardware trap.
- [x] docs/04-roadmap.md M3 status block; research/notes/
      m3-implementation.md written (authoritative).

## Key decisions (to confirm during implementation)

- MIR lives in holyc-mir (build+const-eval+verifier); lowering consumes
  holyc-frontend AST+Analysis (crate table allows: "holyc-mir" dependent of
  holyc-frontend "(types only)" — needs boundary test check; if boundaries
  forbid AST access from mir, lowering goes in holyc crate — CHECK FIRST).
- Word model: all MIR arithmetic is 64-bit; narrow storage truncates on
  store and extends on load — matches docs/01 §5.5.
- Class ABI in MIR: explicit sret/memarg lowering into function signature.
- $$: MIR `Dollar` operand → codegen patch point (M0 t08 probe verified).
## Refined decisions (post context-gathering, 2026-12-14)

- Cranelift facts verified in pinned 0.138.1 sources: `FunctionBuilder::
  create_sized_stack_slot(StackSlotData)` exists → argv stack vectors OK.
  `JITBackend::get_address(ModuleRelocTarget::FunctionOffset(func_id, off))`
  exists (cranelift-module) — $$ can use function+offset reloc targets if a
  site offset is ever known; site-precise offsets are still not obtainable
  pre-finalize → $$ = per-site data cell patched to enclosing function's
  final address (function granularity) + T-class warning at use site
  (documented constrained behavior, not silent). V10 evidence: M0 t08
  probe + new exec fixture.
- Registry has no T-class conditions yet; DiagnosticClass::Target exists.
  M3 adds T-class conditions (need matrix/matrix-test updates): e.g.
  flag-builtins unsupported, asm unsupported (M7 deferral uses existing
  FeatureNotImplemented?), $$ imprecise.
- crate layout: holyc-mir gains holyc-frontend dep (boundary test allows;
  forbids only codegen/holyc). Lowering lives in holyc-mir::lower.
- variadic wire convention: hidden trailing (argc: I64, argv: Ptr) for ALL
  variadic calls incl. builtin Print/PutChars; host shims adopt it.
- global initializers: const-eval engine resolves; non-evaluable → controlled
  diagnostic + zero init (recorded limitation; reference executes at load).
- struct ABI: ≤8 B scalar i64; >8 B sret hidden first param (returns modelled
  as void + sret param at defn site); struct assignment >8 B via MIR
  CopyStruct instruction lowered to codegen byte-copy loop.
- try/catch, asm{}, start:/end: sub-switch: M4/M7 — M3 lowering emits
  FeatureNotImplemented controlled diagnostics (never faked).
- #assert: lexer already folds via eval_const_expr; M3 records
  (span, Option<Const>) from the lexer and the const-eval/driver integration
  emits AssertFailed (HC-D061, Warning) when value known-false; unresolved
  stays silent (recorded).
- layout completion: post-pass in frontend; retain class decls for re-layout;
  mutate store in place (new pub(crate) mutators: set_array_dim, replace
  class layout); iterate to fixpoint; dependent classes re-laid out.
- exec conformance lane: kind = "exec" runs in-process JIT with host Print/
  PutChars captured to a buffer; asserts expect_stdout/expect_exit.
- host services (Print/PutChars minimal impl) live in the holyc driver crate
  (Layer 3), documented embedder-provided; harness injects capturing sink.
