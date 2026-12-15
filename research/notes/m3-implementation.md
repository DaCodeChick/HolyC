# M3 Implementation Record — MIR + Native JIT (x86-64 & AArch64)

Status: **complete; independent audit remediated — see
`research/notes/m3-audit-remediation.md`, which supersedes the inaccurate
claims below (marked inline) and records every finding's disposition**.
Base: accepted M2 commit `a86639227c8fc1b2dd0d21b743c02daac7f479f4`.
This record is authoritative for M3; `research/notes/m3-plan.md` was the
working scratch (kept for the Cranelift API-facts appendix).

## 1. What landed

| Layer | Crate(s) | Shape |
|---|---|---|
| MIR core | `holyc-mir` (`ty.rs`, `ir.rs`, `build.rs`, `verify.rs`, `render.rs`) | Typed CFG with spans; `FnBuilder` owns the deterministic storage model (params-then-locals frame slots); verifier rejects malformed IR with structured errors |
| Const-eval | `holyc-mir::const_eval` | Three-way `Outcome { Evaluated, Unresolved, Erroneous }` — never zero-fabricated; bounded engine (no runaway recursion); global-initializer + `#assert` integration |
| AST→MIR lowering | `holyc-mir::lower` | Consumes the *single* semantic analysis (no re-resolution); truncate-on-store / extend-on-load word model; explicit `Conv` nodes; ABI materialized in IR (sret hidden param, variadic `(argc, argv)`, sret buffers as the value form of big-class returns) |
| Codegen | `holyc-codegen::codegen` | MIR → Cranelift 0.138.1 (pinned) for x86-64 **and** AArch64; target-neutral by construction (no x86 assumptions; pointer arithmetic subtracts in the integer domain); per-function `ctx.verify` names the failing function |
| JIT session | `holyc::exec` | `exec_str(name, text, dialect, entry) -> ExecRun`; full pipeline in-process; embedder host services (`Print`/`PutChars`/`pow`) with captured output; entry contract `U0 f()` (default `__holyc_init`, F19) |
| CLI | `holyc --jit [--entry fn] [--json]` | Program output on stdout, diagnostics on stderr, exit status from diagnostics/fatal |
| Conformance | `kind = "exec"` lane (`holyc::conf`) | Runs the JIT pipeline in-process; asserts `expect_exit` / exact `expect_stdout` / optional diag IDs |

Upstream-crate changes (frontend fixes required by M3): `FnBuilder::new_block`
no longer switches the active block (caller activates explicitly); sema
records `CallSem` for statement-led implicit calls (`Print`/`PutChars`);
`Analysis::init_local_decls` exposes the top-level control-flow locals;
`Lexer::push_diagnostic` is `pub` for driver forwarding.

## 2. Key decisions (owner-visible)

- **One analyzer**: lowering never re-resolves names/types; it consumes the
  `Analysis` tables (facts copied up front — no borrow overlap).
- **Word model**: every integer register is `i64`; narrowness is a *storage*
  fact (truncate on store, extend on load); all width changes are explicit
  `Conv` nodes. Arithmetic wraps (no trap arithmetic, no debug/release
  divergence — folding wraps in the host too; regression-tested).
