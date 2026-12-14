# M2 Audit Remediation Record

Status: complete — all changes left **uncommitted** on top of `3269ec9` ("Add M2
semantic analysis and conformance lane") for independent re-audit. M3 is **not**
started: no execution, no MIR, no codegen.

The independent audit of M2 (delivered with commit `3269ec9`) failed with
findings F1–F18, grouped into eight work areas. This record documents each
disposition, the evidence, and the checks actually run. Assertions were derived
from the corpora (`research/holyc/`) and the read-only reference checkouts
(`../TempleOS`, `../ZealOS`), never from the analyzer's own output.

Audit-area numbering of F-findings: Area 1 → F1/F2/F6, Area 2 → F3/F4/F5/F18,
Area 3 → F7/F10/F11/F12/F13, Area 4 → semantic representation (unnumbered,
tracked with F9), Area 5 → F8/F9/F17, Area 6 → F14/F15/F16.

---

## Area 1 — Union layout (F1, F2, F6)

**Disposition: implemented in full. HC-C033 (`StaticUnionUnsupported`) now fires
only for the real static-union condition.**

What the language actually supports (reference: `Compiler/PrsVar.HC`,
`Compiler/PrsStmt.HC`; corpora `research/holyc/03-types-classes-layout.md`):

- Named unions: `union Name { members };` overlays every member at offset 0 of
  the union class (HC-TYP-17). A *named* union class may also be used as a
  front-type (`union Inner { ... } Inner v;` — the retype form).
- Anonymous unions inside a class overlay at the **enclosing running position**,
  and the running position advances past the union's extent (HC-TYP-18
  `$$=`-style offset control uses the same accumulator).
- Anonymous unions declared as inline records with trailing declarators
  (`union { U8 a; } av;`) declare the class **and** the variables; at function
  scope the variables are locals (HC-STM-20).
- Nested aggregates (a class or union inside a class) lay out recursively;
  recursion is guarded (HC-C009) and size overflow is checked (HC-C008).
- Array members occupy `dim * element size` of the running offset.
- `$$=expr` moves the running offset; negative values accumulate in
  `neg_offset` and are added to the final class size
  (`size += neg_offset`, reference `PrsStmt.HC`), so
  `class A { U8 a; $$=-1; U8 b; }` does not underflow the size — the final
  size is `checked_add`-verified and HC-C008 fires on real overflow only.
