# M1 independent-audit remediation record

**Date:** 2026-12-13
**Audit target:** commit `d2f40e84d8bd86204e175b9ad1e48be2218834e9`
("Make declaration bindings carry their payloads").
**Scope:** resolve every finding (F1–F9) plus the audit's additional
observations from the independent M1 acceptance audit.
**Governing rule (unchanged):** *language compatibility is required;
implementation fidelity is not.* Reference repositories
(`TempleOS`, `ZealOS`, `research/` corpora) were treated as strictly
read-only throughout; no reference source was incorporated.
**State:** all changes are uncommitted working-tree modifications on top of
the audit-target commit, per the task instruction. M2 is **not** started.

---

## F1/F8 — Pushback-aware positioning and complete spans

**Disposition: fixed.**

### Defect

`Lexer::gc` recorded the token-start position from the source stack's
*current read position*. With the single-slot pushback that terminates every
token, the cursor has already moved past the pending character, so every
token that starts with a pushback-served character (the common case) was
recorded at the wrong position — and after a newline (whose read advances
the line counter before the next token is scanned) the error compounded.
Frame pops (`#include` return, `#define` body exhaustion) also misattributed
positions and file identities.

### Correction

- `SourceStack` now tracks, per read:
  - `last_read` — the position of the character most recently returned by
    `read_char` (pushback-served reads report the pushback's recorded
    position; `pushback` records the pushed character's true position with a
    defensive fallback);
  - `drained` — the file/position where the input ended (the last frame's
    end when the stack emptied), so post-drain bookkeeping (the EOF token)
    has an exact location;
  - `last_pop` — the end position of the most recently popped frame, used to
    close spans whose terminator was read from an *outer* frame: a macro-
    expanded or included token's span stays inside the file holding its
    text.
  - `byte_offset_of(file, pos)` — the inverse of position→offset, used by
    the regression tests to round-trip every span back to exact source text.
- `Lexer::gc` records the character's position *after* the read (from
  `last_read`), which is exact for pushback, newline, and post-pop reads
  alike.
- The EOF token spans the drained location; the scan loop's EOF arm routes
  through `eof_token` so mid-scan EOF and end-of-iteration EOF agree.
- `finish` closes cross-frame tokens with the popped frame's recorded end.

### Regression coverage (expected positions established independently)

`crates/holyc-frontend/tests/token_spans.rs` (new, 9 tests). Every expected
position is hand-derived from the source text (columns are 1-based byte
offsets, end exclusive) — never by regenerating a snapshot:

- punctuation adjacency and maximal munch (`a++b`, `x=-1`, `a<<=b`, `p->q`)
  with explicit `prev.end == next.start` adjacency assertions;
- monotonic, non-overlapping coverage across a mixed source, exactly
  gapless when whitespace-free;
- newline/indentation line-column arithmetic; EOF points with and without a
  trailing newline, and for empty input;
- byte-offset round-trip: every token's `[byte_offset_of(start),
  byte_offset_of(end))` slice equals its source text, including a multi-byte
  UTF-8 string literal (columns count bytes, not characters);
- `#define` body expansion: expanded tokens span the `<define …>` frame;
  the token after the expansion resumes correct coordinates in the
  includer;
- `#include` boundaries, including an included file with **no trailing
  newline** (pop mid-token-scan): the token keeps the included file's
  identity and exact span;
- diagnostic identity/condition/severity/span (see F4 below);
- a parser-side span flows from complete token spans (`MissingSemi` at the
  offending token).

### Conformance assertion surface (F8)

- `ParseRun` now carries `diag_spans` (`<line>:<col>` per diagnostic, `-`
  for spanless) and `conformance/README.md`/`conf.rs` gained the optional
  `expect_diag_spans` manifest key (exact ordered span starts; strict
  schema). All five `diag` fixtures (T9, T11, T12, T13, T15) now pin their
  spans; each expected span was hand-verified against the fixture text
  (e.g. T12's array-dimension `[` at 5:14, T15's second-base comma at
  13:12). The T11 note records that the fixture's first missing `;` is the
  do-body terminator (reported at the `while` keyword, 7:10).
