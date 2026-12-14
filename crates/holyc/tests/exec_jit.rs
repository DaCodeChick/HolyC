// SPDX-License-Identifier: AGPL-3.0-only
//! End-to-end JIT execution tests (M3): the full pipeline — lex + parse
//! → sema → const-eval → MIR lowering → verify → Cranelift lowering →
//! JIT finalize → entry call — with the captured host-service output.
//!
//! Fixtures follow the reference corpus's T-series (`research/holyc/
//! conformance/08-test-cases.md`); expectations are source-derived.

use holyc::exec::exec_str;
use holyc_frontend::dialect::Dialect;

/// Compiles + runs `src`, asserting a clean run; returns the output.
fn run_ok(name: &str, src: &str, entry: Option<&str>) -> String {
    let run = exec_str(name, src, Dialect::HolyC, entry);
    assert_eq!(
        run.exit_code(),
        0,
        "diagnostics: {:?}\nfatal: {:?}",
        run.diagnostics,
        run.fatal
    );
    String::from_utf8(run.output).expect("output is UTF-8")
}

/// T1 — power operator: right-associative `` ` `` (HC-EXP-03):
/// `2``3``2` = 2^(3^2) = 2^9 = 512 (integer power).
#[test]
fn t1_power_precedence() {
    let src = "\nU0 T1()\n{\n  I64i r=2`3`2;\n  \"r=%d\\n\",r;\n}\n";
    assert_eq!(run_ok("t1.hc", src, Some("T1")), "r=512\n");
}

/// T2 — shifts bind tighter than additive (HC-EXP-02):
/// `1<<2+3` = (1<<2)+3 = 7.
#[test]
fn t2_shift_precedence() {
    let src = "\nU0 T2()\n{\n  I64i r=1<<2+3;\n  \"r=%d\\n\",r;\n}\n";
    assert_eq!(run_ok("t2.hc", src, Some("T2")), "r=7\n");
}

/// T3 — no short-circuit evaluation (HC-EXP-16a): both operands of
/// `&&` run, so the counter reaches 2.
#[test]
fn t3_no_short_circuit() {
    let src = "\nI64i cnt;\nI64i Inc() { cnt++; return 0; }\n\
               U0 T3()\n{\n  cnt=0;\n  if (Inc() && Inc())\n    \"both ran\\n\";\n  \"cnt=%d\\n\",cnt;\n}\n";
    assert_eq!(run_ok("t3.hc", src, Some("T3")), "cnt=2\n");
}

/// Basic control flow: loops, branches, and comparison words.
#[test]
fn loop_and_branch() {
    let src =
        "\nU0 Sum()\n{\n  I64i s=0;\n  for (I64i i=1; i<=4; i++) s+=i;\n  \"s=%d\\n\",s;\n}\n";
    assert_eq!(run_ok("sum.hc", src, Some("Sum")), "s=10\n");
}

/// Truncate-on-store / extend-on-load through a narrow local.
#[test]
fn narrow_storage_roundtrip() {
    let src = "\nU0 Narrow()\n{\n  U8 b=200;\n  I64i w=b+1;\n  \"w=%d\\n\",w;\n}\n";
    assert_eq!(run_ok("narrow.hc", src, Some("Narrow")), "w=201\n");
}

/// A top-level (auto-execution) program runs via the synthetic init.
#[test]
fn toplevel_init_runs() {
    let src = "\"toplevel\\n\";\n";
    assert_eq!(run_ok("top.hc", src, None), "toplevel\n");
}

/// A > 8-byte class return rides the hidden sret pointer (the ABI is
/// materialized in the IR; codegen serves it as an ordinary call).
#[test]
fn class_return_via_sret() {
    let src = "\nclass Pair { I64i a; I64i b; };\n\
               Pair Make(I64i x) { Pair p; p.a=x; p.b=x*2; return p; }\n\
               U0 CR()\n{\n  Pair p=Make(21);\n  \"p=%d %d\\n\",p.a,p.b;\n}\n";
    assert_eq!(run_ok("sret.hc", src, Some("CR")), "p=21 42\n");
}

/// A call through a function pointer (the indirect-call wire).
#[test]
fn indirect_call() {
    let src = "\nI64i Sq(I64i x) { return x*x; }\n\
               U0 IC()\n{\n  I64i (*fp)(I64i)=Sq;\n  \"s=%d\\n\",fp(7);\n}\n";
    assert_eq!(run_ok("ic.hc", src, Some("IC")), "s=49\n");
}

