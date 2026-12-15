# M3 Audit Remediation — progress ledger (working scratch)

Audit: /tmp/haudit/FINDINGS.md against commit 48960b8. Verdict FAIL.
Remediation record target: research/notes/m3-audit-remediation.md.

## Design decisions (settled from code + reference reading)

- **F-01 `^^`**: XOR of truth bits everywhere (runtime `lt ^ rt` returned
  directly; both const lanes `(a!=0)^(b!=0)`). Reference fold lane
  (OptPass012.HC:707) is raw bitwise — internally inconsistent with its own
  runtime (BackB.HC ICXorXor); we choose the coherent logical XOR matching the
  reference runtime lane. Document divergence.
- **F-02 variadics**: callee wire = [sret?] + named + (argc, argv); fix
  argc_pos/argv_pos (captured BEFORE pair push → use param_count, +1).
  argc = total args supplied (reference AddNums(1,2,3)→6 confirms: argv[0..argc]
  covers ALL args). Caller convention already matches; keep.
- **F-17**: bound wire.len() ≤ VARIADIC_ARGV_DIM(127) at the caller; overflow →
  new Compiler diagnostic (implementation limit; reference dim.cnt=127 arbitrary).
- **F-09**: user variadic extern calls rejected with new Compiler diagnostic;
  host services (Print/PutChars = frontend IMPLICIT_* names) keep the documented
  (argc, argv) host convention. Owner ruling recorded.
- **F-03/F-04 indirect calls**: derive ABI from sema `TypeDef::FunPtr{ret, params,
  variadic}`: big-ret → hidden sret buffer (result = buffer addr); big-class
  params → pointer-to-copies; variadic → materialize (argc, argv). Callee type
  not FunPtr (or stars≠0) → new Compiler diagnostic + opaque fallback.
- **F-05 extern addresses**: MIR module gains `extern_fns` (name + wire param
  types + ret + variadic) from bodyless sema functions; codegen declares them
  (single source of truth; call sites reuse by name; variadic externs declare
  the (i64, ptr) host shape). `FuncAddr { target: CallTarget }` — Local →
  func_addr; Extern(name) → import identity of the declared extern → func_addr.
  JIT resolves User{0,id} relocs via declarations → decl.name → symbol table
  (cranelift-jit backend.rs:235) → dlsym fallback → `extern I64i abs(I64i)` works.
- **F-06 switch**: lower case bodies by reference (`&[Stmt]`), never clone;
  shared `lower_stmt_seq` helper with lower_block's sealed-block discipline
  (VarDecl still pops the FIFO when sealed, emits nothing — O-1 fix).
- **F-07**: `Term::Switch { next: BlockId }` — codegen no-default no-match
  jumps to `next` (resume after switch; reference jmp_table prefilled lb_dft).
- **F-08**: fill_data serializes Int/Words at the element's declared width
  (LE truncation); scalars at min(8, global width).
- **F-13/14/15 pointer representation**: ONE rule — a pointer-typed variable's
  value form is the loaded pointer value (word_ty(Ptr) → MirType::Ptr); an
  array-typed variable's value form is its storage address (decay) in
  eval_var, base_addr, and initializers/assignment. base_addr: Ptr-typed base →
  eval (pointer value); array/other → var_addr. wire_ty: big class → pointer-
  to-copy (F-16 falls out: caller copies source into a caller-frame buffer,
  passes the address; callee param is Ptr(big) → member access via pointer).
