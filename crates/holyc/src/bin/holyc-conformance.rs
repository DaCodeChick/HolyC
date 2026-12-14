// SPDX-License-Identifier: AGPL-3.0-only
//! `holyc-conformance` — conformance harness runner.
//!
//! Modes and schema: `crates/holyc/src/conf.rs` and
//! `conformance/README.md`. The `command`/`unit`/`diag` kinds and ID
//! filtering are real; the compiler-driven modes (`--jit`, `--aot`,
//! `--bytes`) exit with an explicit error rather than faking results until
//! the compiler pipeline lands.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    // The `--parse-only` fast lane (unit/diag kinds) is real from M1; the
    // remaining compiler-driven modes stay honestly refused until they exist.
    let mut parse_only = false;
    for mode in ["--jit", "--aot", "--bytes"] {
        if args.iter().any(|a| a == mode) {
            eprintln!(
                "holyc-conformance: mode {mode} requires the compiler pipeline (roadmap M3+); it is not faked"
            );
            return ExitCode::FAILURE;
        }
    }
    if args.iter().any(|a| a == "--parse-only") {
        parse_only = true;
    }

    let mut dir = None;
    let mut report = None;
    let mut filter = None;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--report" => report = it.next(),
            "--filter" => filter = it.next(),
            "--parse-only" => parse_only = true,
            "--dialect" | "--target" => {
                // Accepted for schema completeness; dialect/target filtering
                // arrives with the differential suite (M6), and skipping
                // everything silently would be worse than refusing.
                eprintln!(
                    "holyc-conformance: {a} filtering arrives with the differential suite (M6)"
                );
                return ExitCode::FAILURE;
            }
            "-h" | "--help" => {
                println!("usage: holyc-conformance [OPTIONS] <manifest-dir>");
                println!();
                println!("options:");
                println!("  --report <path>   write the JSON report artifact to <path>");
                println!("  --filter <substr> only run manifests whose ID contains <substr>");
                println!("  --parse-only      run unit/diag manifests in-process (M1 fast lane)");
                println!();
                println!(
                    "runs every *.toml manifest in <manifest-dir> (see conformance/README.md)"
                );
                return ExitCode::SUCCESS;
            }
            other => {
                if dir.is_none() && !other.starts_with('-') {
                    dir = Some(other.to_string());
                } else {
                    eprintln!("holyc-conformance: unexpected argument {other:?}");
                    return ExitCode::FAILURE;
                }
            }
        }
    }

    let Some(dir) = dir else {
        eprintln!("holyc-conformance: a manifest directory is required");
        return ExitCode::FAILURE;
    };

    let lines = holyc::conf::run_dir(std::path::Path::new(&dir), filter.as_deref(), parse_only);
    let json = holyc::conf::report_json(&lines);

    for l in &lines {
        let tag = match &l.outcome {
            holyc::conf::Outcome::Pass => "pass".to_string(),
            holyc::conf::Outcome::Fail(fs) => format!("FAIL: {}", fs.join("; ")),
            holyc::conf::Outcome::Skipped(w) => format!("skip ({w})"),
        };
        println!("[{tag}] {}", l.id);
    }
    if let Some(path) = report {
        if let Err(e) = std::fs::write(&path, json + "\n") {
            eprintln!("holyc-conformance: writing report: {e}");
            return ExitCode::FAILURE;
        }
        println!("report: {path}");
    } else {
        println!("{json}");
    }

    let failed = lines
        .iter()
        .any(|l| matches!(l.outcome, holyc::conf::Outcome::Fail(_)));
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
