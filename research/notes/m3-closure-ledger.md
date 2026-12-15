# M3 Closure Remediation — progress ledger (working scratch)

Closure audit: CONDITIONAL PASS against 0599b3a. Reproduction inputs:
~/Documents/haudit/. Deliverable: research/notes/m3-closure-remediation.md.
Everything stays uncommitted. No M4, no architectural rewrites.

## Items

- [x] N-1 variadic-extern address bypass (HC-C013 via FuncAddr lane; all
      materialization paths; regressions for bypass1/1b/1d/5/7/8/9 shapes)
- [x] N-2 local array initializers (HC-C012 today; reference-derived
      semantics; widths, partial, excess, non-const, order, nested, repeat)
- [x] N-3 verifier totality (entry out of range, dangling TyId, foreign
      identities; checked lookups; public-API regression tests)
- [x] N-4 unresolved extern symbols (controlled diagnostic w/ name+span;
      unused decls stay legal; host bindings + platform lookup preserved)
- [x] O-8 host-service return ABI (Print value semantics vs U0 decl;
      reference check; value-asserting tests)
- [x] O-2 many-block control-flow probe (bounded, realistic; record)
- [x] O-4 mixed scalar/pointer subtraction (reference evidence; fix or
      correct the explanation)
- [x] O-5 Rosetta wording harmonization in m3-audit-remediation.md
- [x] O-6 self-hosting stage terminology (Stage 0 = Rust; future HC built
      by Stage 0; later stages self-compile; long-term goal)
- [x] O-7/O-9 doc consistency (rule numbering duplicates, stale
      "uncommitted" claims, real verification counts)
- [x] §8 acceptance battery (locked, debug+release, clippy, doc, all
      conformance lanes, CLI, newline, aarch64 + Rosetta, closure probes)
- [x] §9 deliverable research/notes/m3-closure-remediation.md

## Reproduction notes (observed 2026-12-15, debug build, 0599b3a)

- N-1: `I64i (*fp)(U8*,...) = printf; fp(...)` executes REAL C printf via
  dlsym (bypass1 "r=12", bypass1b prints hello, bypass1d/5/7/8/9 format
  through libc). bypass2 (`fp=tgt` user HolyC variadic) s=7 ✓ preserve.
  bypass1c (abs) / bypass6 (puts) non-variadic ✓ preserve. bypass3 direct
  call correctly HC-C013.
- N-2: `I64i a[3]={1,2,3};` → HC-C012; U8 variant same; ptr3b pointer
  initializer case also HC-C012 (separate check — that one is a
  pointer-valued local init from an array, may be an N-2 neighbor).
- N-3: malformed/ + malformed2/ construct Module/MirFunction literally
  (public fields) and swap `m.types`; verify() panics (entry index,
  TypeCtx::get).
- N-4: `extern I64i nosuchfn(I64i); nosuchfn(1);` → panic in
  cranelift-jit backend.rs:263 "can't resolve symbol", exit 101.
  externdecl.hc (unused decls) passes ✓ preserve.
- O-8: nestedvar.hc `a + Print("inner %d\n",9)` → x=0 (void host return,
  undefined register — must be defined or rejected).
- O-4: ptrsub.hc `p[3]-p` and `p-p[3]` both = ptr - 7*8 (same value) —
  need reference evidence for scalar-minus-pointer.
- O-2: big.hc (329KB) / big100k.hc (1.7MB) linear statement chains exist
  as auditor evidence; need a many-BLOCK probe.
## Closure implementation notes (this session)

- N-1: `FuncAddr` extern lane in lower.rs reads the sema `variadic` flag;
  variadic + not an embedder host service → HC-C013 at the address site;
  the real flag rides `CallTarget::Extern(name, variadic)`. HC-C013 wording
  widened ("using" not "calling"). Regressions: exec_jit
  `variadic_extern_address_is_rejected`, `valid_function_pointer_forms_preserved`.
- N-2 (reference-derived; both references pin the same behavior):
  - Locals: brace lists are NOT a local form (TempleOS PrsVar.HC
    PRS1B_LOCAL_VAR parses a single PrsExpression; ZealOS ParseVar.ZC
    identical; no '{' token in either expression parser) → new HC-D071
    `LocalInitList` (Language, Error) in sema; HC-C012 stays internal.
  - Static-storage lane (globals + statics, PrsVarInit2 semantics):
    `[]` dimension inferred from item count (sema decl_ty); item count
    must equal the declared element count (HC-D072
    `InitializerCountMismatch`; the reference consumes exactly the
    declared count); nested lists flatten row-major; every constant
    word normalized to the element class (int↔float conversion at the
    leaf); string→U8 fixed-dim form unchanged.
  - Bugs fixed on the way: nested-array row decay (eval Index arm),
    row stride (index_addr now steps the base's element, not the
    innermost), nested serialization width (codegen init_width recurses
    to the leaf), partial-init garbage (count check zeroes), static
    locals now share global_init.
  - Regressions: exec_jit `local_brace_init_is_a_language_rejection`,
    `static_array_initializer_lanes`, `initializer_count_mismatch_rejected`,
    `static_local_array_initializer`; holyc-mir `initializer_count_mismatch_is_rejected`;
    diag_triggers `local_init_list_trigger`.
- N-3: `TypeCtx::try_get`; verify reports dangling f.ret / out-of-range
  entry (reachability skipped) / register uses beyond the table /
  dangling type identities (pre-pass, deduplicated). Tests:
  holyc-mir/tests/verify_malformed.rs (4).
- N-4: codegen `Lowered::required_externs` (name + first-use span,
  recorded at call and address sites; `Span` re-exported from holyc-mir
  to respect the codegen→frontend boundary); exec prechecks each via
  the platform dynamic linker (hand-rolled dlsym/RTLD_DEFAULT FFI — no
  new dependency) BEFORE `finalize_definitions`; unresolved → controlled
  fatal naming symbol + file:line:col; host services and resolvable
  symbols unaffected. Regressions: `unresolved_extern_is_controlled`,
  `unused_extern_declarations_stay_legal`.

## Final battery (this round, uncommitted tree)

- fmt clean; check clean; debug 422/0; release 422/0; clippy -D warnings 0;
  rustdoc (public + private, -D warnings) 0; Rosetta x86-64 422/0.
- Conformance: exec 7/0/10-skipped; parse-only 9/0; sema 24/0; selftest 3/0.
- final-newline ok (239 files). CLI lanes behave.
- Closure probe battery (debug+release): all as recorded; only
  uninitialized-local reads (ptr3, t7dot) differ between builds —
  indeterminate by design.
- Deliverable: research/notes/m3-closure-remediation.md.
