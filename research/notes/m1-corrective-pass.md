# M1 corrective pass — decoupling from reference-implementation fidelity

**Date:** 2026-12-13
**Status:** in progress — diagnostics + governance complete and verified; the
`TokenKind` refactor, the AST idiomatic-Rust audit, and the inline-citation
cleanup of production comments remain (design and open decisions in §5–§8).
**Governing rule:** *language compatibility is required; implementation
fidelity is not.* HolyC/ZealC observable behaviour is preserved exactly; the
implementation is our own idiomatic Rust, not a translation of the reference
compilers. Recorded permanently in `AGENTS.md` (Design principles).

This pass audits the M1 frontend against that rule. Reference repositories
(`TempleOS`, `ZealOS`) and the `research/` corpora stay read-only; historical
citations and verbatim reference wording belong in the research corpus, not in
production source.

---

## 1. Diagnostics redesign — complete, verified

**Before.** Diagnostics were a verbatim-message catalog (`diag/catalog.rs`)
reproducing the reference compilers' wording, punctuation and trailing
whitespace, plus source citations. `Diagnostic` carried an `original_message`
escape hatch and a `DiagnosticId` newtype; each module hand-maintained numeric
constants (`lexer::c_diag`, `lexer::d_diag`, `parser::p_diag`) that had to be
kept in sync with the catalog by hand. Rendering took a `Dialect` parameter to
select reference wording.

**After.**

- **Single typed registry.** `diag/ids.rs` defines `DiagId`, a typed enum of
  every diagnostic condition — **69 conditions: 64 language (`HC-D001`…
  `HC-D064`) and 5 compiler (`HC-C001`…`HC-C005`)**. A `diagnostics!` table
  generates `code()`, `class()`, `severity()`, `message()`, `condition()`,
  `formatted()` and `ALL` from one place, so there are **no hand-synced
  numeric constants** that can drift. Codes are stable: a variant's code never
  changes meaning.
- **Own messages.** Every message is original and informative. No reference
  wording, punctuation, trailing whitespace, or source citations remain in
  production source. `message()` and `condition()` carry our text.
- **Invalid states unrepresentable.** `Diagnostic { id, span, args }`;
  `class()` and `severity()` are *derived from* `id`, so a diagnostic can no
  longer pair a language id with a compiler severity. The `original_message`
  field, `Diagnostic::original()`, the `DiagnosticId` newtype, and
  `diag/catalog.rs` are deleted.
- **Restrictions are classified.** Each rejection is recorded as either a
  **language restriction** (HolyC genuinely lacks the construct) or an
  **implementation limitation** (not yet implemented here). A reference-
  implementation limitation is never adopted as a language rule without an
  explicit decision.
- **Rendering is dialect-free.** `render_human`/`render_json`/
  `render_json_array` take `(diagnostic, file_names)`; the `Dialect` parameter
  and the `Dialect` alias in `diag::render` are gone (`Dialect` now lives only
  in `dialect.rs`, where it belongs).
- **Emitters use typed ids.** `Lexer`/`Parser` error helpers take a `DiagId`;
  the per-module constant modules are deleted.
- **Tests assert identity, not wording.** Conformance and regression tests
  check the diagnostic *code, condition, severity and span* for a given source
  construct — never reference message text. `crates/holyc/tests/pins.rs`
  pins `DiagId::ALL`; `diag_messages.rs` and `diagnostics.rs` assert
  identity/severity/render behaviour.

**Verification (executed).** `cargo check --workspace --all-targets`,
`cargo test --workspace` (**189 passed, 0 failed**), `cargo fmt --all -- --check`,
`cargo clippy --workspace --all-targets -- -D warnings`,
`RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, and
`scripts/check-final-newline.sh` (ok, 131 text files) — all clean.

---

## 2. Governance documentation — complete

- **`AGENTS.md`** gains a *Design principles* section: language
  compatibility ≠ implementation fidelity; diagnostics are ours; restrictions
  are classified; idiomatic Rust over mechanical translation; HolyC stays
  HolyC; reference repos are read-only.
- **`docs/01-architecture.md` §9** rewrites the D-class row (stable typed ids +
  `HC-D###` codes, own messages, conformance by identity/condition/severity/
  span), replaces the permissiveness bullet, and adds the "restrictions are
  classified" and single-typed-registry structure bullets.
- **`docs/03-conformance-and-testing.md` §5** requires tests to assert
  diagnostic identity/condition/severity/span and never reference wording or
  whitespace; the exit-status bullet is de-referenced from the reference's
  internal counters.
- **`docs/04-roadmap.md`** records the pass (diagnostics item + an M1
  corrective-pass note).

---

## 3. Parser module documentation — complete

