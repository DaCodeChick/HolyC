// SPDX-License-Identifier: AGPL-3.0-only
//! The M3 in-process JIT execution session.
//!
//! The full pipeline in one place: lex + parse → semantic analysis →
//! compile-time evaluation → MIR lowering (diagnostics forwarded into
//! the lexer's collector, keeping one emission-ordered stream) → MIR
//! verification → Cranelift lowering → JIT finalize → entry call. The
//! host services (`Print`, `PutChars`, `pow`) are embedder-provided
//! (architecture §6.2 Layer 3): this crate supplies the minimal
//! M3 implementations, capturing output into a per-thread buffer the
//! conformance harness reads back.
//!
//! # Entry points
//!
//! HolyC has no `main()` (F19): the driver executes the synthetic
//! [`holyc_mir::lower::INIT_FUNC_NAME`] after successful compilation;
//! the conformance lane may name a test entry (e.g. `T1`) instead. The
//! entry must be `U0 f()` — anything else is a controlled failure,
//! never a mis-typed call.
//!
//! # Known M3 limitations (recorded)
//!
//! - `Print`'s formatter is minimal (`%d %i %u %x %X %f %s %c %%`);
//!   full BELL-format conformance lands with the runtime milestone.
//! - The JIT session does not set `is_pic`: `cranelift-jit` 0.138
//!   rejects it off x86-64 (verified in the 0.138.1 source — the JIT
//!   resolves everything through its symbol table, so PIC is not
//!   required here); AOT may need it.
//! - `preserve_frame_pointers = true` is set (the frame-chain contract
//!   the `$rbp` intrinsic family will observe), and the minimum
//!   function alignment is raised to 16 (the M0-verified alignment
//!   fact).

use std::cell::RefCell;

use holyc_codegen::codegen::{CodegenError, lower_module};
use holyc_codegen::target::TargetInfo;
use holyc_frontend::dialect::{CompileMode, Dialect};
use holyc_frontend::lexer::Lexer;
use holyc_frontend::parser::Parser;
use holyc_frontend::sema;

/// The JIT machine-scope flags (recorded M3 decisions; see the module
/// docs for the `is_pic` deviation).
const JIT_FLAGS: &[(&str, &str)] = &[
    ("preserve_frame_pointers", "true"),
    ("log2_min_function_alignment", "4"),
];

