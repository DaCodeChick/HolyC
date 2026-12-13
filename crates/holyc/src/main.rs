// SPDX-License-Identifier: AGPL-3.0-only
//! `holyc` binary — CLI driver entry point (M0: surface only).

use std::process::ExitCode;

/// Crate version, reported by `--version`.
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => {
            eprintln!("usage: holyc [OPTIONS] <input.hc|input.zc>");
            eprintln!(
                "the compiler pipeline is not implemented yet (roadmap M1+; see docs/04-roadmap.md)"
            );
            ExitCode::FAILURE
        }
        [flag] if flag == "--version" || flag == "-V" => {
            println!("holyc {VERSION}");
            ExitCode::SUCCESS
        }
        [flag] if flag == "--help" || flag == "-h" => {
            println!("holyc {VERSION} — portable HolyC/ZealC compiler (under construction)");
            println!();
            println!("usage: holyc [OPTIONS] <input.hc|input.zc>");
            println!();
            println!("options:");
            println!("  -V, --version   print version and exit");
            println!("  -h, --help      print this help and exit");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!(
                "holyc: compilation is not implemented yet — no milestone before M1 produces a compiler"
            );
            eprintln!("see docs/04-roadmap.md for the milestone plan");
            ExitCode::FAILURE
        }
    }
}
