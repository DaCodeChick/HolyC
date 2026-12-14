# M1 corrective pass — decoupling from reference-implementation fidelity

**Date:** 2026-12-13
**Status:** complete — all four areas (diagnostics, idiomatic Rust,
documentation, governance) are done and verified against the current tree.
Changes are **left uncommitted** for review; M2 is **not** started.
**Governing rule:** *language compatibility is required; implementation
fidelity is not.* HolyC/ZealC observable behaviour is preserved exactly; the
implementation is our own idiomatic Rust, not a translation of the reference
compilers. Recorded permanently in `AGENTS.md` (Design principles).

This pass audited the M1 frontend against that rule. Reference repositories
(`TempleOS`, `ZealOS`) and the `research/` corpora stayed read-only;
historical citations and verbatim reference wording live in the research
corpus, not in production source.

---

## 1. Diagnostics redesign — complete

**Before.** Diagnostics were a verbatim-message catalog (`diag/catalog.rs`)
reproducing the reference compilers' wording, punctuation and trailing
whitespace, plus source citations. `Diagnostic` carried an `original_message`
escape hatch and a `DiagnosticId` newtype; each module hand-maintained numeric
constants that had to be kept in sync with the catalog by hand. Rendering took
a `Dialect` parameter to select reference wording.

**After.**

- **Single typed registry.** `diag/ids.rs` defines `DiagId`, a typed enum of
  every diagnostic condition — **69 conditions: 63 language and 6 compiler**
  (static unions reclassified from `HC-D033` to `HC-C033`: an implementation
  limitation, not a language restriction; language code 33 stays reserved, so
  codes never change meaning). A `diagnostics!` table generates `code()`,
  `class()`, `severity()`, `message()`, `condition()`, `formatted()` and
  `ALL` from one place — no hand-synced numeric constants can drift.
- **Own messages.** Every message is original and informative. No reference
  wording, punctuation, trailing whitespace, or source citations remain.
- **Invalid states unrepresentable.** `Diagnostic { id, span, args }`;
  `class()` and `severity()` are *derived from* `id`. The `original_message`
  field, `Diagnostic::original()`, the `DiagnosticId` newtype, and
  `diag/catalog.rs` are deleted.
- **Restrictions are classified.** Each rejection is recorded as either a
  **language restriction** (HolyC genuinely lacks the construct) or an
  **implementation limitation** (not yet implemented here). A reference-
  implementation limitation is never adopted as a language rule without an
  explicit decision.
- **Rendering is dialect-free.** `render_human`/`render_json`/
  `render_json_array` take `(diagnostic, file_names)`; the `Dialect` parameter
  in `diag::render` is gone.
- **Emitters use typed ids.** `Lexer`/`Parser` error helpers take a `DiagId`;
  the per-module constant modules are deleted.
- **Tests assert identity, not wording.** Conformance and regression tests
  check the diagnostic *code, condition, severity and span* for a given source
  construct — never reference message text. `crates/holyc/tests/pins.rs` pins
  `DiagId::ALL`.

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
  whitespace.
- **`docs/04-roadmap.md`** records the pass (69 conditions: 63 language +
  6 compiler; `HC-C033`).

---

## 3. Data-carrying `TokenKind` — complete

`TokenKind` is now data-carrying: `Ident(Box<str>)`, `Str(Box<str>)`,
`I64(i64)`, `F64(f64)`, `CharConst(u64)`, `Punct(Punct)`, plus the
payload-less keyword/operator/EOF variants. `Token` reduces to
`{ kind, span }`, so an `Ident` token without a name — or an `I64` token read
as a string — is unrepresentable. The independent payload fields
(`text`/`int`/`float`), `Token::new` defaults, and the silent-default
accessors (`ident_name()` & friends) are deleted; every consumption site
pattern-matches (`let TokenKind::Ident(name) = &tok.kind else {…}`) or uses
the total `Parser::ident_from`. `dump_name()`/`dump()` output is byte-identical
to before, so all golden token streams are unchanged.

Supporting design (all verified in-tree):

- **Zero-clone peeking.** `Parser::peek_ref(&mut self) -> &Token` replaced the
  cloning `peek()`; `peek2()`/`peek3()` are deleted and every multi-token
  decision is a consume-first + `push_back` rewrite.
- **Total extraction.** `ident_from(&Token) -> Option<Ident>` — no panicking
  accessors; `?` inserted at all 26 call sites.
