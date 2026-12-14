# M1 Implementation Record

**Date:** 2026-12-13 · **Scope:** M1 (Lexer & parser, HolyC) per
`docs/04-roadmap.md`. Parse-only: no semantics, no MIR, no codegen — those
are M2+ and none of their behavior is simulated here.
Evidence classes: **[V]** executed here, **[S]** source/manifest-derived,
**[I]** inference from documented reference behavior, **[P]** project
extension (not reference-faithful), **[U]** unresolved.

---

## 1. What was built

1. **Lexer** (`crates/holyc-frontend/src/lexer/{mod,token,source}.rs`) —
   faithful to `Compiler/Lex.HC` + `LexLib.HC`: char bitmaps, decimal/hex/
   binary literals, char constants (incl. the 0x1F→0x20 rewrite in `gc()`),
   strings with documented escapes and `LexExtStr` adjacent-string
   concatenation, **nested** `/* */` comments (no diagnostic for nesting),
   the `last_was_dot` / `..`-vs-member fidelity, identifier and
   char-constant limits (`HC-D###` lexer C-class), and the full
   `BUILTIN_TYPE_SIZES` table (17 entries).
2. **Directive/conditional layer** — `#define` string/object-like consts
   (no function macros: ID 60 rejection), `#include` with an **injectable
   source-stream stack** (`Lexer::push_source`/`push_str_source`/
   `push_file` + `FileReader`; §13.1 requirement satisfied and used by
   tests), `#if/#ifdef/#ifndef/#else/#elif/#endif` with const-expression
   evaluation and skip-mode `#if UNDEF_SYM` → ID 3, `#assert` (parses and
   consumes the statement; **does not evaluate** — deferred), `#exe`
   deferred (ID 4), `#help_index/#help_file` accepted, `#ifaot/#ifjit`.
   Quirk pinned by test: `#ifMAX` (no space) lexes as `IDENT(ifMAX)`, not a
   directive **[S]** `Lex.HC`.
3. **Parser + AST** (`parser/{mod,ast}.rs`) — recursive descent for the full
   documented grammar with the nonstandard forms: postfix-only casts, no
   ternary, no `continue`, `do..while` trailing `;`, bare-case switch with
   `start:`/`end:` groups, labeled statements, `lock{}`, `asm{}` (parse-only),
   `_extern/_import/_intern`, class/union parsing per `PrsVar.HC`:422–500
   (comma-groups, `$$`, anonymous nested unions), default args incl. empty
   slots, paren-less calls, top-level statements, `sizeof`/`offset`/
   `defined` quirks transcribed exactly (`PrsExp.HC`:936–955), implicit
   Print/PutChars as `Expr::ImplicitCall` (shape only — Print-vs-PutChars
   choice is M2 sema), `= { … }` aggregates as `Expr::InitList` (structure
   only). Precedence ladder (loosest→tightest): assign(right) < `||` < `^^`
   < `&&` < `==`/`!=` < relational < `+`/`-` < `|` < `^` < `&` < `*`/`/`/`%`
   < `<<`/`>>`/`` ` `` (`` ` `` right-assoc) **[S]** corpus appendices,
   verified by tests.
4. **Dialect boundaries** (`dialect.rs`) — `Dialect`, `DialectSpec`,
   `CompileMode {Aot, Jit, ParseOnly(default)}`, `CompilerOptions`;
   `driver::dialect_for_path` selects ZealC for `.zc`/`.ZC`. No premature M6
   behavior: ZealC deltas are spec-shaped but untested until M6 **[P]**.
5. **Frontend CLI** — `holyc --parse-only [--dialect holyC|zealc] <file>`;
   exit rule: any error-severity diagnostic ⇒ exit 1; warnings never gate at
   M1 **[P]**.
6. **Diagnostic catalog** — expanded from the 41/82 M0 seed to **64 IDs, no
   gaps** (continuity checked): trailing-space repairs (18, 36, 39, 41),
   citations corrected to `Asm.HC`, new 42–64 (parse-site messages incl.
   ID 60 function-macro `#define` **[P]**, ID 61 `"Assert Failed "`,
   ID 62–64 `PrsExp.HC` postfix-cast/class/member messages). All cited line
   numbers re-verified against the TempleOS checkout. `Diagnostic` gained
   `original_message` + `Diagnostic::original(...)` for verbatim
   reference strings (incl. trailing-space forms) with render fallback.

## 2. Bugs found and fixed during M1 (recorded because they shaped tests)

1. **`p_diag` off-by-one** — statement/declaration diagnostic constants were
   each +1 versus the verified catalog (e.g. missing-`end` rendered the
   missing-`catch` message). Corrected to: MISSING_END 21, MISSING_CATCH 22,
   BREAK 24, RETURN_NOT_IN_FUN 25, NO_GLOBAL_LABELS 27, NOT_ALLOWED_IN_FUN
   29, NO_ARRAYS_IN_ARGS 30, TOO_MANY_STARS 32, EXPECT_TYPE 34. Permanent
   regression test: `crates/holyc/tests/diag_messages.rs` pins each rendered
   ID **and** its verbatim catalog message together (13 cases) so parser-
   constant/catalog drift cannot recur silently. Rule adopted: the catalog is
   the source of truth; parser constants are validated by test, never
   hand-synced.
2. **`break` inside a bare `switch`** — `parse_switch` never opened a
   breakable scope, so `break` in a loopless switch was rejected (ID 24)
   unless the switch happened to sit inside a loop. Reference only rejects
   `break` outside a loop **or switch** **[S]** `PrsStmt.HC`:1136. Fixed by
   incrementing `loop_depth` after the switch's `{` (decrement on the success
   path only, since `failed` latches).
