# Conformance harness (M0 skeleton + M1 parse lane + M2 semantic lane)

Runner: `cargo run -p holyc --bin holyc-conformance -- [OPTIONS] <manifest-dir>`.
Schema and runner implementation: `crates/holyc/src/conf.rs`.

Options:

- `--report <path>` — write the JSON report artifact to `<path>` (otherwise
  printed to stdout).
- `--filter <substr>` — only run manifests whose ID contains `<substr>`.
- `--parse-only` — enable the in-process `unit`/`diag` kinds (the `docs/03`
  §4 fast lane). Without it those kinds are skipped with an explicit reason;
  the `sema` kind is the inverse — it runs in the default mode and `--parse-only`
  skips it with an explicit reason.
- `-h` / `--help` — usage.

The compiler-driven modes (`--jit`, `--aot`, `--bytes`) are recognized but
refuse to run until their milestone exists; they are never faked.

## Manifest format (M1 subset)

One file per test. TOML-*shaped*, parsed by a purpose-built strict reader —
no TOML dependency at M0 — assessed 2026-12-13 (Q13 resolved): keep the
subset reader while the schema is flat; adopt a maintained TOML crate (with
dependency approval) at the first trigger: nested/array-of-table manifest
values, a second manifest consumer, or a parser bug:

```toml
id          = "T9"                   # required; corpus ID verbatim for real tests
dialect     = "holyC"                # holyC | zealc | both
kind        = "unit"                 # command | unit | diag (M1) | sema (M2); later kinds M3+
targets     = ["any"]                # x86_64 | aarch64 | any
evidence    = "source-derived"       # source-derived | verified
status      = "active"               # active | deferred | advisory
expect_exit = 1                      # expected process/run exit status
source      = "fixtures/t09.hc"      # required for kind = unit|diag (manifest-dir relative)
expect_diag = ["HC-D021"]            # diag: exact ordered IDs; unit: optional
expect_diag_spans = ["10:3"]         # optional: exact ordered `<line>:<col>` span starts (`-` = no span)
command     = ["/bin/echo", "hi"]    # required for kind = "command"
expect_stdout = "hi\n"               # command: optional; escapes \n \r \t \" \\
```

Rules:

- Lines starting with `#` are comments; unknown keys are **errors** (the
  schema is strict on purpose — manifests are conformance artifacts).
- `status = deferred|advisory` manifests are reported but never gate the
  suite (`docs/03` §4).
- `kind = "unit"` runs the source through the lexer + parser in-process and
  asserts the exit-status rule (any error-severity diagnostic ⇒ exit 1). With
  `expect_diag` set, it additionally asserts the exact ordered diagnostic-ID
  list. A clean fixture therefore uses `expect_exit = 0`.
- `kind = "diag"` is the same plus a **required** `expect_diag`; it pins the
  exact diagnostic conditions, IDs and order.
- `kind = "sema"` (M2) runs the source through the lexer + parser + semantic
  analysis in-process under the JIT compile mode (the mode drives
  `#ifaot`/`#ifjit` and the `import`-in-JIT condition; Aot-only conditions are
  covered by the frontend test suite), then asserts the same exit-status rule
  and, via `expect_diag`, the exact ordered diagnostic-ID list (an empty list
  asserts a clean run). Sema runs only on cleanly parsed units: a parse error
  suppresses the semantic pass (recorded project decision).
- `expect_diag_spans` (optional for `unit`/`diag`) pins the exact ordered
  `<line>:<col>` span starts of the diagnostics (`-` for a diagnostic
  without a span) — the span half of the identity/condition/severity/span
  assertion requirement (`docs/03` §5). Diagnostic *condition* and
  *severity* are determined by the diagnostic ID through the registry
  (`crates/holyc-frontend/src/diag/ids.rs`), whose consistency (unique
  codes, non-empty conditions, class/severity mapping) is asserted by the
  frontend test suite.
- `kind = "command"` spawns an external command (harness self-tests).
- The remaining corpus kinds (`run`, `bytes`, `advisory`, `differential`,
  `layout`, `arch-gated`) map to runner modes that arrive with M2+; at M1 they
  are skipped with an explicit reason, never faked.
- Real tests carry corpus IDs verbatim (`T9`, `HC-LEX-01`, …) — traceability
  is the point.

## Test suites

- `selftest/` — infrastructure self-tests (external commands only; they test
  the harness, not the language).
- `holyc/` — HolyC language conformance fixtures (M1 parse lane): `unit`
  acceptance cases (T8, T14, T22, T23) and `diag` rejection cases (T9, T11,
  T12, T13, T15), each fixture citing its requirement ID in a header comment.
  Fixtures are minimal original programs, never OS source.

CI runs both suites:

```sh
cargo run -p holyc --bin holyc-conformance -- --parse-only conformance/selftest --report /tmp/conf-selftest.json
cargo run -p holyc --bin holyc-conformance -- --parse-only conformance/holyc    --report /tmp/conf-holyc.json
```
