# Conformance harness (M0 skeleton)

Runner: `cargo run -p holyc --bin holyc-conformance -- <manifest-dir> [--report out.json] [--filter SUBSTR]`.
Schema and runner implementation: `crates/holyc/src/conf.rs`.

## Manifest format (M0 subset)

One file per test. TOML-*shaped*, parsed by a purpose-built strict reader —
no TOML dependency at M0 — assessed 2026-12-13 (Q13 resolved): keep the
subset reader while the schema is flat; adopt a maintained TOML crate (with
dependency approval) at the first trigger: nested/array-of-table manifest
values, a second manifest consumer, or a parser bug:

```toml
id          = "SELFTEST-01"        # required; corpus ID verbatim for real tests
dialect     = "holyC"              # holyC | zealc | both
kind        = "command"            # M0 executes kind = "command" only
targets     = ["any"]              # x86_64 | aarch64 | any
evidence    = "source-derived"     # source-derived | verified
status      = "active"             # active | deferred | advisory
command     = ["/bin/echo", "hi"]  # required for kind = "command"
expect_exit = 0
expect_stdout = "hi\n"             # optional; escapes: \n \r \t \" \\
```

Rules:

- Lines starting with `#` are comments; unknown keys are **errors** (the
  schema is strict on purpose — manifests are conformance artifacts).
- `status = deferred|advisory` manifests are reported but never gate the
  suite (`docs/03` §4).
- Corpus test kinds (`unit`, `diag`, `run`, `bytes`, `differential`,
  `layout`, `arch-gated`) map to compiler-driven runner modes that arrive
  with M1+; at M0 they are skipped with an explicit reason, never faked.
- Real tests carry corpus IDs verbatim (`HC-LEX-01`, `T1`, …) —
  traceability is the point. Migrated fixtures start at their milestones.

## Self-tests

`selftest/` holds infrastructure self-tests (external commands only — they
test the harness, not the language). CI runs:

```sh
cargo run -p holyc --bin holyc-conformance -- conformance/selftest --report /tmp/conf-report.json
```