- The seventeen built-in scalar names **are** language built-ins — including
  the sub-integer spellings `U8i`, `I8i`, `I16i`, `U16i`, `I32i`, `U32i`,
  `I64i`, `U64i`, `F64i` (see `sema/ty.rs`'s built-in table). The plain
  kernel-namespace spellings `I64`/`U64`/`F32` (without the `i`) are **not**
  built-ins; in the reference they are embedder-declared sub-integer union
  classes, and the front-type retype form provides the same acceptance path
  here.

Implementation changes:

- `declare_class` returns `Option<ClassId>` and lays out unions through a
  recursive `layout_members(members, self_id, start, union_mode, union_start)`
  producing `MembersOut { members, failed, running, union_base, neg_offset,
  deferred }`. Anonymous nested unions overlay at the running position and
  advance it by their extent; a named union's member base is 0 regardless of
  any base-class extent.
- Final class size is `running.checked_add(neg_offset)`; overflow → HC-C008,
  self-reference → HC-C009.
- `ClassInfo::layout_deferred` records that a member offset was not a
  constant (unresolved `$$=`), distinguished from complete and erroneous.
- HC-C033 is restricted to `static` inline **union** declarations — the only
  rejection the reference actually performs
  (`PRS1B_STATIC_LOCAL_VAR && PRSF_UNION`). The bare anonymous form
  (`union { ... } x;` as a statement) no longer trips it; anonymous inline
  records now declare locals/classes through `declare_local_var`.
- HC-C033 registry text updated; the code remains active (not retired).

Evidence (regression tests):

- `tests/sema.rs::hc_typ_anonymous_union_golden` — `class W { U8 x; union {
  U8 y; U8i z[4]; }; U8 w; };` gives `x@0`, `y@1`, `z@1`, `w@5`, size 6
  (union base = running position, not 0).
- `tests/sema.rs` class-layout goldens: `class A { U8 a; I64i b; U8 c; }` →
  size 10, `b`@1, `c`@9; `class A { U8 a; $$=4; U8 b; };` → size 5, complete;
  `class A { U8 a; $$=Foo(); U8 a2; };` → layout state deferred with an
  obligation naming the governed member; `class A { U8 a; I64i b; }; class B :
  A { I64i c; };` → A size 9, `b`@1, `c`@9 in B (base-chain offsets).
- `tests/sema.rs::hc_c033_static_union` — static inline union rejected, the
  bare anonymous form accepted.
- `tests/sema.rs::anonymous_inline_records_declare` — top-level anonymous
  union, in-function anonymous union with member access, in-function class
  declaration with trailing declarators.
- Layout goldens in `tests/sema.rs` (`front_type_union_golden`,
  `negative_dol_offset_golden`), inheritance goldens
  (`inheritance_*`, `multi_level_member_golden`).
- Conformance: `conformance/sema/fixtures/union.hc` + `HC-TYP-17.toml` now
  assert ordinary-union **acceptance** (`expect_exit = 0`, empty
  `expect_diag`): named union, anonymous-in-class, front-type retype,
  anonymous inline record.

## Area 2 — Switch semantics and resource safety (F3, F4, F5, F18)

**Disposition: implemented. No overflow, no unbounded enumeration, no
fabricated diagnostics.**

`stmt_switch` rewritten:

1. Case labels are collected as intervals **first** (folded constants only);
   unresolved label expressions set a deferral flag instead of being dropped.
2. Reversed bounds (`case 5...1:`) normalize by swapping (HC-STM-07
   `SwapI64`).
3. Bare `case:` continues from `prev.checked_add(1)` (HC-STM-06 `Demo/
   NullCase.HC` behavior); a bare case before any value starts at 0.
4. Width protocol (HC-STM-08/09): `lo` in `0 < lo <= 16` clamps to 0; then
   `0 < hi - lo + 1 <= 0xFFFF` is computed in `i128` — never in `i64`, never
   by enumerating cases. A case-less switch fails the same protocol
   (HC-D019 `SwitchRangeInvalid`).
5. Overlap detection sweeps sorted intervals once and emits one
   HC-D020 `DuplicateCase` per overlap region — no range materialization.
6. Unresolved labels defer the whole switch via
   `Deferred::SwitchCases` (an M3 const-eval obligation). A deferred switch
   **never** emits HC-D019/HC-D020; absence of a diagnostic is not a verdict
   that the case set is valid.

Resource-safety verification: the i64-extreme probe
(`case 0x7FFFFFFFFFFFFFFF...-0x8000000000000000:`) no longer panics or
enumerates; full-range, clamp-boundary (`16...65534` legal, `16...65535`
rejected, `17...65551` legal, `17...65552` rejected), reversed-bound, and
overlapping-wide-case probes all covered by `tests/sema.rs::switch_regressions`.
No `todo!`/`unimplemented!`, no unchecked arithmetic on user input: all
additions/multiplications on external values are `checked_*`/`saturating_*`
or i128-widened.

Evidence: `tests/sema.rs::switch_regressions`,
`conformance/sema/HC-STM-06.toml` (bare-case continuation + duplicate),
`HC-STM-07.toml` (reversed bounds normalize then overlap), `HC-STM-08.toml`
(0xFFFF limit), `HC-STM-19.toml` (goto labels — re-gated, see Area 5).

## Area 3 — Diagnostics (F7, F10–F13)

**Disposition: implemented.**

- **F7 — HC-D067/HC-D068 retired.** Both codes were invented during M2 with no
  reference or corpus basis. They are removed from the registry; the numeric
  values 67 and 68 are added to `RESERVED_LANGUAGE_CODES` alongside 9/16/33 so
  they can never be silently re-issued. The registry is now **74 conditions
  (64 Language + 10 Compiler)**.
- **F10 — duplicate extern declarations** (HC-FUN-13: "each symbol may be
  extern'd only once"; redeclaration raises `Redefinition`). New
  `Analyzer::extern_family(linkage)` covers `Extern | Import |
  UnderscoreExtern | UnderscoreImport | Intern`; a second extern-family
  declaration of one symbol raises HC-D035 `Redefinition` in both
  `declare_fun` and `declare_global_var`, while import-then-define keeps
  HC-D069 `DefineImportedSymbol` and `extern`-then-define stays silent (the
  fulfilled forward reference). Evidence:
  `tests/sema.rs::audit_diagnostic_regressions`,
  `conformance/sema/HC-FUN-13.toml` + `fixtures/externonce.hc`.
- **F11 — cast-shaped expressions** (reinterpret casts spelled like calls).
  The reinterpret-cast path in `call()` now: lets a real Var/Fun/Intrinsic of
  the same name shadow the cast; evaluates **every** argument slot for its own
  diagnostics (an unresolved identifier inside still yields HC-D012
  `IllegalForwardRef`); enforces `args.len() == 1` with HC-D065
  `CallArgumentCount`; and records `ValueCategory::Type` with
  `CallTarget::Cast`. Evidence: `tests/sema.rs::audit_diagnostic_regressions`.
- **F12 — `sizeof(function)`** (HC-TYP-13: the reference reports the function
  body size from debug info, never "NotAClass"). `sizeof` of a `Fun`/
  `Intrinsic` root now emits HC-D008 `SizeUndefined` (M2 has no body sizes;
  the reference's value is a debug-info artifact — see deferrals below).
  Evidence: `tests/sema.rs::audit_diagnostic_regressions`.
- **F13 — `GetRBP` pointer return.** `builtins::RetKind` replaces the
  `ret_size`/`ret_signedness` pair: `Scalar { size, signedness }` or `PtrU8`;
  `PtrU8` interning yields `TypeDef::Ptr(U8)` — an 8-byte signed pointer type
  per `RT_PTR == RT_I64` — not a plain integer. Evidence:
  `tests/sema_sem.rs` (`GetRBP` pointer rendering) and
  `tests/sema.rs::audit_diagnostic_regressions`.

## Area 4 — Semantic representation and M3 readiness (F9)

**Disposition: implemented — a queryable semantic output layer now exists
beside the diagnostic stream; nothing is fabricated, and every incomplete
answer is explicit.**

New module `crates/holyc-frontend/src/sema/sem.rs`:

- `ExprSemId` / `ScopeId` — traversal-order identities (`from_index` /
  `index`), stable within a unit; `Analysis::expr_identity(&Expr)` maps an
  AST address to its identity (unit-side provenance). **Not** spans, **not**
  raw pointers: identities survive no address is leaked and never compare
  equal across different AST nodes.
- `ValueCategory::{Lvalue, Rvalue, Type}` — every recorded expression carries
  its category (derived from the `is_type`/`lvalue` facts at evaluation).
- `Conversion` (`Truncate | Extend | FloatInt | Reinterpret`) recorded at the
  three use sites the language defines them: assignment, call argument, and
  `return`. Direction is relative to the destination type.
- `CallTarget::{Function, Intrinsic, Indirect, Cast}` +
  `CallSem { target, defaulted }` — resolved call targets, including which
  trailing arguments took their defaults.
- `MemberSem { class, member, offset }` — member identity through the base
  chain (`find_member_with`), with the byte offset where the offset is a
  constant; non-constant offsets are deferrals, never guesses.
- `LocalDecl` + `ScopeRecord { parent, fun }` — local/parameter provenance
  and the scope-chain parent links; every `FunCtx` records its
  `ScopeId`/return type; `cur_fun` is tracked and restored across nested
  analyses.
- `DimState::{Known, Unspecified, Deferred}` — array dimensions. Deferred
  dimensions carry a store-minted `DeferredId` on the interned
  `TypeDef::Array`, so two distinct unresolved `[expr]` declarations stay
  distinct from each other and from a genuine `[]`.
- `ClassLayoutState::{Complete, Deferred, Erroneous}` — no fabricated
  layouts: a class whose `$$=` offset did not fold is `Deferred` with a
  `Deferred::MemberOffset` obligation naming the governed member; a class
  that overflowed or self-contains is `Erroneous`.
- `Deferred<'a>::{ArrayDim, MemberOffset, SwitchCases, GlobalInit,
  ParamDefault}` — the M3 const-eval obligation queue. `Analysis::deferred()`
  exposes it. Non-constant global initializers and non-constant default
  arguments record obligations with their source expressions; they do not
  default silently and do not produce diagnostics at M2.
- Lifetime plumbing: `FunParam<'a>` carries `default_expr:
  Option<&'a Expr>`; `resolve_ty`/`decl_ty`/`check_decl_dims`/`fold` thread
  the owning unit's lifetime.

Query surface on `Analysis`: `expr_sem(id)`, `expr_count()`,
`expr_identity(&Expr)`, `local_decls(fun)`, `scope_records()`, `deferred()`,
`dim_state(ty)`, `layout_state(name)`.

No M3 work was pulled in: the layer records facts M2 already computed plus the
deferred-obligation markers; there is no MIR, no evaluation, no codegen.

Evidence: `tests/sema_sem.rs` (16 tests): identity stability/uniqueness, value
categories, conversions at each use site, float↔int conversions, call targets
and defaults, `GetRBP` pointer rendering, member identity through inheritance,
dimension states, all four deferral kinds, local/param provenance,
scope-chain parents.

## Area 5 — Coverage and conformance (F8, F9, F17)

### F8 — requirement coverage matrix

M2 sema-scope gates and where each is verified (parse-only = M1 parser lane;
"sema tests" = `crates/holyc-frontend/tests/sema.rs` unless noted):

| Gate(s) | Subject | Where verified |
|---|---|---|
| HC-TYP-01..08 | scalar/class layout, packed offsets, single base | sema tests + HC-TYP-09 fixture |
| HC-TYP-09 | packed layout golden | `conformance/sema/HC-TYP-09.toml` |
| HC-TYP-10..14 | sizeof/offset forms and errors | HC-TYP-11/12/14 manifests + sema tests |
| HC-TYP-15 | member metadata | out of M2 scope (no metadata consumer); layout facts tested |
| HC-TYP-16 | classes as members/params | sema tests (`nested_*`) |
| HC-TYP-17 | unions overlay + static rejection | HC-TYP-17 manifest (acceptance) + Area 1 tests |
| HC-TYP-18 | `$$=` offset control | sema tests (incl. negative, deferred) |
| HC-TYP-19 | constant dimensions; no array params | HC-TYP-19 manifest + `parser_snapshots.rs` (ArrayParameter identity) |
| HC-TYP-20..23 | typedefs, enums, pointers, refs | sema tests; HC-TYP-14/18 manifests |
| HC-FUN-01/02 | function declarations, overloading absent | sema tests |
| HC-FUN-03 | default args, empty slots | HC-FUN-03 manifest (`fixtures/defaults.hc`) |
| HC-FUN-04 | recursion; forward-reference rule | HC-FUN-04 manifest (`fixtures/forward.hc`) |
| HC-FUN-05..11 | params, variadics, flags, MemberFind | sema tests |
| HC-FUN-12 | AOT linkage/export | **deferred to M5** (AOT patch table has no sema surface) |
| HC-FUN-13 | extern declared once | HC-FUN-13 manifest + `audit_diagnostic_regressions` |
| HC-FUN-14 | import in JIT mode | HC-FUN-14 manifest (HC-D017) |
| HC-FUN-15 | `$$Fs->`/`$$Gs->` system-symbol paths | **justified deferral** (see below) |
| HC-FUN-16..20 | call semantics, implicit calls, top-level stmts | sema tests + HC-TYP-09 |
| HC-FUN-21 | return completion — **no such diagnostics exist** | HC-FUN-21 manifest: clean run asserted |
| HC-EXP-01..09 | precedence/associativity lexing+parse | M1 parse-only lane + parser snapshots |
| HC-EXP-10..13 | operand kinds, lvalues, addressability | HC-EXP-12/13 manifests + sema tests |
| HC-EXP-14 | argument count | HC-EXP-14 manifest (HC-D065) |
| HC-EXP-15 | `...` variadic call | sema tests |
| HC-EXP-16 | left-to-right operand order | sema-level: clean mixed-operand run (HC-EXP-16 manifest); **order itself observable at M3 execution** |
| HC-EXP-16a | `&&`/`||`/`^^` non-short-circuit | parse structure verified; evaluation semantics **M3** |
| HC-EXP-17..19 | no overloading; `op=` desugar; quirks | sema tests + parser snapshots |
| HC-ERR-01/02 | error/warning aggregation, nowarn | HC-ERR-01/02 manifests |
| HC-ERR-03 | diagnostic line reporting | M1 lexer lane |
| HC-STM-01..03 | statement forms | sema tests |
| HC-STM-04 | for sections | HC-STM-04 manifest (clean run) |
| HC-STM-05/05a | switch syntax, sub-switch groups | sema tests; start-group break targets are codegen — **M6** |
| HC-STM-06..09 | case labels, ranges, width limits | HC-STM-06/07/08 manifests + `switch_regressions` |
| HC-STM-10/11 | default placement, fall-through | sema tests |
| HC-STM-12..16 | try/catch/throw/lock | statement analysis covered; lock/throw codegen **M6** |
| HC-STM-17 | asm blocks | asm conditions **deferred to M7** (see matrix below) |
| HC-STM-18 | not-allowed-in-fun guards | sema tests |
| HC-STM-19 | duplicate goto label | HC-STM-19 manifest |
| HC-STM-19a | `_extern`/`_import` | sema tests + Area 3 F10 |
| HC-STM-20/21/22 | interleaved decls, extern fwd, top-level stmts | sema tests + manifests |
| ZC-DIFF-01 | pointer-star limit (ZealC: 3) | `ZC-DIFF-01.toml` — genuine gate: `HC-D032` at `9:14` on the 4-star declarator (`fixtures/zealc-stars.zc`) + `tests/sema.rs::zc_diff_01_star_limit` |
| ZC-DIFF-02 | `OPTf_*` renumbering | **advisory** (see below) |

### F17 — manifest fixes

- **Re-gated to the true gate ids** (the audit found several manifests whose
  id did not match the corpus gate they exercised):
  - goto labels: HC-STM-04 → **HC-STM-19** ("Duplicate goto label").
  - arity checks: HC-FUN-03 → **HC-EXP-14**; HC-FUN-03 now carries its own
    subject (defaults + empty slots, clean run).
  - unresolved-identifier forward reference: HC-EXP-16 → **HC-FUN-04** (the
    gate that documents the forward-reference rule).
  - duplicate extern: replaced the mislabeled HC-FUN-12 (AOT linkage, M5)
    with **HC-FUN-13**.
  - sizeof/offset: HC-TYP-11 → true multi-level chains (clean), HC-TYP-12 →
    array-instance sizeof (clean), HC-TYP-19 → constant dimensions,
    HC-TYP-14 → dot requirement.
  - HC-STM-06 now exercises bare-case continuation (its actual subject),
    with HC-STM-07/08 as their own manifests.
  - HC-EXP-12 split from HC-EXP-13: lvalue-only vs addressability-only
    fixtures (the parser latches on the first error, so one condition per
    fixture).
- **ZC-DIFF-01 is now a genuine gate**: `fixtures/zealc-stars.zc` +
  `expect_diag = ["HC-D032"]` at span `9:14` under `dialect = "zealc"`;
  four stars legal in HolyC, illegal in ZealC, three legal in ZealC — asserted
  both in the manifest and in `zc_diff_01_star_limit`.
- **ZC-DIFF-02 disposition: `status = "advisory"`.** The `OPTf_*` renumbering
  difference is compiler-internal (backend flag encoding) with no
  source-observable behavior; no gate can honestly assert it. The fixture
  anchors the ZealC pipeline on the adjacent observable union front-type
  spelling; the lane reports it as skipped-advisory.
- **HC-FUN-15 deferral recorded** (system-symbol paths — see Area 5
  deferrals).
- **Per-diagnostic identity triggers**: `tests/diag_triggers.rs` asserts
  identity-emitting triggers for 21 previously untriggered conditions
  (HC-D008/015/043/046–056/063/064, HC-C004/005, include/define depth), and
  `tests/diag_matrix.rs` enforces an exhaustive `disposition(DiagId)` matrix:
  every one of the 74 conditions is either (a) triggered by a test file that
  itself asserts the identity (verified by reference scan), or (b) recorded as
  `Deferred { milestone, reason }` with ≥20-char justification. Deferred
  dispositions: **M7** — asm ORG/ALIGN/opcode conditions; **M5** —
  `GlobalDataHeapAot`; **M4** — `MissingSysTryHeader`; **M3** — `AssertFailed`;
  **unassigned** — `MissingFormatHeader`, `FeatureNotImplemented` (no current
  language surface; kept reserved). The matrix test panics on any new
  condition lacking a disposition (`DiagId`/`DiagnosticClass` are
  `#[non_exhaustive]`).

### F15 — HC-FUN-15 justified deferral

HC-FUN-15 concerns the `$$Fs->name` / `$$Gs->name` system-symbol paths: a
dollar-symbol reference resolved through the kernel's `Fs->hash_table` at
run time. This is a **runtime dependency**, not a compile-time surface: the
corpora record that `$$Fs`/`$$Gs` require the TempleOS kernel's hash tables
to exist. M2 has no runtime, no kernel state, and the dollar-symbol token
(`$$` in expressions) is recorded for M3 materialization only; there is no
honest sema-level behavior to implement or test without the runtime. The
eventual implementation responsibility is the runtime/embedder boundary: the
JIT load-time symbol resolution (M3 embedder hook) binds `Fs`/`Gs` and the
dollar-symbol path resolves through the embedder-provided system table.
Deferral recorded here and in the diagnostic matrix.

## Area 6 — Documentation and source cleanup (F14, F16)

- **F14 — rustdoc.** All broken private-item intra-doc links fixed
  (`Parser::refine_binary`, `Intrinsic::is_flag_dependent`,
  `Analysis::expr_sem` → `super::Analysis::expr_sem`). Both
  `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` and
  the `--document-private-items` variant run clean.
- **F16 — production-source citations.** `sema/check.rs`, `sema/builtins.rs`,
  `sema/ty.rs`, `sema/mod.rs`, `sema/constfold.rs` no longer cite reference
  filenames (`PrsVar.HC`, `PrsExp.HC`, `Lex.HC`), `research/` notes, or
  "the reference" phrasing; every such comment now states the language fact.
  Reference behavior was verified against the read-only checkouts and is
  cited only in `research/` notes.
- `#assert` milestone reconciled in `docs/03-conformance-and-testing.md`:
  the HC-LEX row states M1 (golden coverage) and that condition *evaluation*
  is M3 const-eval; M2 folds only the documented constant subset.
- Registry count reconciled to **74 (64 Language + 10 Compiler)** in
  `docs/01-architecture.md` and `docs/04-roadmap.md`; codes 9/16/33/67/68
  recorded as reserved.
- **`..` vs `...` corpus discrepancy recorded** (in this record and, as of
  the second pass, in `research/notes/m2-implementation.md`):
  `research/holyc/conformance/04-statements.md`
  documents `case lo..hi` with two dots, but the reference lexer produces
  `TK_DOT_DOT` for `..` and `TK_ELLIPSIS` for `...`, and `PrsStmt.HC` consumes
  `TK_ELLIPSIS` for case ranges. The verified three-dot behavior
  (`case 1...5:`) is what this compiler implements and tests; the corpus
  two-dot spelling is a documentation error preserved as a noted discrepancy.
- `research/notes/m2-implementation.md` corrected: audit-remediation banner;
  the "unions unsupported" claim struck through and corrected (§1, §2, §4);
  HC-D067/68 struck through as invented; registry count fixed; semantic
  output tables and the new test files listed.

## Area 7 — Safety and quality

- M1 guarantees preserved: `max_ast_depth = 512`, `max_nesting_depth = 128`
  untouched; deep-recursion probes still produce the M1 depth diagnostics,
  not stack exhaustion.
- No `unsafe`, no thread-stack enlargement, no `unwrap`/`expect` on
  user-input-derived values in new code, no unchecked arithmetic on external
  values (switch widths in `i128`; class sizes via `checked_add`).
- `cargo clippy --workspace --all-targets --locked -- -D warnings` clean
  (the `#[allow(clippy::large_enum_variant)]` on `ClassMember` remains a
  scoped, documented decision rather than boxing).

## Acceptance checks actually run

All from the repository root, all with `--locked`:

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo check --workspace --all-targets --locked` | clean |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | 0 warnings/errors |
| `cargo test --workspace --locked` (debug) | all suites pass |
| `cargo test --workspace --release --locked` | all suites pass |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` | clean |
| same with `--document-private-items` | clean |
| `holyc-conformance conformance/holyc --parse-only` | 9 passed, 0 failed |
| `holyc-conformance conformance/sema` | 24 passed, 0 failed, 1 skipped (advisory ZC-DIFF-02) |
| `holyc-conformance conformance/selftest` | 3 passed, 0 failed, 1 skipped |
| `scripts/check-final-newline.sh` | ok (all text files) |
| CLI exit-status spot checks (`holyc --sema`, parse errors, `-W error`-style counts) | match manifests |
| audit probes (`/tmp/m2probe` p1–p19, u5–u19) | every finding reproduced pre-fix; each now covered by a named regression test above |

Reference checkouts `../TempleOS` and `../ZealOS` and the `research/` corpora
were treated as read-only; `git status` in those trees is untouched.

## Residual risks / honest limitations

1. Expression identities are traversal-order indices; they are stable within a
   unit analysis but carry no cross-unit meaning. M3 must not treat them as
   global symbols.
2. `Deferred::SwitchCases` defers the *whole* switch when any label is
   non-constant; M3 must re-run the full width/overlap protocol after
   const-eval, not just the deferred label.
3. HC-EXP-16/16a are gate-covered only at the parse/analysis level; the
   non-short-circuit evaluation order needs M3 execution assertions.
4. The layout goldens assert byte offsets for the documented scalar shapes;
   any future alignment-affecting feature must re-derive them.
5. `MissingFormatHeader`/`FeatureNotImplemented` have no triggering surface
   yet; their matrix disposition is "unassigned" rather than milestone-attributed.

---

# Second pass — targeted remediation of the re-audit (N-1…N-7, O-1…O-3)

The re-audit of `89a3fbe` verified the original union/switch/diagnostic
corrections and raised seven numbered findings (N-1…N-7) plus two
observations (O-1…O-3). This section records every correction, its
regression test, and the executed verification. All changes remain
uncommitted; M3 was not started.

## N-1 / O-2 — deferred and erroneous layout propagation

**Correction.** Deferred/erroneous layouts now propagate transitively
through every by-value containment path, and the distinction is enforced
by the semantic API rather than by a flag consumers must remember to
consult:

- `TypeStore::size_of` returns `None` for classes whose layout is not
  published (`ClassInfo::is_publishable`: complete, not failed, not
  deferred, not an `extern class`), so provisional sizes cannot leak
  through the size query at any depth.
- `MemberInfo::size` is `Option<i64>`: a member whose type has a deferred
  input (deferred dimension, deferred/`extern` member class) records
  `None` — the provisional number is never stored — and marks the
  containing layout deferred. A deferred member no longer makes the class
  *erroneous*; it stays a deferred obligation (the `Deferred::ArrayDim`
  record names the type; `dim_state` reports `Deferred(expr)`).
- `ClassInfo::size` is `pub(crate)`; the only public readers are
  `published_size()` and the `Analysis` queries (`class_size` now returns
  `None` unless published).
- Inheritance propagates the base's state: a deferred base defers the
  derived layout, an erroneous base fails it (the base-extent guess of
  `0` is gone).
- Anonymous nested unions merge the sub-list's `failed`/`overflow`/
  `deferred` flags into the enclosing list.
- Member access records `MemberSem::offset` as `MemberOffset::{Known,
  Deferred, Erroneous}` — the state rides with the value.
- `offset()`/`sizeof` fold only through published classes; `sizeof` of a
  deferred layout folds to nothing **without** a diagnostic (an
  obligation, not an error). `offset_path`/`sizeof_path` queries return
  `None` on any unpublished path.
- New public query `Analysis::size_state(ty) -> SizeState`
  (`Known`/`Deferred`/`Unspecified`/`Erroneous`) propagates through
  array element types and dimensions and class membership; pointers break
  the dependency (a pointer is always `Known(8)`).
- `Analysis::class_type(name)` exposes the interned class type without
  mutating the store (`TypeStore::class_types` is filled at registration).

**Regression tests** (`tests/sema.rs`, `tests/sema_sem.rs`):
`deferred_layout_propagation_transitive` (deferred dimension → L3 → L2 →
L1 and an inheriting class all `Deferred`; the pointer-member class stays
`Complete`; sizes publish only for the pointer class; exactly one
`ArrayDim` obligation remains), `deferred_queries_publish_nothing`
(`sizeof`/`offset` paths resolve to nothing, no diagnostics, member size
state `Deferred`), `erroneous_layout_propagation` (undefined-size member
diagnosed once; containing class and inheriting class `Erroneous`, no
size), `deferred_member_offset_state` (`MemberOffset::Deferred` on the
access), `size_state_query_propagates`.

## N-2 — recursive containment and the negative-offset accumulator

**Correction.**

- Recursive by-value containment is detected through array element
  chains (`contains_layout_in_progress` walks `Array` element types;
  pointers and function pointers break containment): `class A { A a[2]; };`
  emits HC-C009 `RecursiveClassLayout` and the layout is `Erroneous` —
  no zero-size layout is published. Multidimensional arrays
  (`M m[2][3]`) and nested anonymous records behave identically;
  self-referential pointers (`class N { N *next; };`) are legal (size 8).
- The extreme negative explicit-offset path: the `i64::MIN` magnitude
  (reachable because integer literals wrap) previously saturated the
  accumulator to `i64::MAX`, which could fabricate a published layout.
  It now emits HC-C008 `ClassLayoutOverflow` at the offset expression and
  fails the layout; union-extent arithmetic uses `checked_sub`/
  `checked_add` with a class-level overflow diagnostic instead of
  saturating advances.

**Regression tests**: `recursive_containment_through_arrays`,
`extreme_negative_offset_rejected` (HC-C008, `Erroneous`, no published
size; a legal `$$=-4` still lays out clean).

## N-3 — resolved identifier identities

**Correction.** Every resolved identifier use now records its declaration
identity in the expression semantic table: `ExprSem::ident` carries
`ResolvedIdent::{Var(SymId), Fun(index), Class(ClassId), FloatConst,
Intrinsic(Intrinsic)}`. Declaration information stays queryable:
`Analysis::ident_sem(id)`, `Analysis::symbol(sym) -> &Symbol`,
`Analysis::global(i)`, plus the existing function/class/local-decl
accessors. M3 reads the identity from the table and never repeats
scope-chain name resolution. Macro-expanded identifiers resolve like
ordinary ones (expansion is scan-time; sema sees the expanded tokens and
records each).

**Regression tests**:
`identifier_identities_resolve_to_declarations` (global vs same-named
local vs parameter vs extern global vs function vs intrinsic vs float
constant — each use resolves to its own declaration, queryable and
distinct), `shadowed_names_resolve_to_distinct_declarations`,
`macro_expanded_identifiers_resolve`.

## O-1 — conversion representation

**Correction.** `conv_for` completed for the 64-bit-word value model
with no conventional-C restrictions: a word type (pointer, function
pointer, class, array) on either side of an assignment/argument/`return`
use site records `ConvKind::AsIs` when the representations are identical
(pointer↔pointer, pointer↔integer — demanded but M3 may emit no
operation; deliberately distinct from `conv: None`, which means no
conversion at all) and `ConvKind::Reinterpret` when widths differ
(class→integer and similar). Scalar↔scalar keeps the
extend/truncate/float-int rules.

**Regression tests**: `word_model_conversions` (pointer→pointer and
pointer→integer record `AsIs`; class→integer records `Reinterpret`);
the existing `same_type_needs_no_conversion` keeps the `None` semantics
pinned.

## O-3 — bodyless `extern class X;` forward declarations

**Correction.** The parser accepts the documented bodyless form
(`ClassDecl::forward`; a braced empty body `class E {};` remains a real
zero-size definition). Sema: the first registration records the forward
declaration (`is_extern`, layout state `Deferred` — pointer uses valid,
by-value use defers the containing layout); a later definition upgrades
it silently; a repeat forward declaration (or one after a definition) is
`Redefinition` and never overwrites the existing record.

**Regression tests**: parser unit test `bodyless_forward_class`;
`tests/sema.rs::extern_class_forward_declaration` (pointer use before
completion clean; silent upgrade to `Complete`/size 1; both conflicting
orderings emit HC-D035 with the definition standing; `class E {};`
`Complete`/size 0; by-value member of an incomplete class defers the
containing layout).

## N-4…N-7 — documentation corrections (verified against the files)

- **N-4**: the Area 1 claim is corrected — the seventeen built-in names
  (verified against `sema/ty.rs`'s `BUILTIN_TYPES`) **include** `U8i`,
  `I64i` and the rest of the sub-integer spellings; the plain
  `I64`/`U64`/`F32` kernel spellings are the non-built-ins.
- **N-5**: the HC-FUN-15 section is corrected — the gate concerns
  `$$Fs->name`/`$$Gs->name` system-symbol paths resolved through the
  kernel's hash table (verified against
  `research/holyc/conformance/05-functions.md` and `07-architecture.md`),
  a runtime dependency; the deferral reason and the eventual
  implementation responsibility (JIT load-time/embedder system-table
  resolution, M3 boundary) are recorded.
- **N-6**: the HC-TYP-19 row now points at the actual trigger location,
  `parser_snapshots.rs` (the `ArrayParameter` identity assertion —
  verified at its current line), not `diag_triggers.rs`.
- **N-7**: the two-dot discrepancy is now recorded in
  `research/notes/m2-implementation.md` (switch-statement bullet), so
  the record's claim of where it lives is accurate.
- The four remaining historical reference annotations were removed from
  production source (`diag/ids.rs` ×2, the `defined` token-accounting
  notes in `lexer/mod.rs`, `parser/mod.rs`, and `parser/ast.rs`); the
  behavior and the recorded decisions are unchanged, and a full-tree
  sweep confirms no reference-compiler annotations remain.

## Verification (executed)

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo check --workspace --all-targets --locked` | clean |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | 0 warnings |
| `cargo test --workspace --locked` (debug) | 329 passed, 0 failed |
| `cargo test --workspace --release --locked` | 329 passed, 0 failed |
| `RUSTDOCFLAGS="-D warnings" cargo doc` (public + private items) | clean |
| `holyc-conformance conformance/holyc --parse-only` | 9 passed, 0 failed |
| `holyc-conformance conformance/sema` | 24 passed, 0 failed, 1 skipped (advisory) |
| `holyc-conformance conformance/selftest` | 3 passed, 0 failed, 1 skipped |
| CLI probes: `extern class Q;` + pointer use (exit 0); `class A { A a[2]; };` (HC-C009, exit 1); deferred `sizeof` (no diagnostic, exit 0); `$$=` i64::MIN (HC-C008, exit 1) | as recorded |
| `scripts/check-final-newline.sh` | ok |
| `../TempleOS`, `../ZealOS`, `research/holyc/` | untouched (`git status` clean) |

M1's recursion/structural-depth guarantees are untouched (the depth and
nesting suites pass unchanged); no new diagnostics were introduced, so
the 74-condition registry and its trigger/deferral matrix stand as
recorded.
