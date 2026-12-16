# AGENTS.md

Guidance for agents (and humans) working in this repository.

## Design principles

### Language compatibility, not implementation fidelity

This project is an original, portable HolyC/ZealC compiler written in
idiomatic Rust. It is **not** a source translation, reconstruction, or
implementation clone of the TempleOS or ZealOS compilers. The governing
rule:

> **Language compatibility is required. Implementation fidelity is not.**

We reproduce HolyC/ZealC *observable language behavior* — the nonstandard
syntax, semantics, and diagnostics that real HolyC programs depend on. We do
**not** reproduce the reference *implementation's* internal choices: its
source layout, its C-style data structures, its verbatim message wording, its
numeric token codes, or the accidental limitations of the original compiler
and operating system.

- **Diagnostics are ours.** Message text is original, clear, and
  informative. Production diagnostic code carries no reference file paths,
  line numbers, verbatim reference wording, dialect-specific wording
  replication, or historical whitespace requirements (e.g. a trailing space
  kept only to match a reference string). Stable, externally visible
  diagnostic codes (`HC-D001`, …) are preserved. Historical research and
  reference citations live in `research/` and the supporting docs, not in
  `src/`.
- **Restrictions are classified.** Every rejection is either a *language
  restriction* (HolyC genuinely lacks the construct — no ternary, no
  `continue`, no function-macro `#define`) or a *limitation of this
  implementation* (the reference compiler or OS could not do it). We do not
  inherit a reference-implementation limitation as if it were a language rule
  without an explicit, justified decision.
- **Idiomatic Rust over mechanical translation.** Data structures model *our*
  compiler's requirements: algebraic data types so invalid states are
  unrepresentable, data-carrying enums over parallel payload fields, typed
  identifiers over hand-synced numeric constants.
- **HolyC stays HolyC.** We never normalize HolyC into conventional C; the
  nonstandard forms are the product.
- **Reference repos are read-only.** `TempleOS`, `ZealOS`, and the
  `research/` corpora that quote them are never modified. Corrections to the
  research corpus are recorded in implementation notes, not applied to it.

## Test execution rules

- **30-second idle ceiling.** Any test that idles without a result past
  30 seconds must be reconsidered (the test or the code under test is
  defective — hangs are findings, not noise) or skipped with the reason
  recorded. Never leave a hung test running: kill it, isolate the
  hanging case, and fix or defer it explicitly. When running suites
  locally, wrap them in a watchdog (e.g. a `timeout`-style wrapper) so a
  hang cannot consume the session.

## Formatting rules

### Final newline (repository-wide)

Every non-empty, human-maintained text file **must end with exactly one
newline (LF)**. No trailing blank lines, no CRLF, no missing final newline.

Scope and exclusions:

- **In scope:** all project-owned text files — Markdown, Rust, TOML, YAML,
  shell scripts, dotfiles (`.gitignore`, `.editorconfig`), `LICENSE` texts.
- **Out of scope:** binary files; generated artifacts (`Cargo.lock`,
  `target/`, build outputs); vendored dependencies (including license texts
  copied verbatim from upstream — keep them byte-identical); the immutable
  reference repositories (`TempleOS`, `ZealOS` — read-only, never modified);
  empty files.
- **Preserve intentional internal whitespace.** This rule constrains only
  the end of a file; never reflow, re-indent, or "clean up" content
  (research corpora quote reference sources verbatim — fidelity wins).

Enforcement:

- `.editorconfig` sets `insert_final_newline = true` and `end_of_line = lf`
  for editors.
- CI runs `scripts/check-final-newline.sh` (also runnable locally); it
  checks all git-tracked and untracked-non-ignored files, skipping binaries,
  empty files, and `*.lock`.
