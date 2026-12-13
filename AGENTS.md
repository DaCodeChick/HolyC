# AGENTS.md

Guidance for agents (and humans) working in this repository.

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