3. Conformance CLI: `holyc-conformance -- --parse-only` previously died with
   "unexpected argument" (flag pre-scanned but unmatched in the arg loop).
   Fixed in `bin/holyc-conformance.rs`.
4. Class member list parsing rewritten per `PrsVar.HC`:422–500 after the
   snapshot suite exposed gaps (comma-groups at list top, termination on
   `}` **and** `)`, `$$` reg-prefix, anonymous nested `union`, EXPECT_TYPE
   gate).
5. Declaration-vs-expression disambiguation: two adjacent identifiers ⇒
   declaration; `Ident *` / `Ident ( *` ⇒ declaration only when
   `is_type_name` (`BUILTIN_TYPE_SIZES` ∪ plain-kernel types ∪
   unit-declared types). Fixes `a*b<<c;` vs `I64 *p;`.

## 3. Acceptance results (all executed here **[V]**)

| Gate | Result |
|------|--------|
| HC-LEX-01…31 golden token streams (`tests/lex_golden.rs`) | 33 tests pass |
| Parser snapshot suite (`tests/parser_snapshots.rs`) incl. rejection tests (`dft` spelling, bit fields, F32 → ID 35, function-macro `#define` → ID 60, ternary/`continue` absent) | 45 tests pass |
| Corpus smoke (`tests/corpus_smoke.rs`, original rewrites only) | 9/9 pass |
| Diagnostic-message regression (`crates/holyc/tests/diag_messages.rs`) | 13 cases pass |
| Conformance selftest | 3 pass + 1 deferred skip, JSON report |
| Conformance `--parse-only` lane (`conformance/holyc/`) | 9/9 pass (T8, T14, T22, T23 unit; T9, T11, T12, T13, T15 diag) |
| Full workspace | `cargo test --workspace` green at last run (189 passed, 0 failed); fmt + clippy `-D warnings` clean |

M1 gates from the roadmap: **all green**. Final verification run
(`fmt`, `clippy -D warnings`, `test --workspace`, `doc`, final-newline,
cross-target check) is the last step of this milestone; results are recorded
in §6 below once executed.

## 4. Conformance manifests (M1 lane)

Schema additions in `conf.rs` (strict reader; unknown keys still errors):
`source` (manifest-dir-relative fixture) and `expect_diag` (exact ordered
`HC-D###` list). Kinds `unit` (clean-parse acceptance; `expect_diag`
optional) and `diag` (required `expect_diag`) run in-process under
`--parse-only`; all other kinds skip honestly until M2+. Manifests carry
corpus IDs verbatim (T8, T9, T11–T15, T22, T23). CI now runs both the
selftest and the `conformance/holyc` lane.

## 5. Limitations, divergences, corpus corrections

1. **Cross-unit type visibility [I]** — `is_type_name` sees only the current
   unit's declarations; a pointer declaration using a type from another
   translation unit (`Foo *p;` where `Foo` was declared elsewhere) parses as
   multiplication. Reference resolves names globally; closed when sema
   (M2) owns symbol lookup. Prefix-cast rejection deliberately keys off
   `builtin_type_size`, so bare `I64`/`U64`/… (kernel unions,
   `KernelA.HH`:67–105 **[S]**) are not treated as castable primitives —
   documented M1 divergence.
2. **F32/UF32/UF64 rejected** at M1 with ID 35 (HC-TYP-03), matching
   `KernelA.HH`:1575–1110 not-implemented state **[S]**; a unit-local
   `class F32` shadows the rejection (verified).
3. **`#assert` parses but does not evaluate**; `#exe` deferred (ID 4).
   `STR_LEN = 144`; `ExtDft` divergence recorded as **[P]** (plain HC/ZC).
4. **DolDoc (`.DD`) doc-mode deferred** — e.g. `Demo/MsgLoop.HC` is excluded
   from corpus smoke for that reason.
5. **ID 60 (function-macro `#define`)** has no `p_diag` constant because the
   rejection is emitted at lexer directive level (`d_diag`), not a parser
   statement site.
6. **Corpus correction — T15 / HC-TYP-08 [S]**: the corpus fixture spells the
   second base class with `:` (`class C : B : A`), but per the reference that
   form fails earlier (EXPECT_TYPE path) and never reaches the comma check at
   `PrsStmt.HC`:48–49 that raises ID 15 ("Only one base class allowed at this
   time at "). The conformance fixture `conformance/holyc/fixtures/t15-one-
   base.hc` uses the comma form (`class C : A, B`) and the deviation is
   documented in the fixture header. Per the no-corpus-edits rule the corpus
   itself is **not** modified; this note is the correction record.
7. **Deferred-to-M2 semantics** (parsed but not interpreted): implicit
   Print/PutChars target choice, init-list layout, case auto-numbering (T8),
   `break`/`goto` target resolution, switch fall-through, runtime `#assert`.

## 6. Final verification [V]

Executed 2026-12-13 (see milestone handoff for the authoritative run):

- `cargo fmt --all -- --check` — clean
- `cargo clippy --workspace --all-targets -- -D warnings` — clean
- `cargo test --workspace` — 189 passed, 0 failed
- `cargo doc --workspace --no-deps` — clean
- `scripts/check-final-newline.sh` — ok (131 text files)
- Cross-target `cargo check --workspace --target aarch64-unknown-linux-gnu`
  (run on the x86_64 host) — clean; the aarch64→x86_64 direction runs in CI

Changes are intentionally **left uncommitted** per task instruction. M2 is
**not** started.