- **Admission-check-first.** `parse_primary` validates before consuming, so
  error recovery sees the offending token; `parse_sizeof`/`parse_offsetof`/
  `parse_defined` no longer consume their keyword (the caller does).
- **Clone audit.** `try_cast` gates before consuming; `peek_const_op` borrows.
  Remaining `.clone()` calls carry AST ownership (justified).

**Owner decisions applied.** (1) Golden dumps keep the `I64`/`F64` naming —
they are HolyC type names, zero golden churn. (2) Owned token text uses
`Box<str>`, not `Rc<str>`; cloning was reduced by borrowing instead of adding
reference counting, preserving future parallel-compilation compatibility.
(3) `#exe` and const-`offset` stay compiler limitations (`HC-C004`/
`HC-C005`); no new language features introduced.

---

## 4. AST / state / error-propagation audit — complete

`parser/ast.rs` was audited node by node:

- `RegSpec` struct + `RegKeyword` enum collapsed into a single enum
  `RegSpec { None, NoReg, Reg, RegNamed(Ident) }` — invalid combinations
  (e.g. `noreg` + `reg`) are unrepresentable.
- `Stmt::Label` dropped its speculative always-`None` `stmt` field;
  `Switch::value`'s stale optional wording corrected (the header form always
  carries a value).
- All `ast.rs` docs and the module header now describe the AST itself: no
  reference file:line citations, no `TK_*`/`PRS1B_*`/`FSF_*`/`PREC_*` names,
  no `Doc/*.DD` or `Demo/*.HC` references.

State and error propagation were audited next:

- **Lexer state** (`no_defines`, `in_if_expr`, `aborted`, `recoverable`,
  `eval_stop`, `last_was_dot`, …) — every field carries a descriptive doc;
  reference-internal flag names (`CCF_*`, `LFSF_DEFINE`) are gone from docs.
- **Parser state** — nine documented fields (`replay`, `in_fun`, `failed`,
  `loop_depth`, `pending_asm`, `last_span`, `declared_types`, …); the
  `failed` latch is the parse-and-recover semantics the language requires,
  propagated consistently through `Option`-returning methods.
- **Source stack** (`lexer/source.rs`) — the `0x00`-terminates-input sentinel
  is language behaviour and stays; the dangling-frame lookup that could index
  `files[usize::MAX]` was replaced with a total file lookup (a frame whose
  file is unregistered reads as exhausted, never panics).
- Panics remain only in `#[cfg(test)]` test helpers — acceptable per the
  testing contract.

---

## 5. Inline reference-citation cleanup — complete

Every production comment and Rustdoc line was rewritten to describe **our**
implementation. A full-tree census for reference file:line citations,
reference-internal names (`Prs*`, `Lex.HC`, `TK_*`, `KW_*`, `CCF_*`, `HTT_*`,
`FSF_*`, `PRS1B_*`, `ST_U64_REGS`, `KernelA`, `CInit`, `cmp.*`, `char_bmp_*`,
`dual_U16_*`, `lgc_done`, `ExtDft`, `FileExtDot`, `LexExcept`,
`LexIncludeStr`/`LexInStr`, `LexGetChar`, `LexBackupLastChar`, `OptLib`),
`Doc/`/`Demo/` citations and "catalog ID" numeric-code references now returns
**zero hits** across all crates. The "the reference does X" comparison
phrasings were rewritten to state the behaviour or language rule directly.

Preserved as agreed: conformance traceability (`HC-*` diagnostic ids,
`HC-LEX-*`/`HC-TYP-*` condition ids, corpus IDs in test headers and manifest
comments), the project feature IDs used across `docs/` (e.g. F24), and the
`.DD`/`.Z` *file-extension* mentions where they name a language- or
filesystem-level concept rather than citing a reference file. The verbatim
reference wording quoted in the `holy-asm` module doc was paraphrased.

---

## 6. Verification status (final)

Executed against the current tree, all clean:

| Check | Result |
|-------|--------|
| `cargo check --workspace --all-targets` | ok, 0 warnings |
| `cargo test --workspace` | **190 passed, 0 failed** |
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` | clean |
| `cargo run -p holyc --bin holyc-conformance -- --parse-only conformance/holyc` | **9 passed / 0 failed / 0 skipped** |
| `scripts/check-final-newline.sh` | ok (132 text files) |

Changes are **left uncommitted** per the task instruction. M2 is **not**
started.