thread_local! {
    /// The exec session's captured output (the harness reads it back
    /// after the entry call; the shims run on the calling thread).
    static EXEC_OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Outcome of one execution run.
#[derive(Debug)]
pub struct ExecRun {
    /// Rendered diagnostic lines in emission order.
    pub diagnostics: Vec<String>,
    /// Diagnostic IDs (`HC-XXX###` form) in emission order.
    pub diag_ids: Vec<String>,
    /// Diagnostic locations (`<line>:<col>`); `-` without a span.
    pub diag_spans: Vec<String>,
    /// The diagnostics as one deterministic JSON array.
    pub diagnostics_json: String,
    /// Count of error-severity diagnostics.
    pub errors: usize,
    /// Count of warning-severity diagnostics.
    pub warnings: usize,
    /// Captured `Print`/`PutChars` output (empty when the run stopped
    /// before execution).
    pub output: Vec<u8>,
    /// A pipeline failure that is not a source diagnostic (MIR
    /// verification, codegen, or the entry contract) — rendered text;
    /// it fails the run.
    pub fatal: Option<String>,
}

impl ExecRun {
    /// Process exit status: 1 when any error diagnostic or a fatal
    /// pipeline failure occurred, 0 otherwise.
    #[must_use]
    pub const fn exit_code(&self) -> i32 {
        if self.errors > 0 || self.fatal.is_some() {
            1
        } else {
            0
        }
    }
}

/// Compiles and executes `text` in-process.
///
/// `entry` names the function to call (e.g. a `T1`-style test entry);
/// `None` runs the synthetic top-level init (F19). Diagnostics stop the
/// pipeline at the first stage that produces errors; a run that reaches
/// codegen with only warnings executes.
#[must_use]
pub fn exec_str(name: &str, text: &str, dialect: Dialect, entry: Option<&str>) -> ExecRun {
    let mut run = exec_inner(name, text, dialect, entry);
    // Capture whatever the shims recorded (even after a trap-free run
    // whose output was partially produced).
    run.output = EXEC_OUT.with(|o| std::mem::take(&mut *o.borrow_mut()));
    run
}

/// The pipeline itself (output capture is layered on by the caller).
fn exec_inner(name: &str, text: &str, dialect: Dialect, entry: Option<&str>) -> ExecRun {
    let mut fatal: Option<String> = None;
    let opts = holyc_frontend::dialect::CompilerOptions::new(dialect, CompileMode::Jit);
    let mut lx = Lexer::new(opts);
    lx.push_str_source(name, text);

    // 1. Parse (sema only on cleanly parsed units — recorded decision).
    {
        let mut p = Parser::new(&mut lx);
        let unit = p.parse_unit();
        if lx.error_count() == 0 {
            // 2. Semantic analysis.
            let mut analysis = sema::analyze(&unit, &mut lx);
            if lx.error_count() == 0 {
                // 3. Compile-time evaluation.
                let results = holyc_mir::const_eval::run(&mut analysis);
                // 4. MIR lowering (diagnostics → the same stream).
                let module = holyc_mir::lower::lower(&mut analysis, &results, &mut |d| {
                    lx.push_diagnostic(d)
                });
                if lx.error_count() == 0 {
                    // 5. Verify, 6. codegen, 7. execute.
                    fatal = run_jit(&module, entry).err();
                }
            }
        }
    }

    let mut out = finish(&mut lx);
    out.fatal = fatal;
    out
}

/// Verifies, lowers to Cranelift, finalizes, and calls the entry.
///
/// Returns `None` on success or `Some(rendered text)` for a controlled
/// failure (a diagnostic identity for source-shape problems does not
/// exist at this layer; the text names the construct).
fn run_jit(module: &holyc_mir::ir::Module, entry: Option<&str>) -> Result<(), String> {
    // 5. MIR verification (a verifier breach is a compiler bug, not a
    //    user diagnostic — it fails the run with its text).
    let problems = holyc_mir::verify::verify(module);
    if !problems.is_empty() {
        return Err(format!(
            "MIR verification failed: {}",
            problems
                .iter()
                .map(|e| format!("{e:?}"))
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }

    // 6. Codegen into a fresh JIT module with the host services.
    let Some(target) = host_target() else {
        return Err("the host target is not recognizable for a JIT session".to_string());
    };
    let mut builder =
        cranelift_jit::JITBuilder::with_flags(JIT_FLAGS, cranelift_module::default_libcall_names())
            .map_err(|e| format!("JIT builder: {e}"))?;
    builder.symbol("Print", host_print as *const u8);
    builder.symbol("PutChars", host_putchars as *const u8);
    builder.symbol("pow", host_pow as *const u8);
    let mut jit = cranelift_jit::JITModule::new(builder);
    let lowered = lower_module(module, &mut jit, &target)
        .map_err(|e: CodegenError| format!("codegen: {e}"))?;
    jit.finalize_definitions()
        .map_err(|e| format!("JIT finalize: {e}"))?;

    // 7. The entry contract: `U0 f()` — checked against the MIR, then
    //    called through its finalized address.
    let entry_name = entry.unwrap_or(holyc_mir::lower::INIT_FUNC_NAME);
    let Some(&mir_fid) = module.functions_by_name.get(entry_name) else {
        return Err(format!(
            "entry '{entry_name}' is not defined in this translation unit"
        ));
    };
    let f = &module.functions[mir_fid.index() as usize];
    if !f.params.is_empty() || !matches!(module.types.get(f.ret), holyc_mir::ty::MirType::Void) {
        return Err(format!(
            "entry '{entry_name}' must be `U0 {entry_name}()` (got parameters or a value return)"
        ));
    }
    // The lowered declarations are index-aligned with the MIR
    // functions by construction (one declaration per MIR function).
    let Some(&cl_fid) = lowered.functions.get(mir_fid.index() as usize) else {
        return Err("function identity lost between lowering and finalize".to_string());
    };
    let addr = jit.get_finalized_function(cl_fid);
    // SAFETY: the address is the finalized machine code of a function
    // declared `U0 f()` in this very module (contract checked above);
    // it was just finalized by `finalize_definitions`, and the JIT
    // memory stays alive for the duration of this call.
    // SAFETY: the transmute itself is the unsafe step (a raw code
    // address to a callable fn pointer), justified above.
    let entry_fn: extern "C" fn() = unsafe { std::mem::transmute(addr) };
    entry_fn();
    Ok(())
}

/// The host [`TargetInfo`] for the JIT session (the triple is derived
/// from the compile-time host facts; an unrecognized OS is a controlled
/// failure).
fn host_target() -> Option<TargetInfo> {
    let arch = std::env::consts::ARCH;
    let triple = match std::env::consts::OS {
        "macos" => format!("{arch}-apple-darwin"),
        "linux" => format!("{arch}-unknown-linux-gnu"),
        "windows" => format!("{arch}-pc-windows-msvc"),
        _ => return None,
    };
    TargetInfo::parse(&triple).ok()
}

// ---------------------------------------------------------------------------
// The M3 host services (embedder-provided; architecture §6.2 Layer 3)
// ---------------------------------------------------------------------------

/// The next argument word (0 past the end — a short vector prints
/// zeros rather than reading out of bounds).
fn arg_word(argv: *const i64, argc: i64, i: i64) -> i64 {
    if i < argc {
        // SAFETY: the caller upholds the argv contract (a readable
        // word array of `argc` entries); the bounds check above keeps
        // the read inside it.
        unsafe { *argv.add(i as usize) }
    } else {
        0
    }
}

/// `Print(format, ...)`: the minimal M3 formatter over the uniform
/// variadic wire (declared format position, then the hidden
/// `(argc, argv)` pair — the vector carries every argument, the format
/// included). Supports `%d %i %u %x %X %f %s %c` and `%%`; anything
/// else passes through literally. (Full BELL-format conformance is a
/// later milestone — recorded.)
///
/// # Safety
///
/// The JIT calls this with the declared wire shape
/// `(i64 fmt, i64 argc, ptr argv)`; `argv` must be a readable array of
/// at least `argc` words (the caller-materialized vector guarantees
/// it), and word 0 must be a readable NUL-terminated format string.
unsafe extern "C" fn host_print(_format: i64, argc: i64, argv: *const i64) {
    if argc < 1 || argv.is_null() {
        return;
    }
    // SAFETY (contract above): reading the format string from word 0.
    let fmt_word = unsafe { *argv };
    let mut bytes: Vec<u8> = Vec::new();
    if fmt_word != 0 {
        // SAFETY (contract above): the word is a readable C string.
        let fmt = fmt_word as usize as *const u8;
        unsafe {
            let mut i = 0isize;
            while i < 1 << 20 {
                let b = *fmt.add(i as usize);
                if b == 0 {
                    break;
                }
                bytes.push(b);
                i += 1;
            }
        }
    }
    EXEC_OUT.with(|o| {
        let mut guard = o.borrow_mut();
        let out = &mut *guard;
        let mut argi = 1i64;
        let mut it = 0;
        while it < bytes.len() {
            let b = bytes[it];
            it += 1;
            if b != b'%' {
                out.push(b);
                continue;
            }
            if it >= bytes.len() {
                out.push(b'%');
                break;
            }
            let spec = bytes[it];
            it += 1;
            match spec {
                b'd' | b'i' => {
                    let w = arg_word(argv, argc, argi);
                    argi += 1;
                    write_i64(out, w);
                }
                b'u' => {
                    let w = arg_word(argv, argc, argi) as u64;
                    argi += 1;
                    write_u64(out, w);
                }
                b'x' | b'X' => {
                    let w = arg_word(argv, argc, argi) as u64;
                    argi += 1;
                    write_hex(out, w, spec == b'X');
                }
                b'f' => {
                    let w = arg_word(argv, argc, argi);
                    argi += 1;
                    // The float rides the word array as its bit pattern
                    // (the recorded wire convention).
                    let f = f64::from_bits(w as u64);
                    write_f64(out, f);
                }
                b's' => {
                    let p = arg_word(argv, argc, argi) as *const u8;
                    argi += 1;
                    if !p.is_null() {
                        // SAFETY (contract above): the word is a
                        // readable C string pointer.
                        unsafe {
                            let mut i = 0isize;
                            while i < 1 << 20 {
                                let c = *p.add(i as usize);
                                if c == 0 {
                                    break;
                                }
                                out.push(c);
                                i += 1;
                            }
                        }
                    }
                }
                b'c' => {
                    let w = arg_word(argv, argc, argi);
                    argi += 1;
                    out.push(w as u8);
                }
                b'%' => out.push(b'%'),
                other => {
                    out.push(b'%');
                    out.push(other);
                }
            }
        }
    });
}

/// `PutChars(...)`: expands every argument word into its little-endian
/// byte sequence, stopping when the remaining word is zero — the
/// documented multi-character behavior (`PutChars('Hello ')` prints
/// `Hello `; a multi-char constant packs left-to-right, `Doc/HolyC.DD`
/// / the reference `KeyDev.HC PutChars`: `while (ch) { put(ch&255);
/// ch >>= 8; }`).
///
/// # Safety
///
/// Called with the uniform variadic wire shape `(i64, i64 argc, ptr
/// argv)` — the declared first position is subsumed by the vector;
/// `argv` must be a readable array of at least `argc` words.
unsafe extern "C" fn host_putchars(_first: i64, argc: i64, argv: *const i64) {
    if argc < 1 || argv.is_null() {
        return;
    }
    EXEC_OUT.with(|o| {
        let mut guard = o.borrow_mut();
        let out = &mut *guard;
        for i in 0..argc {
            let mut w = arg_word(argv, argc, i) as u64;
            while w != 0 {
                out.push(w as u8);
                w >>= 8;
            }
        }
    });
}

/// The float power host service (`pow`), over the words' bit patterns
/// (the extern signature passes two `f64` registers).
extern "C" fn host_pow(a: f64, b: f64) -> f64 {
    a.powf(b)
}

/// Appends the decimal representation of a signed word.
fn write_i64(out: &mut Vec<u8>, w: i64) {
    use std::fmt::Write as _;
    let mut s = String::new();
    let _ = write!(s, "{w}");
    out.extend_from_slice(s.as_bytes());
}

/// Appends the decimal representation of an unsigned word.
fn write_u64(out: &mut Vec<u8>, w: u64) {
    use std::fmt::Write as _;
    let mut s = String::new();
    let _ = write!(s, "{w}");
    out.extend_from_slice(s.as_bytes());
}

/// Appends the lowercase/uppercase hexadecimal representation.
fn write_hex(out: &mut Vec<u8>, w: u64, upper: bool) {
    use std::fmt::Write as _;
    let mut s = String::new();
    if upper {
        let _ = write!(s, "{w:X}");
    } else {
        let _ = write!(s, "{w:x}");
    }
    out.extend_from_slice(s.as_bytes());
}

/// Appends the decimal representation of a float word (the minimal M3
/// formatting — full `%f` C semantics is a later milestone).
fn write_f64(out: &mut Vec<u8>, f: f64) {
    use std::fmt::Write as _;
    let mut s = String::new();
    let _ = write!(s, "{f}");
    out.extend_from_slice(s.as_bytes());
}

/// Renders the lexer's diagnostics and counts severities.
fn finish(lx: &mut Lexer) -> ExecRun {
    use holyc_frontend::diag::{Severity, render_human, render_json_array};
    let names = lx.source().file_names();
    let diagnostics_json = render_json_array(lx.diagnostics(), &names);
    let diagnostics: Vec<String> = lx
        .diagnostics()
        .iter()
        .map(|d| render_human(d, &names))
        .collect();
    let diag_ids: Vec<String> = lx.diagnostics().iter().map(|d| d.id.formatted()).collect();
    let diag_spans: Vec<String> = lx
        .diagnostics()
        .iter()
        .map(|d| match d.span {
            Some(s) => format!("{}:{}", s.start.line, s.start.col),
            None => "-".to_string(),
        })
        .collect();
    let errors = lx
        .diagnostics()
        .iter()
        .filter(|d| d.severity() == Severity::Error)
        .count();
    let warnings = lx
        .diagnostics()
        .iter()
        .filter(|d| d.severity() == Severity::Warning)
        .count();
    ExecRun {
        diagnostics,
        diag_ids,
        diag_spans,
        diagnostics_json,
        errors,
        warnings,
        output: Vec::new(),
        fatal: None,
    }
}