- Condition and severity are determined by the diagnostic identity through
  the registry; the registry-consistency tests (unique/dense codes, non-empty
  conditions, clean messages) plus `crates/holyc/tests/diag_messages.rs`
  (every case identity resolves to a non-empty condition and error
  severity; every case carries a span) complete the identity/condition/
  severity/span requirement, as documented in `conformance/README.md`.

## F2 — Function-like vs parenthesized value macros

**Disposition: fixed (decision preserved, discrimination corrected).**

The project decision — reject function-like macros, accept parenthesized
value macros — is unchanged. The discrimination no longer inspects the
(whitespace-trimmed) replacement body, which cannot distinguish
`#define SQ(x) …` from `#define P (x)…`; it now uses **original source
adjacency**: immediately after scanning the name token, the raw character at
the name token's span end decides — `(` adjacent means function-like syntax
(rejected, `HC-D060`, span on the `(`); anything else means a replacement
body. A rejected `#define` now also **does not define** the macro, so the
forbidden form never participates in expansion.

Regression coverage: `crates/holyc-frontend/tests/directives.rs` (new) —
parenthesized numeric `(1+2)`, identifier `(foo)`, and compound `((a) +
(b))` bodies are accepted and expand token-for-token; whitespace-separated
bodies are value macros; function-like forms `SQ(x)`, `P(1+2)`, `V()`,
`SQ((x))` are rejected with the `(`-spanning diagnostic and define nothing.

## F3 — Bounded nesting for recursive paths

**Disposition: fixed.**

Stack-overflow termination is treated as blocking (an availability defect,
not a diagnostic). A conservative implementation limit
`CompilerOptions::max_nesting_depth` (default **128** — the language defines
no bound; deliberately low so legitimate code never approaches it) guards
every recursive descent path:

- **Parser** (`statement`, `expression`, `initializer`, `declaration`
  contexts): statements/blocks, the expression ladder (assign/unary/shift
  wrappers), initializer lists, parameter lists, and class/union bodies
  (anonymous-union nesting);
- **Lexer** (`expression`, `conditional` contexts): constant-expression
  evaluation (assign/unary/shift) and nested conditional-directive dispatch.

Past the limit a new C-class condition **`HC-C006` `nesting too deep in {}
(limit {})`** is recorded with the context and limit as arguments, and the
compile aborts gracefully. Counters are `Cell<usize>` with guard/unguard
wrapper pairs containing no early returns, so depth unwinds on every return
path. The binary-operator levels iterate (not recurse), so long *flat*
expressions use O(1) parser recursion.

**Recursive AST traversal/destruction audit (first pass — corrected in the
second pass):** ~~with parse depth bounded at the limit per nesting axis,
AST depth is bounded by construction, so recursive `Drop`/traversal
recursion is bounded at the same order — no unbounded destruction path
remains for parser-produced trees.~~ **This claim was false.** The
iterative binary/postfix levels build *left-deep* ASTs whose structural
depth grows linearly with an unguarded flat chain, and derived recursive
`Drop` overflowed the stack (reproduced: stack-overflow abort, exit 134,
dbg and release, from ≈100k-term flat sums in debug). The second pass
below adds the actual bound: `CompilerOptions::max_ast_depth` (default
512, `HC-C007`), enforced at expression-construction time. See
*Second pass — AST structural-depth bound*.

Regression coverage: `crates/holyc-frontend/tests/nesting_bounds.rs` (new,
5 tests) — generated cases per guarded context (unary chains, parentheses,
assignment chains, nested blocks, nested initializer lists, anonymous-union
nesting, constant-expression parentheses/unary chains, nested `#if`
directives): depth 32 compiles cleanly on every path (no false positives);
depth 4096 terminates with `HC-C006` carrying context + limit 128; the
auditor's adversarial probes at their original depths (100 000 unary,
20 000 parens/assignment/nested-`#if`, 5 000 unions, 30 000 power) all
terminate gracefully; counters-unwind tests (hundreds of sequential deep
statements/directives) prove no accumulation; flat 5 000-term sums prove no
false positives. **Verified in debug and release** (`cargo test` and
`cargo test --release`, both green). Exact per-path boundary calibration is
deliberately not asserted — counter units per syntactic level are an
implementation detail tests must not freeze.

