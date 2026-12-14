# M2 Implementation Record

**Date:** 2026-12-13 · **Scope:** M2 (Semantic analysis) per
`docs/04-roadmap.md`, starting from M1 @ `cf27b69`. Parse-only behavior is
unchanged; M2 adds an analysis pass that runs **only on cleanly parsed
units** (see §3). No MIR, no codegen, no const-*execution* — those are M3+
and none of their behavior is simulated here.
Evidence classes: **[V]** executed here, **[S]** source/manifest-derived,
**[I]** inference from documented reference behavior, **[P]** project
extension (not reference-faithful), **[U]** unresolved.

---

## 1. What was built

1. **Interned type system** (`crates/holyc-frontend/src/sema/ty.rs`) —
   `TypeId`/`ClassId` interned handles over a `TypeStore` with a dense
   `TypeDef` arena. Variants: `Builtin`, `Ptr`, `Array` (specified or
   unspecified `[]` dimension), `Class`, `FunPtr`, and `Error` (the
   permissive fallback for unresolved shapes — see §4). `BUILTIN_TYPES`
   carries the 17 reference-resident scalar types; plain `I64`/`U64`/`F32`
   are **not** built-ins (they are embedder-declared sub-integer unions —
   `I64i union I64 { … }` in unit prelude) **[S]** `holyc/03`. Pointers
   are `RT_PTR == RT_I64`: 8 bytes, signed **[S]** `holyc/03`. Classes
   intern eagerly (forward references in member lists resolve after
   layout); `Default for TypeId` is a sentinel (`u32::MAX`) so unsets are
   representable but never accidentally valid.
2. **Symbols and scopes** (`sema/symbols.rs`) — `SymId` indices into a
   flat symbol arena; `Scope { parent: Option<usize>, … }` chained to a
   root; lexical lookup walks parent links; `lookup_in_self` supports
   root-only redefinition checks. `Linkage` covers `None`/`Static`/
   `Public`/`Extern`/`Import`/`_Extern`/`_Import`/`_Intern` binding
   shapes; `Intrinsic` enumerates the reference intrinsic family with
   `is_flag_dependent` and parameter signatures in `sema/builtins.rs`.
3. **Built-in constants and intrinsics** (`sema/builtins.rs`) — the five
   float constants (`pi`, `log2_10`, `log2_e`, `log10_2`, `loge_2`; F25,
   gap G6) with reference-derived bit patterns rendered as
   `f64::from_bits` (pattern **[U]** → pinned in tests as the current
   record); `IMPLICIT_PRINT`/`IMPLICIT_PUTCHARS` signatures per
   `PrsCall.HC` implicit-`print` path.
4. **Constant folder** (`sema/constfold.rs`) — `Const::{Int,Float}` with
   `truthy`/`as_int`/`as_float`; wrapping 64-bit integer arithmetic;
   division/modulo by zero and shift counts outside `0..=63` fold to
   `None` rather than trapping (permissive rule — see §4). This folder
   deliberately covers only the *documented constant subset* needed for
   dimensions, case labels, `$$=`, and initializers; the reference's
   arbitrary compile-time **execution** (`LexExpressionI64`) arrives with
   M3's const-eval and subsumes it.
5. **Analyzer** (`sema/check.rs`, ~2.5k lines) — a single-pass analyzer
   over the M1 AST:
   - scopes: block scoping, function-parameter scopes, root scope;
     `no_warn` name scoping ([HC-TYP-19] `no_warn(UndefinedIdentifier)`
     style suppression honored for the identifiers it covers);
   - types: named-type resolution through the scope chain and the class
     index, pointer-star counts, array dimension checking
     ([HC-TYP-12] non-positive explicit dims → `HC-D031`), function-
     pointer declarators, `ClassDecl::pre_type` inline-retype forms
     (`I64i union I64 {…}`, class front-types);
   - layout: packed member layout with explicit `$$=` offsets,
     inheritance offset accumulation, nested-member `sizeof`/`offset`
     multi-level access (`holyc/README` note 1), `lastclass` metadata
     recorded on member info; guards: self/recursive member layout →
     `HC-C009`, layout size overflow → `HC-C008`; unions produce a
     zero-size memberless record plus `HC-C033` (HC-TYP-17/18
     unsupported — recorded implementation limitation);
   - functions: signatures, parameter defaults (incl. non-trailing and
     empty-slot rules), variadics (synthesized `argc: I64i`,
     `argv: I64i[127]` mirroring `PrsDotDotDot`), call arity
     ([HC-D065]), return-value expectations ([HC-D067]/[HC-D068]
     warnings), implicit `print`/`putchars` call paths;
   - linkage: `static`/`public`/`extern`/`import`/`_extern`/`_import`/
     `_intern` with `extern`-then-define fulfillment; JIT-mode
     `import` → `HC-D017`; defining an `import`-declared symbol →
     `HC-D069`;
   - expressions: the value model `Val { ty, konst, lvalue, fun,
     intrinsic, is_type }`; lvalue/addressability checks ([HC-D003/4/5]),
     class member access ([HC-D006/7]), `sizeof`/`offset`/`defined`
     semantic paths ([HC-D008/62]), reinterpret casts (`x(Type)`
     call-syntax reinterpretation), postfix `++`/`--`, assignment and
     compound-assignment folding;
   - statements: label tables with duplicate detection ([HC-D026]),
     switch case collection with per-case spans, duplicate case
     detection ([HC-D020]), switch range protocol ([HC-D019]: clamp
     `0<lo<=16 → 0`, then require `0 < hi-lo+1 <= 0xFFFF`), goto label
     resolution ([HC-D028]);
   - top-level statements collected into a synthetic init block (F19)
     with program-duration variable lifetimes (no unused-local warnings
     there — function bodies only).