`parser/mod.rs`'s module doc was a line-by-line map onto the reference parser
(`PrsStmt.HC`, `PrsVar.HC`, `PrsExp.HC`, `CInit.HC`, …). It is rewritten to
describe **our** parser: the dispatch funnel, declaration-vs-function rule,
type syntax, the HolyC precedence ladder (a language property, kept), the
`sizeof`/`offset`/`defined` consecutive-paren behaviour, error unwinding, and
the current limitations — with typed `DiagId` references instead of numeric
catalog ids and no reference mapping.

---

## 4. Remaining — data-carrying `TokenKind` (area 2)

**Current state.** `Token { kind, span, text: Option<Box<str>>, int: i64,
float: f64 }` keeps independent payload fields; `Token::new` defaults them, and
accessors such as `ident_name()`/`str_value()` silently substitute defaults for
wrong-kind tokens. ~83 consumption sites read the payload fields directly, and
the lexer mutates a payload field after constructing the token.

**Target design.**

- `TokenKind` becomes data-carrying: `Ident(Rc<str>)`, `Str(Rc<str>)`,
  `Int(i64)`, `CharConst(u64)`, `Float(f64)`, `Punct(Punct)`, plus the
  payload-less keyword/operator/EOF variants. `Token` reduces to
  `{ kind, span }`, so an `Ident` token that carries no name — or an `Int`
  token read as a string — becomes unrepresentable.
- Accessors become total and honest (`ident() -> Option<&str>`, etc.) or the
  call sites pattern-match (`let TokenKind::Ident(name) = &tok.kind else {…}`),
  removing silent-default substitution.
- Lexer construction (~15 sites) moves the payload into the kind; the parser's
  ~62 payload sites are restructured to match/`let-else`. `peek()` already
  clones tokens, so an `Rc<str>` payload keeps cloning cheap.

**Why it is not in this pass.** The refactor is large and subtle (kind checks
are interwoven with payload reads across ~62 parser sites), and it cascades
into the conformance golden token-stream format, whose dump strings are the
asserted artifact. Rushing it uncommitted risks the green tree. It is scoped
here so it can land as one focused, fully-verified change.

**Open decisions (owner).** See §8.

---

## 5. Remaining — AST / idiomatic-Rust audit (area 2)

`parser/ast.rs` (823 lines) and the surrounding declarations have not yet been
audited for: binding modes, register specifications, function signatures,
boolean flag clusters that should be enums/newtypes, and optional fields that
should be algebraic. This is a review-then-refactor pass distinct from the
diagnostics work; it is recorded as remaining rather than attempted partially.

---

## 6. Remaining — inline reference-citation cleanup (area 3)

Module-level docs are addressed (parser, §3). Production **inline comments**
still carry reference citations and "the reference does X" comparisons that
need judgment-based rewriting (not safe to script): roughly **69 in
`parser/mod.rs`, 41 in `parser/ast.rs`, 14 in `lexer/mod.rs`, 7 in
`lexer/token.rs`, 3 in `lexer/source.rs`**, plus a handful in `holyc-mir`,
`diag/span.rs`, `holyc/driver.rs` and the backend crates. Conformance
traceability (`HC-*` ids, corpus IDs in test headers) is preserved; what is
removed is reference file:line citations, reference-internal names
(`TK_*`, `KW_*`, `CCF_*`, `Prs*`, `HTT_*`, `ST_U64_REGS`), numeric token codes,
and implementation comparisons.

---

## 7. Decisions needing owner approval

1. **Golden token-stream naming.** The `lex_golden.rs` dumps assert strings
   like `I64(5)`/`F64(1.5)`, derived from the reference's `TK_I64`/`TK_F64`.
   When `TokenKind` becomes data-carrying, do we (a) keep `I64`/`F64` as our
   own descriptive type names (goldens unchanged), or (b) rename to `INT`/
   `FLOAT` (our names, ~423 golden lines updated)? Option (a) is recommended:
   `I64`/`F64` are HolyC type names, not reference-internal symbols.
2. **String payload representation.** `Rc<str>` (cheap clones for the
   clone-heavy parser; endorsed for single-threaded shared ownership) vs
   `Box<str>` (identical to today's allocation behaviour, no regression).
   `Rc<str>` is recommended.
3. **Restriction-vs-limitation classification.** Confirm the registry's
   current classifications: `#exe` and const-`offset` are **compiler** class
   (`HC-C004`/`HC-C005`, implementation limitations); F32/UF32/UF64 and
   static unions are rejected/deferred as implementation limitations, not
   HolyC language restrictions. If any should be treated as genuine language
   restrictions (or vice versa), that is an owner call.

---

## 8. Verification status (this pass)

Executed 2026-12-13 against the current tree, all clean:

| Check | Result |
|-------|--------|
| `cargo check --workspace --all-targets` | ok |
| `cargo test --workspace` | **189 passed, 0 failed** |
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` | clean |
| `scripts/check-final-newline.sh` | ok (131 text files) |

Changes are **left uncommitted** per the task instruction. M2 is **not**
started.