## F4 — Constant-expression diagnostic identities

**Disposition: fixed.**

- Unknown identifier in `#if`: now `HC-D…` `UndefinedIdentifier` carrying
  the name (was `NotAssignable`), span covering the identifier exactly.
- Unknown `sizeof` subject: now `ExpectedType` carrying the name (was
  `NotAssignable`), span covering the subject exactly. Both use the new
  span-exact emission helper.

While fixing these, a latent defect that made the `sizeof` diagnostic
unreachable in its common form was found and corrected: the paren-counting
loops in `eval_defined`/`eval_sizeof` tested for `LParen` via
`peek_const_op`, which never returns it (parentheses are not constant
operators) — so `#if sizeof(T)` misparsed. The loops now count against the
peeked token directly, and `defined(X)`'s closing-paren accounting ~~matches
the language's paren-counting behavior~~ uses conventional balanced
parentheses — **corrected in the second pass:** the reference actually
requires one *extra* `)` (see *Second pass — `defined()` token-accounting
decision*); the balanced form is a recorded project decision that diverges
from the reference, not a conformance match.

Regression coverage: `token_spans.rs` asserts identity, severity, class,
arguments, and exact spans for both conditions; `nesting_bounds.rs` covers
the corrected paren forms.

## F5 — Removal of the `\$` string-escape extension

**Disposition: fixed.**

The undocumented `\$` extension is removed: `\$` now follows the
unknown-escape behavior — the backslash is preserved and the escaped
character re-enters the scan as ordinary content. The documented `\d`
(dollar) escape is unaffected, and the two are observably distinct.

Regression coverage (golden): `directives.rs` — `"\d"` → `$` (one char, no
backslash) vs `"\$"` → `\$` (two chars) with an explicit `assert_ne`
distinguishing them; other unknown escapes (`\q`, `\k`) behave identically;
all documented escapes (`\\`, `\"`, `\n`, `\r`, `\t`, `\0`, `\xHH`) are
unaffected.

## F6 — Reference-internal names and citations out of production source

**Disposition: completed.**

Method: full reading of the production sources plus targeted sweeps for
reference-internal symbol names (`CCF_*`, `LFSF_*`, `HTT_*`, `TK_*`, `KW_*`,
`PREC_*`, reference function names, `file:line` citations) and quoted
reference fragments — the sweep informed but did not replace the read-through.

Removed/rewritten: `LexFilePop`, `LexFilePush`/`file_idx`, `FileNameAbs`/
`Cd`, `case 0:`, `LexSkipEol`, `sm_done`, `while (TRUE)`, ~~`PREC_*`
references, the quoted `i=i<<4+ch-'0'` fragment~~ (**corrected in the
second pass:** the first pass removed only one of several `PREC_*` doc
citations and only one instance of the quoted fragment; the remainder —
two quoted fragments in `lexer/mod.rs` and eleven `PREC_*` inline doc
citations in `parser/mod.rs` — were removed in the second pass, see
*Second pass — residual reference citations*), the quoted `"Invalid class
at "` message fragment, `Missing ';' at` wording, and `ZealC-audit U5`
pointers replaced by the language fact (`default` is keyword 24).

Preserved per the rule: language explanations, conformance identifiers
(`HC-LEX-*`, `HC-STM-*`), pointers to `research/` documents (the approved
location for historical evidence), `SysTry`/`SysUntry`/`KExcept`/`Load`
(language-surface vocabulary in the diagnostics registry and runtime
boundary constraints), and `TempleOS`/`ZealOS` mentions that state
independence constraints.

## F7 — Doc/registry inconsistencies

**Disposition: fixed (all six, plus the record-wording items).**