- **ABI in the IR, not the backend**: >8-byte class returns are a hidden
  leading sret pointer with a void return; big-class *values* are addresses
  (the caller's sret buffer); **correction (audit remediation, F-02/F-04)**:
  the variadic wire is UNIFORM — the declared parameters ride their
  positions, then the hidden `(argc, argv)` pair, for user variadic
  functions, variadic externs, and direct or indirect calls alike; `argc`
  counts every supplied argument and argv carries them all (named positions
  included). The original record's "variadic calls pass only the pair" was
  the convention gap the audit found (the callee signature could not match
  the wire). Codegen sees plain scalars and pointers.
- **`$$` patch points (V10)**: each use site pre-creates an 8-byte data cell
  declared as `import_function(ModuleRelocTarget::FunctionOffset(f, 0))` and
  written with `write_function_addr`; the cell resolves to the enclosing
  function's final address (function granularity) and the use site carries
  the HC-T001 warning — constrained, diagnosed, never silent.
- **Symbol identity scheme**: functions `User{0, FuncId}`, data
  `User{1, DataId}`; all identities declared before bodies; the encoder mints
  `FuncRef`/`GlobalValue` inline per function (no module handle needed).
- **Host services are embedder-provided** (architecture §6.2 Layer 3): the
  driver crate supplies minimal `Print` (formatter subset `%d %i %u %x %X %f
  %s %c %%`), `PutChars`, `pow`; output is captured to a thread-local buffer
  the harness reads.
- **Flag builtins / asm / try-catch** remain controlled failures
  (`CodegenError`/diagnostics), never faked (M4/M7).

## 3. Deviations and recorded gaps (not silent)

1. **T5 deferred** (scalar sub-integer union view `q.i16[2]`): sema does not
   yet implement the scalar union view (HC-D006 today). Frontend gap;
   `conformance/holyc/T05.toml` is `status = "deferred"` with rationale.
2. **T7** — *correction (audit remediation)*: the original deferral rationale
   ("the parser rejects the range form") was inaccurate — the parser has
   always supported the verified three-dot range (`Punct::Ellipsis`); what
   blocked execution was the F-06 switch-body defect. The corpus test-case
   document's two-dot spelling (`1..3`) is wrong versus the reference
   (TK_ELLIPSIS required; `TK_DOT_DOT` never consumed), and the research
   corpus is left untouched; the executable fixture uses the corrected
   three-dot spelling and `T07.toml` is now `active`.
3. **JIT without `is_pic`**: cranelift-jit 0.138 asserts PIC only for
   x86_64; the JIT session builds with frame pointers + alignment only.
   The `01` §13.8 PIC-on invariant applies to the AOT lane (M5), which must
   re-enable it.
4. **Runtime arithmetic faults** (integer division by zero, wild pointers)
   surface as process-level hardware traps (SIGILL on aarch64, SIGFPE on
   x86-64) — matching native behavior; no trap-code → diagnostic mapping in
   the M3 JIT session (recorded; a trap-handler story belongs with M4+
   robustness work).
5. **Variadic indirect calls** — *correction (audit remediation, F-04)*:
   no longer a limitation. The indirect ABI derives from the call site's
   resolved `TypeDef::FunPtr` signature (return, parameters, variadic
   marker); a non-FunPtr callee type is a controlled HC-C015 diagnostic,
   never a guessed wire.
6. **Big-class return through a function pointer** — *correction (audit
   remediation, F-03)*: no longer a limitation. A >8-byte class return
   through a function pointer materializes the hidden sret buffer at the
   call site (the result is the buffer address); big-class parameters pass
   pointers to the caller's copies.

## 4. Bugs found and fixed during implementation (all regression-tested)

- `FnBuilder::new_block` switched the active block, breaking the
  create-then-activate CFG emission pattern (unterminated entry blocks).
- Sema's implicit-call recording dropped `CallSem` for statement-led
  `Print`/`PutChars` (silent zero values in lowering).
- FunctionBuilder contract: the body loop must not re-`switch_to_block` the
  entry block (the prologue leaves it unfilled) — parameterless functions
  masked this until the first parameterized call test.
- Big-class local declaration initializers were silently dropped
  (`Pair p = Make(21)`); now a byte copy from the evaluated source
  (the call's sret buffer *is* the value form).
- Function name in value position lowered to `Const(0)`; now
  `InstrKind::FuncAddr` (name-mapped through `func_ids` because sema's
  function table includes host services the MIR table does not).
- Indirect calls dropped their result value (emitted without a result
  register); now typed from the call site's sema type.
- sret return copied into the *slot address* of parameter 0 instead of the
  pointer *value* (the callee wrote into its own frame).
- Top-level `for`-init declarations crashed the decl FIFO (the init
  function had no locals wired): `Analysis::init_local_decls` + FIFO/slot
  pre-allocation in `lower_init`, in analysis order.

## 5. Verification matrix (executed 2026-12-14)

| Check | aarch64 (host) | x86_64 (Rosetta 2) |
|---|---|---|
| `cargo test --workspace` (33 suites) | ✅ 0 failed | ✅ 0 failed |
| `cargo clippy --workspace --all-targets -- -D warnings` | ✅ 0 warnings | — (same code) |
| `cargo fmt --all -- --check` | ✅ clean | — |
| `cargo doc --workspace --no-deps` | ✅ 0 warnings | — |
| `exec_jit` integration tests (18) | ✅ | ✅ |
| Conformance `conformance/holyc` (exec lane) | ✅ T1 T2 T3 T4 T6 T24 pass; T5 T7 deferred; unit/diag skipped outside `--parse-only` | ✅ same 6 pass |
| Conformance `conformance/holyc --parse-only` | ✅ 9 pass 0 fail | — |
| Conformance `conformance/sema` | ✅ 24 pass 0 fail | — |
| Conformance `conformance/selftest` | ✅ 3 pass 0 fail | — |
| `holyc --jit` CLI (top-level + `--entry`) | ✅ manual check | — |

Exec conformance expectations were derived from
`research/holyc/conformance/08-test-cases.md` (T1: `2`3`2`=512; T2:
`1<<2+3`=7; T3: `cnt=2` with `Inc()` returning 0 — the corpus expectation
is `cnt=2`, the `if` body does not run; T4: packed `sz=11 off=1 9`;
T6: `''`=0, `'\x41'`=`A`).

## 6. `pad` / `reserved` class-member identities (verified against the reference)

Verified against the read-only reference (`TempleOS/Compiler`, revision in
`research/holyc/conformance/06-errors.md`), then fixed and regression-tested
(`crates/holyc-frontend/tests/member_names.rs`, 17 tests).

**Reference behavior (source-derived):**

- `Compiler/LexLib.HC` `MemberAdd`: the duplicate-member condition
  (`LexExcept` — a hard error, not a warning) fires when
  `MemberFind(st, tmpc)` locates the name — and `MemberFind` walks the
  whole `base_class` chain — **unless** the name is `"pad"`, `"reserved"`,
  or the compiler-internal anonymous slot `"_anon_"`. So both special
  names (and repeated anonymous members) permit unlimited repetition,
  including across the base chain (base `pad` + derived `pad` is clean).
- Exempt duplicates are **not** deduplicated: every declaration is
  inserted into the member list and the layout walk
  (`Compiler/PrsVar.HC` `PrsVarLst`) assigns each its own offset —
  repeated `pad`/`reserved` members contribute independently to the
  packed layout (verified with real corpus idioms: `Demo/Dsk/DataBase.HC`
  `U8 pad[...]`, `Adam/Opt/Utils/FileBMP.HC` `U32 reserved;`).
- Name lookup with duplicates: the reference's BST insert and find both
  send equal names left, so lookup resolves to the **most recently
  declared** equal-name member.
- Neither name is a keyword (the reference keyword table, `OpCodes.DD`,
  does not contain them); both are ordinary identifiers in every other
  position.

**Compatibility gap found and corrected:** this compiler had *no*
member-duplicate condition at all — ordinary repeats were silently
accepted (the reference errors). Added `HC-D070 DuplicateMember` (Language
class, Error — the restriction is a language rule, not an implementation
limitation; a brief `HC-C011` Compiler-class allocation during the session
was reclassified and the number retired, never reused), emitted in the
layout pass for a member name already present in the class **or its base
chain**; `pad`, `reserved`, and anonymous (nameless) members are exempt. Member lookup already resolved
last-declaration-wins (`member_index`), matching the reference. Layout
already gave every declaration an independent offset.

**Regression coverage** (`member_names.rs`): repeated `pad`/`reserved`
clean (same class, comma list, union, across inheritance); independent
packed-layout contribution (offsets and sizes, including mixed types);
lookup last-wins; ordinary duplicates diagnosed (single, comma-list,
cumulating, vs. base member, in unions); exemption never masks ordinary
duplicates; `pad`/`reserved` remain ordinary identifiers (variables,
function names, parameters, member-vs-global namespace separation).

## 7. Known limitations (M3 boundary)

*Corrections applied by the audit remediation (recorded in
`m3-audit-remediation.md`): the variadic wire convention (uniform declared
positions + hidden pair, `argc` counting every supplied argument), the
indirect-call ABI (derived from the resolved FunPtr signature; HC-C015 for
non-FunPtr), the switch-body lowering (by reference, never cloned), the
no-default switch resume, the PutChars multi-character expansion, and the
float-to-int indefinite result are all FIXED and regression-tested — the
items below are the limitations that remain.*

- Host `Print` implements the documented formatter subset; `%o`-adjacent
  host behaviors and StrPrint-shaped expectations remain untestable without
  a StrPrint-compatible host (recorded in `docs/04` U5).
- Non-const global initializers: controlled diagnostic + zero init
  (reference HolyC evaluates at load; recorded).
- AOT: not in M3 (M5). The codegen path is module-generic; the AOT lane
  supplies an object emitter and re-enables `is_pic`.
- `--entry` runs one function; multi-function top-level programs run through
  `__holyc_init` (F19) — the T24 fixture covers the auto-execution gate.