6. **Query surface** — `Analysis` exposes `type_store`, `functions`,
   `globals`, `externs`, `init`, `class`, `class_size`, `sizeof_path`,
   `offset_path`, `render_type`, `find_member` (base-chain walk) for
   embedders and later milestones; the driver snapshots diagnostics only
   (§3).
7. **Registry growth** (`diag/ids.rs`) — retired `HC-D009` (duplicate of
   emitted `HC-D062`; code 9 reserved), added `CallArgumentCount`
   (HC-D065, E), `UnusedLocalVariable` (66, W), `MissingReturnValue`
   (67, W), `UnnecessaryReturnValue` (68, W), `DefineImportedSymbol`
   (69, E), `ClassLayoutOverflow` (HC-C008), `RecursiveClassLayout`
   (HC-C009); broadened conditions of `NotAClass` (6) and
   `UndefinedIdentifier` (58). Registry now **76 conditions** (66
   Language + 10 Compiler); reserved language codes `[9, 16, 33]` pinned
   by registry tests.
8. **Driver/CLI** (`crates/holyc/`) — `--sema` flag (mutually exclusive
   with `--parse-only`): lex + parse + analyze; sema is **skipped when
   any error-severity diagnostic already exists** (parser latches at its
   first error; analyzing a partial tree would cascade — recorded project
   decision **[P]**). Exit status: any error-severity diagnostic ⇒ 1,
   warnings alone ⇒ 0 (unchanged rule, now fed by sema diagnostics).
9. **Conformance runner** (`holyc/src/conf.rs`) — new `kind = "sema"`
   lane: JIT-mode `CompileMode`, exact comparison of diagnostic codes
   (and optionally spans) plus exit status; empty `expect_diag` asserts a
   clean run; the lane is refused under `--parse-only` with an explicit
   reason.
10. **Parser fix** — inline `class`/`union` retype with no trailing
    variable list (`I64i union I64 { I64i i64; };`) previously produced
    `HC-D047` and dropped the unit; `parse_decl` now breaks out of the
    declarator loop after `parse_class` and moves `cd.tail_vars` into the
    declaration output. Found by writing the ZealC differential seeds.

## 2. Semantics decisions (recorded)

- **Sema runs only on cleanly parsed units.** The parser latches at first
  error; a partial tree contains synthesized nodes whose "type errors"
  would be noise, not fidelity. **[P]**
- **`TypeDef::Error` is permissive, never loud.** Unresolved names yield
  `Error`; the diagnostic records the problem once, and every consumer
  (`check_lvalue`, `SizeUndefined`, `member_size`) skips `Error` so it
  never double-reports. Matches the reference's permissive
  reinterpret-then-continue posture (`holyc/11`).