/// A > 8-byte class assignment goes through the byte-copy path (MemCpy).
#[test]
fn class_assignment_memcpy() {
    let src = "\nclass Big { I64i a; I64i b; I64i c; };\n\
               U0 CM()\n{\n  Big x; Big y;\n  x.a=1; x.b=2; x.c=3;\n  y=x;\n  \"y=%d %d %d\\n\",y.a,y.b,y.c;\n}\n";
    assert_eq!(run_ok("cm.hc", src, Some("CM")), "y=1 2 3\n");
}

/// `$$` executes: the patch cell resolves to the enclosing function's
/// final address (V10), and the use site carries the HC-T001 warning.
#[test]
fn patch_point_runs_with_warning() {
    let src = "\nU0 PP()\n{\n  I64i a=$$;\n  \"nz=%d\\n\",a!=0;\n}\n";
    let run = exec_str("pp.hc", src, Dialect::HolyC, Some("PP"));
    assert_eq!(run.exit_code(), 0, "{:?} {:?}", run.diagnostics, run.fatal);
    assert!(
        run.diag_ids.iter().any(|id| id.contains("T001")),
        "the $$ use site must carry the HC-T001 warning: {:?}",
        run.diag_ids
    );
    assert_eq!(String::from_utf8_lossy(&run.output), "nz=1\n");
}

/// A flag-dependent builtin is a controlled failure, never faked (M7).
#[test]
fn flag_builtin_is_controlled_failure() {
    let src = "\nU0 FL()\n{\n  I64i c=Carry();\n  \"c=%d\\n\",c;\n}\n";
    let run = exec_str("fl.hc", src, Dialect::HolyC, Some("FL"));
    assert_eq!(run.exit_code(), 1);
    let fatal = run.fatal.expect("a flag builtin must fail the run");
    assert!(fatal.contains("Carry"), "fatal names the builtin: {fatal}");
}

/// An entry that is not `U0 f()` is a controlled failure.
#[test]
fn wrong_entry_contract_fails() {
    let src = "\nI64i Val() { return 1; }\n";
    let run = exec_str("ve.hc", src, Dialect::HolyC, Some("Val"));
    assert_eq!(run.exit_code(), 1);
    assert!(
        run.fatal
            .expect("the entry contract is checked")
            .contains("U0")
    );
}

/// An undefined entry is a controlled failure.
#[test]
fn missing_entry_fails() {
    let run = exec_str("me.hc", "\nU0 Ok() {}\n", Dialect::HolyC, Some("Nope"));
    assert_eq!(run.exit_code(), 1);
    assert!(run.fatal.is_some());
}

/// Top-level control-flow locals (the init function's frame): a
/// `for`-init declaration in the top-level statement chain.
#[test]
fn toplevel_for_local() {
    let src = "\nI64i s;\nfor (I64i i=0;i<4;i++) { s=s+i`2; }\n\"s=%d\\n\",s;\n";
    let run = exec_str("tf.hc", src, Dialect::HolyC, None);
    assert_eq!(run.exit_code(), 0, "{:?} {:?}", run.diagnostics, run.fatal);
    assert_eq!(String::from_utf8_lossy(&run.output), "s=14\n");
}

/// i64 arithmetic wraps at the word boundary (the machine model; no
/// trap arithmetic in MIR or codegen).
#[test]
fn arithmetic_wraps() {
    let src = "\nI64i a;\na=9223372036854775807;\na=a+1;\n\"a=%d\\n\",a;\n";
    assert_eq!(run_ok("ov.hc", src, None), "a=-9223372036854775808\n");
}

/// Compile-time constant folding wraps too (the same word model at
/// compile time — no debug-overflow panic in the host).
#[test]
fn const_fold_wraps() {
    assert_eq!(
        run_ok("ovf.hc", "\"a=%d\\n\",9223372036854775807+1;\n", None),
        "a=-9223372036854775808\n"
    );
}

/// Integer power wraps in the frame-local loop (the hidden-lowerings
/// path), matching the word model.
#[test]
fn power_wraps() {
    assert_eq!(
        run_ok("pw.hc", "\"p=%d\\n\",2`63;\n", None),
        "p=-9223372036854775808\n"
    );
}

/// Deep recursion within the JIT's native stack (100 frames).
#[test]
fn deep_recursion() {
    let src = "\nI64i F(I64i n) { if (n<=0) return 0; return 1+F(n-1); }\n\"r=%d\\n\",F(100);\n";
    assert_eq!(run_ok("dr.hc", src, None), "r=100\n");
}