1. **Stale M0 status** — `docs/README.md` now records M1 implemented with
   pointers to the implementation, corrective-pass, and this remediation
   record; `docs/04-roadmap.md` no longer claims "nothing is started" and
   the M0 row records the CI workflow as in place (GitHub execution remains
   the standing unexecuted-CI item — not claimed green).
2. **Pointer-star enforcement milestone contradiction** — enforcement via
   `DialectSpec::ptr_stars_num` (4 HolyC / 3 ZealC) is implemented at M1
   (the parser's type-declarator path reads the table; tests exist).
   `docs/04` M2 now records it as landed at M1, M6 covers only the ZealC
   behavior/message deltas, and the `dialect.rs` doc comment no longer
   claims enforcement "lands with M6".
3. **Misleading `dft`/`continue` rejection requirements** — neither is a
   keyword (`default` is keyword 24; there is no `continue` keyword,
   HC-STM-01), so both are ordinary identifiers that must be *accepted as
   such* (`dft:` parses as a label; `continue;` as an expression statement —
   tests already demonstrate this). `docs/03` §5 and the `docs/04` M1 gates
   now classify these as keyword-absence tests, not rejection tests.
4. **`LabelAtGlobalScope` condition wording** — corrected to "label declared
   outside a function body" in the registry.
5. **Duplicate system-symbol conditions** — `ExpectSystemLabel` (language
   code 16) retired as a duplicate of the emitted `ExpectedSystemSymbol`
   (code 57); code 16 is **reserved, never reassigned** (the registry's
   retired-codes documentation and the density test record this). The
   registry is now 62 language + 7 compiler conditions; `docs/04` and the
   corrective-pass record carry the reconciled counts.
6. **Stale conformance CLI milestone wording** — the `holyc-conformance`
   header/usage and `conf.rs` mode message no longer describe the parse lane
   as future or the compiler pipeline as "M2+" (it is M3+); dialect/target
   filtering wording now points at the differential suite (M6). `docs/03`
   §4's "M0 note" now records the M1 status.

**Corrective-record wording** (`research/notes/`): the contradictory
failed-latch bullet ("the language requires" — contradicted by the record's
own Error-propagation section) now says the project's tool contract adopts
the latch; the stale working-tree status claims ("left uncommitted") were
removed from `m1-corrective-pass.md` and `m1-implementation.md` (a record
must not assert transient tree state).

## F9 — JSON diagnostics preserve arguments

**Disposition: fixed.**

- `render_json` emits an `"args"` array (omitted when empty) after
  `message`: each argument is a one-key object (`{"text":…}` / `{"int":…}`)
  in argument order, serialized through the shared escaping helper —
  deterministic, correctly escaped, and lossless versus the human-readable
  form (which appends surplus arguments the same way).
- The CLI gained `--json` (`holyc --parse-only --json <file>`): diagnostics
  as one JSON array on stdout; exit status still reflects severity.
- `ParseRun` carries `diagnostics_json`.

Regression coverage: `diagnostics.rs` — text and integer arguments,
determinism, argument escaping round-trip (quotes/backslash/newline),
`args` omitted when empty, and an end-to-end include-file failure
(`HC-C001` with the resolved target name). `crates/holyc/tests/
diag_messages.rs` — CLI `--json` for an include failure (argument intact,
deterministic reruns) and for the integer-argument `HC-C006` case, plus a
clean-run `[]` with exit 0.

## Additional observations

- **Lexer single-error exception (documented).** The parser latches at the
  first error; the lexer records every condition instance (constant-
  expression errors are recoverable; lexical errors continue past the
  offending literal). `docs/03` §5 now documents this as the deliberate
  exception, with a regression test asserting three ordered diagnostics from
  one run.
- **Char-constant byte order (recorded here; corpus untouched).**
  `research/holyc/02-lexical-grammar.md` §2.7 is internally inconsistent:
  its prose says "first char in the most-significant byte" while its own
  example (`'ABC'` → `0x434241`, matching the `Doc/HolyC.DD` example) shows
  the **first** char in the **least**-significant byte. The reference
  accumulation (`k |= v << shift`, shift increasing left-to-right) and the
  doc example agree: `'ABC'` = `0x434241`, first character in the low byte.
  The implementation packs first-char-low (test-asserted for `'abcd'`), so
  the *correction* relative to the corpus prose is: the "most-significant
  byte" claim is the erroneous half; the value `0x434241` is right. The
  research corpus is not modified (read-only rule); this record is the
  authoritative note.
- **`#help_index` continuation edge case (investigated: was defective;
  fixed).** The reference (`Lex.HC`, `LexExtStr`/help handling) requires the
  `\` **immediately** after the closing quote and consumes a full token per
  continuation. The pre-fix implementation could lose a non-string token
  after `\`. The directive now: concatenates `\`-continued strings (chains
  allowed), re-enters any other token into the stream through the lookahead
  slot (never dropped), and pushes back non-`\` terminators untouched.
  Regression coverage: `directives.rs` (chain concatenation `"a"\ "b"\ "c"`
  → `abc`; `\` + non-string `5` survives as the next token; uncontinued
  strings remain ordinary tokens; the entry records the directive's file).

## Adversarial-probe reproduction (pre-fix → post-fix)

All probes reproduced the pre-fix behavior (stack overflow, exit 134,
debug build) before the correction; each now terminates with the bounded
diagnostic. Covered by `nesting_bounds.rs::auditor_probes_at_original_depths`.

| Probe (depth) | Pre-fix | Post-fix |
|---|---|---|
| unary `- `×100 000 | stack overflow | `HC-C006` "expression" (limit 128) |
| parentheses ×20 000 | stack overflow | `HC-C006` "expression" |
| assignment `x=`×20 000 | stack overflow | `HC-C006` "expression" |
| `union{` nesting ×5 000 in class | stack overflow | `HC-C006` "declaration" |
| `` ` `` ×30 000 chain | stack overflow | graceful syntax rejection |
| nested `#if` ×20 000 | wrong/garbage diagnostic | `HC-C006` (guarded context) |

## Acceptance-suite results (post-fix)

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo test --workspace` (debug) | **227 passed, 0 failed** (baseline at the audit commit: 190) |
| `cargo test --workspace --release` | all suites green (nesting boundary tests verified in both profiles) |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` | clean |
| `holyc-conformance --parse-only conformance/holyc` | **9 passed / 0 failed** (all five `diag` manifests now pin spans) |
| `holyc-conformance conformance/selftest` | 3 passed, 1 skipped (SELFTEST-04 Deferred) |
| CLI checks (`--json`, include failure, nesting) | arguments preserved, deterministic, exit statuses correct |
| `scripts/check-final-newline.sh` | ok (see verification log below) |

## Recorded limitations and open items (no scope expansion)

- `defined(X)` in `#if` where `X` is a `#define`: the subject is expanded
  at scan time, so the check observes the expanded body. This matches the
  reference's observable behavior (its lexer expands the subject the same
  way before the `defined` check); resolving `defined` against the *define*
  table rather than the token stream is an M2 semantics decision, recorded
  here, not changed at M1.
- ~~Parser-side `defined X` (paren-less form) does not consume the token after
  the subject the way the constant-expression evaluator does; the form has
  no corpus usage and changing the parser's token accounting at M1 would
  perturb snapshot artifacts — recorded, deferred.~~ **Resolved in the
  second pass:** the parser lane now matches the constant-expression lane
  (the reference's post-subject consumption); see *Second pass —
  `defined()` token-accounting decision*.
- The T11 fixture omits both the do-body `;` and the trailing `;`; the
  reported diagnostic is the first (do-body terminator). The manifest pins
  the actual span and documents this.
- Per-path exact nesting-limit calibration is intentionally not asserted
  (implementation detail); success-below/past-limit boundaries are
  conservative instead.

---

# Second remediation pass (acceptance-verification follow-up)

**Date:** 2026-12-14
**Target:** the targeted M1 acceptance verification of commit `9a9aa8e`
(this record's first pass). The verification confirmed F1, F2, F4 (core
identities), F5, F7, F8, F9 and all additional observations, and reported
one blocking residual defect (unbounded AST structural depth), two record
corrections (F6 residual citations; the `defined()` paren-accounting
claim), and one latent-invariant observation (stale drained position).
This pass resolves all of them. Changes are uncommitted working-tree
modifications for owner review; M2 is **not** started; the reference
repositories remain strictly read-only (consulted, never modified).

## Second pass — AST structural-depth bound (the blocking residual)

**Defect (confirmed by the verifier, both profiles):** parser recursion
limits do not bound the *structural* depth of iteratively constructed
ASTs. The binary-operator levels and the postfix loop parse iteratively
but build left-deep trees: a 200 000-term flat sum parses in O(1)
recursion and then aborts the process (stack overflow, exit 134) during
derived recursive `Drop`. Reproduced at 100 000 terms (debug) through
5 000 000 (release), and for `x[0]`×1 000 000 and `.m`×200 000 chains;
lldb pinned the crash frames to `core::ptr::drop_glue::<Expr>` ↔
`drop_glue::<Box<Expr>>`.

**Correction:** a separate, conservative implementation limit
`CompilerOptions::max_ast_depth` (default **512**) bounds the structural
depth of expression trees, reported with the new C-class condition
**`HC-C007` `expression structure too deep in {} (limit {})`** (context +
limit arguments), *distinct from* `HC-C006` (parser recursion depth):

- enforced **at construction time** — `Parser::construct` checks the new
  node's depth *before* the node is built, so an over-deep tree never
  exists;
- covers **every expression construction path**: left-associative binary
  levels (`parse_binary_level`), the shift/power level, assignment,
  unary, the postfix loop (calls, casts, subscripts, member access,
  postfix `++`/`--`), implicit-call statements, initializer lists, and
  the `sizeof`/`offset` member-path wrappers;
- tracked **incrementally in O(1) per node** via the `Parser::expr_depth`
  invariant (returned expressions leave their depth in the field; folds
  keep the running left-depth; argument lists leave the maximum element
  depth) — no subtree is ever re-traversed, no quadratic behavior;
- associativity, evaluation order, spans, and semantics are untouched
  within the limit; the limit is a compiler-class implementation
  limitation, never a language rule;
- the default is calibrated against the *heaviest recursive consumer*
  (derived `Clone`/`Debug` in debug builds measure ≈1.6 KiB per level —
  overflow threshold measured between 1 200 and 1 400 levels on a 2 MiB
  stack), keeping 512 levels under the smallest thread stack any
  supported platform guarantees (1 MiB, the Windows main thread — the
  same floor `max_nesting_depth` uses). No custom `Drop`, unsafe code,
  enlarged stacks, or arena migration was introduced.

**Consequence (M2 requirement, recorded in `docs/04-roadmap.md` and the
`parser/ast.rs` `Expr` docs):** every parser-produced tree — and every
tree derived from one — has bounded structural depth, so recursive
destruction, cloning, comparison, formatting, and traversal are
stack-safe up to the limit. The limit is the *only* depth guarantee; M2
consumers must not assume unbounded structural depth and must bound or
iterate their own recursion where embedder-assembled trees can appear.

Regression coverage: `crates/holyc-frontend/tests/ast_depth.rs` (new,
5 tests) — the auditor's crash probes at ≥200 000 terms (binary, shift,
subscript, member; plus a deep call chain) terminate with the bounded
diagnostic; mixed binary+postfix shapes terminate gracefully; below-limit
inputs (400-term sums, 400-link member/subscript chains, 100-deep
initializers) compile cleanly; a 512-deep tree (exactly at the limit)
survives clone, comparison, `Debug` formatting, and destruction **on a
2 MiB-stack thread**; depth does not accumulate across statements.
`nesting_bounds.rs::flat_expressions_are_ast_depth_bounded` replaces the
first pass's `flat_expressions_are_not_nesting` (whose premise — flat
chains unaffected by any bound — was the false claim): below-limit flat
sums are clean, past-limit sums report `HC-C007`, and the
constant-expression lane (no AST) stays clean at 5 000 terms. All probes
verified in **debug and release** (`cargo test` and
`cargo test --release`, both green); the CLI probes (200 000 / 5 000 000
terms, 1M subscript, 200k member) exit 1 with `HC-C007` instantly in both
profiles, and `--json` carries the context and limit arguments.