- **Class names namespace separately** from functions/variables — a
  function, class, and variable may share a name without `Redefinition`
  (the reference's hash tables are per-kind **[S]** `PrsVar.HC`).
- **Built-in shadowing is silent**: a unit-declared float constant,
  intrinsic, or class overwrites its built-in without a diagnostic
  (reference `MakeHashTable` overwrite semantics **[I]**).
- **Unresolved identifiers in expressions** → `IllegalForwardRef`
  (HC-D012), matching `PrsExp.HC:839` "Illegal fwd ref" **[S]**.
- **The constant folder is a subset, not an execution engine.** Non-
  foldable dimensions stay unspecified `[]`, non-constant case labels are
  skipped from duplicate checks, non-constant `$$=` values are ignored,
  non-constant global initializers are permissive-silent. M3 const-eval
  subsumes the folder with real execution **[P]**.
- **Integer folding wraps; `/`, `%` by zero and shifts outside `0..=63`
  fold to `None`** (the reference traps at execution time; M2 has no
  execution, so the fold abstains rather than inventing a trap value).
- **Unused-local warnings fire only inside function bodies**; init-block
  variables live for the program's duration (F19).
- **Union layout is unsupported at M2** (HC-TYP-17/18): record exists
  with zero size, `HC-C033` diagnostic marks the limitation; member
  access into unions is therefore permissive-`Error` downstream.
- **Message text is not conformance surface.** All gates assert stable
  `HC-D###`/`HC-C###` identities, conditions, arguments, spans, and exit
  status — never wording (`AGENTS.md` design principles).

## 3. Exit-status and diagnostic plumbing

Sema diagnostics are emitted through the lexer's diagnostic collector
(`lx.push_diagnostic`), so lexer, parser, and sema diagnostics share one
emission order and one exit-status count. The driver snapshots the
parser result before running sema (avoiding a double borrow of the
lexer) and gates sema on error-free parse output.

## 4. Limitations and divergences (honest ledger)

- **Union layout** unsupported (HC-TYP-17/18) → `HC-C033`.
- **Recursive/self-referential class layout** → `HC-C009` (reference
  loops or corrupts; guard is a recorded implementation limitation, not a
  language rule).
- **Layout size overflow** → `HC-C008` (same status).
- **Constant subset only** — no `LexExpressionI64`-style compile-time
  execution (M3); fold abstentions per §2.
- **Float constant bit patterns** are the recorded derivation **[U→S]**;
  pinned by unit tests so accidental drift fails loudly.
- **`i4` register-retention advisory** (`holyc/11`) is an execution-level
  concern; not observable at M2, no test claims otherwise.
- **Sema stack safety** relies on the M1 structural-depth invariants
  (`max_ast_depth` 512, `max_nesting_depth` 128); the accounting is
  independent of the parser's guarded recursion (sema does a plain match
  per node, no clones, no derived recursion) and is documented under "Stack
  safety" in `sema/mod.rs`. Embedder-assembled unbounded trees remain the
  embedder's bound responsibility.

## 5. Tests and gates (M2 lane)

- `crates/holyc-frontend/tests/sema.rs` — 31 integration tests covering
  HC-TYP-01/08/09/11/12/14/15/16/17/18/19/22, HC-FUN-03/04/09/12/13/14/
  16/17/21/22, HC-EXP-12/13/16, HC-STM-04/06, HC-ERR-01/02, F19,
  implicit-call paths, float constants, the recursive-class guard, and
  diagnostic argument pinning. Layout goldens:
  `class A { U8 a; I64i b; U8 c; }` → size 10, `b`@1, `c`@9;
  `$$=`-chained class → `a`@0, `b`@4, `c`@1, size 5; single inheritance
  → B=1, C=9 (`y`@1); nested member offset `d.c.y`@1, D=9.
- `crates/holyc/tests/sema_driver.rs` — 6 end-to-end tests: warnings exit
  0, errors exit 1, clean unit, parse-error suppresses sema, import-JIT
  lane, CLI `--sema --json` (argument preservation, refused flag combo).
- `conformance/sema/` — 20 manifests + fixtures: HC-C009, HC-ERR-01/02,
  HC-EXP-12/13/16, HC-FUN-03/12/14/21, HC-STM-04/06, HC-TYP-09/11/12/14/
  17/19, ZC-DIFF-01/02 (differential seeds — full ZealC differential
  coverage remains M6). All 20 pass in JIT mode.
- Every catalogued condition applicable to M2 has ≥1 genuine trigger
  test (per the roadmap gate); parse-site conditions keep their M1
  triggers.

## 6. Documentation corrections applied in this milestone

- `docs/04-roadmap.md`: `max_ast_depth` default corrected 4096 → **512**
  (the shipped value, `dialect.rs`); M2 gate wording now asserts
  diagnostic *identity* instead of the obsolete "exact documented message
  prefixes"; the historical "82-condition" figure is reconciled against
  the emitted 76-condition registry (66 Language + 10 Compiler; retired
  codes 9/16/33 reserved).
- `docs/01-architecture.md`: same registry-count reconciliation in the
  pipeline diagram and the dialect-delta table.
- `docs/03-conformance-and-testing.md`: registry-count wording and the
  new `sema` test-kind row.
- `conformance/README.md`: `kind = "sema"` lane documentation incl.
  `--parse-only` inverse gating.

## 7. Final verification [V]

All executed on this tree before sign-off (M2 changes left uncommitted):

- `cargo fmt --all -- --check` — clean
- `cargo check --workspace --all-targets --locked` — clean
- `cargo test --workspace --locked` — all suites green (incl. the 31 + 6
  new M2 suites)
- `cargo test --workspace --release --locked` — all suites green
- `cargo clippy --workspace --all-targets --locked -- -D warnings` —
  clean (one scoped, justified `#[allow(clippy::large_enum_variant)]` on
  `ClassMember`; boxing the 320-byte `Var(Param)` variant buys nothing at
  member-list sizes)
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` —
  clean
- `holyc-conformance` lanes: `holyc` (parse-only) 9/9, `sema` 20/20,
  `selftest` 3 pass / 1 skipped
- `scripts/check-final-newline.sh` — ok
- No edits under `research/holyc/` or the reference checkouts; M3 work
  not started.
