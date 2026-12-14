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
expressions are unaffected.

**Recursive AST traversal/destruction audit:** with parse depth bounded at
the limit per nesting axis, AST depth is bounded by construction, so
recursive `Drop`/traversal recursion is bounded at the same order — no
unbounded destruction path remains for parser-produced trees. (Unbounded
*input* no longer reaches the AST at all.)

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
peeked token directly, and `defined(X)`'s closing-paren accounting matches
the language's paren-counting behavior (the token after the subject is the
first closing paren; no extra `)` is required).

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
`Cd`, `case 0:`, `LexSkipEol`, `sm_done`, `while (TRUE)`, `PREC_*`
references, the quoted `i=i<<4+ch-'0'` fragment (the precedence *behavior*
itself is kept as a language explanation), the quoted `"Invalid class at "`
message fragment, `Missing ';' at` wording, and `ZealC-audit U5` pointers
replaced by the language fact (`default` is keyword 24).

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
- Parser-side `defined X` (paren-less form) does not consume the token after
  the subject the way the constant-expression evaluator does; the form has
  no corpus usage and changing the parser's token accounting at M1 would
  perturb snapshot artifacts — recorded, deferred.
- The T11 fixture omits both the do-body `;` and the trailing `;`; the
  reported diagnostic is the first (do-body terminator). The manifest pins
  the actual span and documents this.
- Per-path exact nesting-limit calibration is intentionally not asserted
  (implementation detail); success-below/past-limit boundaries are
  conservative instead.