## Second pass — `defined()` token-accounting decision

**Decision (project, recorded here per AGENTS.md "Restrictions are
classified"):** `defined(X)` in both the expression lane and the
constant-expression lane uses **conventional balanced parentheses** — one
`)` per `(`. This **diverges from the reference**, whose accounting
(TempleOS `Compiler/PrsExp.HC` `PrsUnaryTerm` `KW_DEFINED` case; ZealOS
`Compiler/ParseExp.ZC` same) consumes one additional token after the
subject and therefore requires one extra `)` — the reference rejects
`#if defined(X)` and requires `defined(X))`. The first pass's record
wrongly characterized the implementation as matching "the language's
paren-counting behavior"; that claim is corrected above and in the code
comments. The divergence is deliberate (the reference's accounting is an
apparent off-by-one with no corpus usage in either direction) and is
*recorded as a divergence*, not claimed as conformance.

**Consistency correction:** the parenthesis-free form now consumes the
token after the subject in **both** lanes — the reference behavior — so
the parser lane (`parse_defined`) and the constant-expression evaluator
(`eval_defined`) account tokens identically (the first pass had deferred
this; the deferral is superseded). Semantic resolution of the subject
against the define table remains an M2 decision (unchanged limitation,
recorded above and verified reference-faithful: the reference lexer
expands `#define` bodies at scan time, `CCF_NO_DEFINES` applies only to
`#ifdef`/`#ifndef` subjects).

Regression coverage: `crates/holyc-frontend/tests/defined.rs` (new,
10 tests) — balanced parentheses in both lanes, missing closing
parenthesis (same `MissingRParen` identity in both lanes), surplus
closing parenthesis (graceful, no panic), parenthesis-free
post-subject consumption in both lanes, non-identifier subjects; the
`defined_quirk` unit test updated for the new consumption rule.

## Second pass — residual reference citations

Completed what the first pass's F6 list claimed but had not executed:
the two quoted reference-implementation fragments in
`lexer/mod.rs` (hex/binary accumulation comments) rewritten as language
explanations without the quoted source, and all eleven `PREC_*` inline
doc citations in `parser/mod.rs` replaced with plain precedence-level
descriptions. The precedence *behaviors* and the test inputs exercising
them are unchanged; the actual changed source was re-read before
claiming completion (zero `PREC_` occurrences and zero quoted fragments
remain in production sources).

## Second pass — source-stack hardening

`SourceStack::drained` (the drained input location backing EOF-token
spans) is now cleared by `push_frame`: a stale drain position from a
previous stack generation could in principle surface through
`position_pos()`/`eof_token()` after an embedder push→drain→push
sequence. No reachable defect existed at the first pass (every
`read_char` returning 0 refreshes `drained`; a mid-frame NUL pops the
frame), but the invariant was implicit; it is now explicit. Regression:
`source.rs::drained_cleared_on_push_after_drain` (unit) pins the
clear-and-refresh lifecycle.

## Second-pass acceptance results

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo test --workspace` (debug) | **244 passed, 0 failed** (baseline: 227) |
| `cargo test --workspace --release` | **244 passed, 0 failed** |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` | clean |
| `holyc-conformance --parse-only conformance/holyc` | 9 passed / 0 failed |
| `holyc-conformance conformance/selftest` | 3 passed, 1 skipped (Deferred) |
| CLI crash probes (200k/5M terms, 1M subscript, 200k member) | `HC-C007`, exit 1, instant, both profiles |
| CLI `--json` for `HC-C007` | context + limit arguments preserved, valid JSON |
| `scripts/check-final-newline.sh` | ok |

The registry is now **62 language + 8 compiler** conditions (70 total);
`docs/04-roadmap.md` carries the reconciled counts and the M2
structural-depth requirement.
