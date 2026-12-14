// SPDX-License-Identifier: AGPL-3.0-only
//! `holyc` binary — CLI driver entry point.
//!
//! CLI surface: `--parse-only` runs the lexer + parser fast lane
//! (`docs/03` §4), `--sema` adds M2 semantic analysis, and `--jit`
//! runs the M3 native JIT pipeline (compile + execute, host-service
//! output to stdout, diagnostics to stderr); all render diagnostics
//! (human-readable by default, `--json` for the deterministic JSON
//! form). The AOT/bytes compilation modes stay honestly unavailable
//! until their milestones.

use std::io::Write as _;
use std::process::ExitCode;

use holyc_frontend::dialect::Dialect;

/// Crate version, reported by `--version`.
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn usage(mut out: impl FnMut(&str)) {
    out("usage: holyc [OPTIONS] <input.hc|input.zc>");
    out("");
    out("options:");
    out("  --parse-only        lex + parse only (fast lane)");
    out("  --sema              lex + parse + semantic analysis (M2 lane)");
    out("  --jit               compile + execute via the native JIT (M3 lane)");
    out("  --entry <fn>        --jit entry function (default: top-level init)");
    out("  --json              render diagnostics as a JSON array");
    out("  --dialect <d>       holyC | zealc (default: .zc → zealc, else holyC)");
    out("  -V, --version       print version and exit");
    out("  -h, --help          print this help and exit");
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    let mut parse_only = false;
    let mut semantic = false;
    let mut jit = false;
    let mut entry: Option<String> = None;
    let mut json = false;
    let mut dialect: Option<Dialect> = None;
    let mut input: Option<String> = None;

    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-V" | "--version" => {
                println!("holyc {VERSION}");
                return ExitCode::SUCCESS;
            }
            "-h" | "--help" => {
                usage(|s| println!("{s}"));
                return ExitCode::SUCCESS;
            }
            "--parse-only" => parse_only = true,
            "--sema" => semantic = true,
            "--jit" => jit = true,
            "--entry" => match it.next() {
                Some(name) => entry = Some(name),
                None => {
                    eprintln!("holyc: --entry requires a function name");
                    return ExitCode::FAILURE;
                }
            },
            "--json" => json = true,
            "--dialect" => match it.next().as_deref() {
                Some("holyC") | Some("holyc") => dialect = Some(Dialect::HolyC),
                Some("zealc") | Some("zeal_c") => dialect = Some(Dialect::ZealC),
                Some(other) => {
                    eprintln!("holyc: --dialect must be holyC|zealc, got {other:?}");
                    return ExitCode::FAILURE;
                }
                None => {
                    eprintln!("holyc: --dialect requires a value (holyC|zealc)");
                    return ExitCode::FAILURE;
                }
            },
            other if other.starts_with('-') => {
                eprintln!("holyc: unknown option {other:?}");
                usage(|s| eprintln!("{s}"));
                return ExitCode::FAILURE;
            }
            other => {
                if input.is_some() {
                    eprintln!("holyc: more than one input file");
                    return ExitCode::FAILURE;
                }
                input = Some(other.to_string());
            }
        }
    }

    let Some(input) = input else {
        eprintln!("usage: holyc [OPTIONS] <input.hc|input.zc>");
        eprintln!(
            "the compilation pipeline is not implemented yet (roadmap M1+; see docs/04-roadmap.md)"
        );
        return ExitCode::FAILURE;
    };

    if parse_only && semantic {
        eprintln!("holyc: --parse-only and --sema are mutually exclusive");
        return ExitCode::FAILURE;
    }
    if jit && (parse_only || semantic) {
        eprintln!("holyc: --jit is mutually exclusive with --parse-only/--sema");
        return ExitCode::FAILURE;
    }
    if entry.is_some() && !jit {
        eprintln!("holyc: --entry requires --jit");
        return ExitCode::FAILURE;
    }
    if !parse_only && !semantic && !jit {
        eprintln!(
            "holyc: no compilation mode selected — run --parse-only, --sema or --jit \
             (see docs/04-roadmap.md)"
        );
        return ExitCode::FAILURE;
    }

    let path = std::path::Path::new(&input);
    let dialect = dialect.unwrap_or_else(|| holyc::driver::dialect_for_path(path));
    if jit {
        let Ok(text) = std::fs::read_to_string(path) else {
            eprintln!("holyc: cannot read {input}");
            return ExitCode::FAILURE;
        };
        let run = holyc::exec::exec_str(&input, &text, dialect, entry.as_deref());
        if json {
            println!("{}", run.diagnostics_json);
        } else {
            for d in &run.diagnostics {
                eprintln!("{d}");
            }
            if let Some(fatal) = &run.fatal {
                eprintln!("holyc: fatal: {fatal}");
            }
        }
        // The program's own output rides stdout (the host services were
        // captured during the run); the exit status reflects the run.
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(&run.output);
        return ExitCode::from(run.exit_code() as u8);
    }
    let run = if semantic {
        holyc::driver::sema_file(path, dialect, holyc_frontend::dialect::CompileMode::Jit)
    } else {
        holyc::driver::parse_file(path, dialect)
    };
    let run = match run {
        Some(r) => r,
        None => {
            eprintln!("holyc: cannot read {input}");
            return ExitCode::FAILURE;
        }
    };
    if json {
        // JSON diagnostics on stdout; the exit status still reflects
        // error severity. Arguments are preserved without loss versus the
        // human-readable form (F9).
        println!("{}", run.diagnostics_json);
    } else {
        for d in &run.diagnostics {
            eprintln!("{d}");
        }
    }
    ExitCode::from(run.exit_code() as u8)
}