- **F-10 mixed numerics**: eval_binary/compound_binop float lane converts
  integer operands (Const Int → Float const; register → Conv STof/UTof by the
  OPERAND's signedness); comparisons likewise. sema const lanes already fold
  mixed pairs.
- **F-11 verifier**: constant operand lanes (Int const ≠ float domain), ptr
  operands for Load/Store/MemCpy/PtrBin, Cmp float/ptr/word domains, local-call
  arg count+types vs target wire params, Return val vs ret type, StorageAddr
  slot bounds. (Blocks are instrs+term so "instruction after terminator" is
  unrepresentable — O-1 is a lowering-discipline fix + FIFO-safe skip.)
- **F-18 lastclass**: materialize from the PREVIOUS CALL-SITE ARGUMENT's base
  type name (peel Ptr stars; BUILTIN_TYPES name or class name); fall back to
  the declared previous param type when the slot is empty/absent (reference
  PrsExp.HC:458 = last_class of previous arg).
- **F-19 shifts**: both const lanes fold with the machine mask (count & 63);
  runtime unchanged. fold_int_bin + const_eval::binary.
- **F-20 float→int**: emulate x86 cvttsd2si: in-range → fcvt; else
  INT64_MIN (indefinite), NaN → INT64_MIN. FToU same lane (word model).
- **F-21 paren-less calls**: sema stmt() recognizes a bare Fun ident and routes
  through the call machinery with zero args (defaults + arity checked as usual);
  records CallSem on the ident's ExprSem. Lowering eval Ident/Fun arm honors
  s.call before FuncAddr.
- **F-22 PutChars**: reference KeyDev.HC:20 `while(ch){PutKey(ch&255);ch>>=8;}`
  — expand each arg word's LE bytes, stopping when the remaining word is zero;
  PutChars(0) emits nothing.
- **Silent fallbacks**: every silent `Const(0)` in eval paths gains a diagnostic
  (new Compiler C12 `LoweringUnresolved` for internal-invariant misses) + keeps
  the debug_assert; builds fail on diagnostics (lower() is total by contract,
  the driver gates on diagnostics).
- New diagnostics: C12 LoweringUnresolved, C13 VariadicExternAbi,
  C14 VariadicArgOverflow, C15 IndirectCallSignature (all Compiler/Error; C11
  stays retired). Language class unchanged (no new language rules).

## Batch status

- [x] Batch 1 frontend: ids.rs + constfold + stmt paren-less + mod re-export
- [x] Batch 2 MIR ir/ty/render: Switch.next, FuncAddr target, extern_fns
- [x] Batch 3 lower.rs: all MIR fixes
- [x] Batch 4 const_eval.rs: ^^ + masked shifts
- [x] Batch 5 verify.rs: strengthened checks
- [x] Batch 6 codegen.rs: fill_data widths, switch next, FToS/U indefinite,
      extern decls, FuncAddr extern
- [x] Batch 7 exec.rs: PutChars expansion
- [x] Batch 8 conformance: T7 activated (three-dot fixture + deterministic
      expectation), T5 rationale sharpened (frontend capability gap), T23
      commentary corrected (runtime fall-through implemented at M3)
- [x] Batch 9 tests: 24 new exec_jit regression tests (one per finding
      family; all probes run cleanly in-process post-fix, so no
      subprocess isolation was needed — F-12 disposition recorded),
      diag triggers (lower.rs rejection tests + exec-lane rejection tests),
      diag_matrix completeness for HC-C012..C015
- [x] Batch 10 docs: m3-implementation corrected inline (variadic wire,
      T7 rationale, indirect-call limitations, limitations split),
      deliverable research/notes/m3-audit-remediation.md written,
      docs/01 §8.1 + docs/04 M3 owner policies recorded
- [x] Batch 11 acceptance: fmt/check/test/clippy/doc clean (locked),
      406/406 debug + release + x86_64-Rosetta, all conformance lanes
      (7/9/24/3 pass, 0 fail), newline check clean, probes re-run in
      debug + release + Rosetta; reference repos and corpora unchanged

## Design evolutions during implementation (supersede the entries above)

- **F-02 final wire convention**: only the DECLARED parameters ride the
  wire; extras never ride the wire (the callee signature has no room);
  ALL supplied arguments (named positions included) ride argv, `argc`
  counts all supplied. Verifier enforces (check_calls).
- **F-04/F-09 unification (supersedes the pair-only host shape)**: the
  variadic wire is UNIFORM — declared positions then (argc, argv) — for
  user variadic functions, variadic externs, direct and indirect calls.
  Host shims take `(word0, argc, argv)` (word0 ignored; argv carries
  everything). `fp=Print; fp(...)` and `fp=Sum; fp(...)` both work with
  one convention; no shape-detection, no special cases. User-declared
  variadic EXTERNS stay rejected (HC-C013, owner ruling: HolyC variadic
  != C ABI).
- **F-21 scope**: statement position only (`Dir;` calls `Dir`). A fun
  ident in an ARGUMENT position is an ordinary function VALUE (its
  address) — consistent with the reference; not the paren-less call.
- **F-20 merge-block fix**: the indefinite-value lane is a one-argument
  phi (fcvt / INT64_MIN), not two.
- **Small-class return**: the verifier accepts a word-typed return value
  for a Struct return type (the word carries the class's bits — the
  documented value model).

## Finding → status

- [x] F-01 .. F-22, O-1, quality review — all remediated (deliverable §1)
- [x] T7 activated (three-dot fixture), T5 rationale sharpened, T23 note
- [x] docs: m3-implementation corrected; owner policies recorded
- [x] probes → 24 permanent exec_jit regression tests (+4 MIR tests)
- [x] acceptance: locked, debug+release, aarch64 + x86_64(Rosetta), all lanes
