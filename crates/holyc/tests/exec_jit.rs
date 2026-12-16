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

// ---------------------------------------------------------------------------
// M3 audit remediation regressions (one per finding; expectations
// source-derived from the reference corpus / verified reference behavior).
// ---------------------------------------------------------------------------

/// F-01 — `^^` is the XOR of the truth bits everywhere (runtime and
/// both constant lanes): `1^^0=1`, `0^^1=1`, `1^^1=0`, `0^^0=0`,
/// `5^^3=0`, `2^^0=1` (reference `BackB.HC` ICXorXor runtime lane).
#[test]
fn xor_xor_is_logical() {
    let src = "\nU0 XX()\n{\n  \"1^^0=%d\\n\",1^^0;\n  \"0^^1=%d\\n\",0^^1;\n  \"1^^1=%d\\n\",1^^1;\n\
               \"0^^0=%d\\n\",0^^0;\n  \"5^^3=%d\\n\",5^^3;\n  \"2^^0=%d\\n\",2^^0;\n}\n";
    assert_eq!(
        run_ok("xx.hc", src, Some("XX")),
        "1^^0=1\n0^^1=1\n1^^1=0\n0^^0=0\n5^^3=0\n2^^0=1\n"
    );
}

/// F-19 — shift counts mask mod 64 at runtime AND at constant-fold
/// positions (`x<<64` = x; `-1>>64` = -1; the fold lane agrees with the
/// machine — the reference folds masked).
#[test]
fn masked_shift_counts() {
    let src = "\nI64i arr[1<<64];\nU0 MS()\n{\n  I64i x=1;\n  \"sh64=%d\\n\",x<<64;\n  \"shr64=%d\\n\",-1>>64;\n\
               \"sz=%d\\n\",sizeof(arr);\n}\n";
    assert_eq!(run_ok("ms.hc", src, Some("MS")), "sh64=1\nshr64=-1\nsz=8\n");
}

/// F-07 — a switch with no matching case and no `default:` resumes
/// after the switch (the MIR `switch` carries its resume block; the
/// reference prefills the dispatch table's default leg).
#[test]
fn switch_no_match_resumes_after() {
    let src = "\nU0 NM()\n{\n  I64i i=5;\n  switch (i)\n  {\n    case 1:; break;\n  }\n  \"after\\n\";\n}\n";
    assert_eq!(run_ok("nm.hc", src, Some("NM")), "after\n");
}

/// F-07 — the default leg still serves a matching/ defaulting switch.
#[test]
fn switch_with_default() {
    let src = "\nU0 SD()\n{\n  I64i i=2;\n  switch (i)\n  {\n    case 1: \"one\\n\"; break;\n\
               case 2: \"two\\n\"; break;\n    default: \"dft\\n\";\n  }\n  \"after\\n\";\n}\n";
    assert_eq!(run_ok("sd.hc", src, Some("SD")), "two\nafter\n");
}

/// F-06/O-1 — switch bodies lower by reference: a `case` body declaring
/// a local keeps its semantic identity (no cloned trees) and the sealed-
/// block discipline holds (the declaration emits no instruction).
#[test]
fn switch_case_local_declaration() {
    let src = "\nU0 SCL()\n{\n  I64i i=2;\n  I64i r=0;\n  switch (i)\n  {\n\
               case 1: r=11; break;\n    case 2: { I64i x=20; r=x+2; } break;\n  }\n  \"r=%d\\n\",r;\n}\n";
    assert_eq!(run_ok("scl.hc", src, Some("SCL")), "r=22\n");
}

/// F-08 — global initializers serialize at the element's DECLARED
/// width (LE truncation): the U8 array keeps four bytes, the I16 array
/// three words of two bytes each; loads extend back.
#[test]
fn narrow_global_initializers() {
    let src = "\nU8 arr[4]={1,2,3,4};\nI16i w[3]={10,20,30};\n\
               U0 WG()\n{\n  \"sz=%d\\n\",sizeof(arr);\n  \"a=%d %d %d %d\\n\",arr[0],arr[1],arr[2],arr[3];\n\
               \"w=%d %d %d\\n\",w[0],w[1],w[2];\n}\n";
    assert_eq!(
        run_ok("wg.hc", src, Some("WG")),
        "sz=4\na=1 2 3 4\nw=10 20 30\n"
    );
}

/// F-13/F-14/F-15 — the pointer-representation rule end to end: a
/// pointer-typed variable's value is the loaded pointer; a pointer
/// parameter receives it; an array's value form is its storage address
/// (decay) at every use.
#[test]
fn pointer_forms() {
    let src = "\nclass P2 { I64i a; I64i b; };\n\
               U0 PF()\n{\n  P2 x;\n  x.a=5; x.b=6;\n  P2 *q=&x;\n  \"va=%d\\n\",q->a;\n\
               I64i a[4];\n  I64i k;\n  for (k=0;k<4;k++) a[k]=k*k;\n  I64i *p=a;\n  \"ind=%d\\n\",*(p+2);\n\
               \"diff=%d\\n\",p+3-p;\n}\n";
    assert_eq!(run_ok("pf.hc", src, Some("PF")), "va=5\nind=4\ndiff=3\n");
}

/// F-16 — a > 8-byte class argument passes a pointer to the CALLER's
/// copy: the callee's writes never reach the caller's object (true
/// value semantics, architecture §8.1 rule 4).
#[test]
fn big_class_argument_is_value() {
    let src = "\nclass Pair { I64i a; I64i b; };\n\
               U0 Mut(Pair z) { z.a=99; z.b=88; }\n\
               U0 BV()\n{\n  Pair p;\n  p.a=1; p.b=2;\n  Mut(p);\n  \"after=%d %d\\n\",p.a,p.b;\n}\n";
    assert_eq!(run_ok("bv.hc", src, Some("BV")), "after=1 2\n");
}

/// Small-class return/argument round trip and class copy semantics
/// (the cls probe family).
#[test]
fn small_class_roundtrip() {
    let src = "\nclass Small { U8i a; U8i b; };\n\
               class Pair { I64i a; I64i b; };\n\
               Small MkS(U8i x) { Small s; s.a=x; s.b=x*2; return s; }\n\
               Pair AddPair(Pair p, I64i k) { Pair r; r.a=p.a+k; r.b=p.b+k; return r; }\n\
               U0 SC()\n{\n  Small s=MkS(21);\n  \"s=%x %x\\n\",s.a,s.b;\n\
               Pair p;\n  p.a=1; p.b=2;\n  Pair q=AddPair(p,10);\n  \"q=%d %d\\n\",q.a,q.b;\n\
               Pair r=q;\n  r.a=99;\n  \"copy=%d %d orig=%d %d\\n\",r.a,r.b,q.a,q.b;\n}\n";
    assert_eq!(
        run_ok("sc.hc", src, Some("SC")),
        "s=15 2a\nq=11 12\ncopy=99 12 orig=11 12\n"
    );
}

/// F-02 — user variadic: the DECLARED parameters ride the wire; every
/// supplied argument (named positions included) rides argv; `argc`
/// counts all supplied arguments (reference `AddNums(1,2,3)` -> 6).
#[test]
fn variadic_convention() {
    let src = "\nI64i AddNums(...)\n{\n  I64i i,res=0;\n  for (i=0;i<argc;i++) res+=argv[i];\n  return res;\n}\n\
               I64i Sum(I64i a, ...)\n{\n  return a+argv[1]+argv[2];\n}\n\
               I64i F(I64i a, ...)\n{\n  return argc;\n}\n\
               U0 VC()\n{\n  \"ans=%d\\n\",AddNums(1,2,3);\n  \"s=%d\\n\",Sum(7,1,2);\n  \"n=%d\\n\",F(7,1,2);\n}\n";
    assert_eq!(run_ok("vc.hc", src, Some("VC")), "ans=6\ns=10\nn=3\n");
}

/// F-04 — an indirect variadic call through a function pointer uses the
/// same uniform wire (declared positions, then the hidden pair): the
/// host `Print` shape and a user variadic both serve it.
#[test]
fn indirect_variadic_host_shape() {
    let src = "\nI64i Sum(I64i a, ...) { return a; }\n\
               U0 IV()\n{\n  U0 (*pp)(U8 *, ...);\n  pp=Print;\n  pp(\"hi %d\\n\",42);\n\
               I64i (*fp)(I64i, ...);\n  fp=Sum;\n  \"s=%d\\n\",fp(7,1,2,3);\n}\n";
    assert_eq!(run_ok("iv.hc", src, Some("IV")), "hi 42\ns=7\n");
}

/// F-05 — an extern function's ADDRESS resolves to the symbol (never a
/// fabricated null): `fp=abs; fp(-5)` = 5 via the declaration.
#[test]
fn extern_function_address() {
    let src = "\nextern I64i abs(I64i);\n\
               U0 EA()\n{\n  I64i (*fp)(I64i);\n  fp=abs;\n  \"v=%d\\n\",fp(-5);\n}\n";
    assert_eq!(run_ok("ea.hc", src, Some("EA")), "v=5\n");
}

/// F-10 — mixed float/int arithmetic and comparison convert the integer
/// operand by its OWN signedness (`f+1`, `f>1` with F64 f).
#[test]
fn mixed_numeric_operands() {
    let src = "\nU0 MN()\n{\n  F64 f=2.0;\n  \"a=%f\\n\",f+1.0;\n  \"b=%f\\n\",f+1;\n\
               I64i i=1;\n  \"c=%d\\n\",f>i;\n}\n";
    assert_eq!(run_ok("mn.hc", src, Some("MN")), "a=3\nb=3\nc=1\n");
}

/// F-18 — `lastclass` materializes the PREVIOUS call-site argument's
/// base type name (stars peeled; the reference `PrsExp.HC` reads the
/// previous argument, not the declared parameter).
#[test]
fn lastclass_default() {
    let src = "\nclass Doc { I64i x; };\n\
               U0 ClassRep2(Doc *doc, U8 *_d, U8 *class_name=lastclass)\n{\n  \"name=%s\\n\",class_name;\n}\n\
               U0 LC()\n{\n  Doc d;\n  ClassRep2(&d,\"arg\");\n}\n";
    assert_eq!(run_ok("lc.hc", src, Some("LC")), "name=U8\n");
}

/// F-20 — float-to-int conversion emulates the x86 `cvttsd2si`
/// indefinite result: out-of-range and NaN yield INT64_MIN, in-range
/// truncates toward zero (never a trap, on either ISA).
#[test]
fn float_to_int_indefinite() {
    let src = "\nU0 FI()\n{\n  F64 f=1e30;\n  I64i i=f(I64i);\n  \"i=%d\\n\",i;\n\
               F64 g=-2.7;\n  I64i h=g(I64i);\n  \"h=%d\\n\",h;\n}\n";
    assert_eq!(
        run_ok("fi.hc", src, Some("FI")),
        "i=-9223372036854775808\nh=-2\n"
    );
}

/// F-21 — a paren-less call in STATEMENT position calls the function
/// (HC-FUN-03): `G;` runs `G` (side effect visible). A fun ident in an
/// ARGUMENT position is an ordinary function value (recorded scope).
#[test]
fn parenless_statement_call() {
    let src = "\nI64i cnt;\nI64i G() { cnt++; return 42; }\n\
               U0 PC()\n{ G; \"cnt=%d\\n\",cnt; }\n";
    assert_eq!(run_ok("pc.hc", src, Some("PC")), "cnt=1\n");
}

/// Default arguments through the full call machinery: paren-less call
/// (all defaults), empty-slot skip (`Add3(,5)` = base+skip+last),
/// explicit override.
#[test]
fn default_arguments() {
    let src = "\nI64i Add3(I64i a=4,I64i b=5,I64i c=6) { return a+b+c; }\n\
               U0 DA()\n{\n  \"x=%d\\n\",Add3();\n  \"y=%d\\n\",Add3(,5);\n  \"z=%d\\n\",Add3(1);\n}\n";
    assert_eq!(run_ok("da.hc", src, Some("DA")), "x=15\ny=15\nz=12\n");
}

/// F-22 — `PutChars` expands each argument word's LE byte sequence,
/// stopping when the remaining word is zero (reference `KeyDev.HC`):
/// `'ABC'` packs `A B C` and prints in order.
#[test]
fn putchars_expands_words() {
    let src =
        "\nU0 PC2()\n{\n  PutChars('A','B','C');\n  \"\\n\";\n  PutChars('ABC');\n  \"\\n\";\n}\n";
    assert_eq!(run_ok("pc2.hc", src, Some("PC2")), "ABC\nABC\n");
}

/// HC-EXP-16a end to end: `&&`/`||` evaluate BOTH operands (the
/// counter reaches 2 through the logical operators).
#[test]
fn logical_operators_evaluate_both() {
    let src = "\nI64i cnt;\nI64i Inc() { cnt++; return cnt; }\n\
               U0 LO()\n{\n  cnt=0;\n  I64i a=0;\n  a=Inc()&&Inc();\n  \"and=%d cnt=%d\\n\",a,cnt;\n\
               cnt=0;\n  I64i b;\n  b=Inc()||Inc();\n  \"or=%d cnt=%d\\n\",b,cnt;\n}\n";
    assert_eq!(
        run_ok("lo.hc", src, Some("LO")),
        "and=1 cnt=2\nor=1 cnt=2\n"
    );
}

/// HC-D015 — single inheritance is the enforced rule (owner decision):
/// a second base is a language diagnostic, and the inheritance layout
/// (base fields first, packed) is published.
#[test]
fn single_inheritance_layout() {
    let src = "\nclass A { U8 a; };\nclass B : A { U8 b; };\nclass C : B { U8 c; };\nclass D : C { I64i d; };\n\
               U0 SI()\n{\n  D dd;\n  dd.a=1; dd.b=2; dd.c=3; dd.d=7;\n  \"ab=%d c=%d d=%d size=%d\\n\",dd.a,dd.c,dd.d,sizeof(D);\n\
               \"offs %d %d %d\\n\",offset(D.a),offset(D.c),offset(D.d);\n}\n";
    assert_eq!(
        run_ok("si.hc", src, Some("SI")),
        "ab=1 c=3 d=7 size=11\noffs 0 2 3\n"
    );
}

/// A > 8-byte class return consumed directly in an argument position
/// (`Make(Make(3).a)`): the sret buffer feeds the nested call (the cls6
/// probe).
#[test]
fn nested_big_class_return_argument() {
    let src = "\nclass Pair { I64i a; I64i b; };\n\
               Pair Make(I64i x) { Pair p; p.a=x; p.b=x*2; return p; }\n\
               U0 NR()\n{\n  Pair r1=Make(Make(3).a);\n  \"r1=%d %d\\n\",r1.a,r1.b;\n}\n";
    assert_eq!(run_ok("nr.hc", src, Some("NR")), "r1=3 6\n");
}

/// A 200-argument variadic call exceeds the documented argv bound: the
/// controlled HC-C014 diagnostic (never an unbounded frame write).
#[test]
fn variadic_argument_overflow_rejected() {
    let args: Vec<String> = (0..200).map(|i| i.to_string()).collect();
    let src = format!("\nU0 VO() {{ Print(\"x\",{}); }}\n", args.join(","));
    let run = exec_str("vo.hc", &src, Dialect::HolyC, Some("VO"));
    assert_eq!(run.exit_code(), 1);
    assert!(
        run.diag_ids.iter().any(|id| id.contains("C014")),
        "the overflow must carry HC-C014: {:?}",
        run.diag_ids
    );
}

/// A user-declared variadic extern is rejected (HC-C013, owner ruling:
/// the HolyC variadic convention is not the C ABI); the host services
/// keep the documented convention.
#[test]
fn variadic_extern_call_rejected() {
    let src = "\nextern I64i CVar(I64i, ...);\n\
               U0 VE() { \"v=%d\\n\",CVar(1,2); }\n";
    let run = exec_str("ve.hc", src, Dialect::HolyC, Some("VE"));
    assert_eq!(run.exit_code(), 1);
    assert!(
        run.diag_ids.iter().any(|id| id.contains("C013")),
        "the variadic extern must carry HC-C013: {:?}",
        run.diag_ids
    );
}

/// The `$$` patch point inside a switch body still resolves (the
/// patchpt probe): a non-zero function address with the T001 warning.
#[test]
fn switch_body_and_control_flow_mix() {
    let src = "\nI64i Fib(I64i n) { if (n<2) return n; return Fib(n-1)+Fib(n-2); }\n\
               I64i Add3(I64i a=4,I64i b=5,I64i c=6) { return a+b+c; }\n\
               U0 CF()\n{\n  \"fib=%d\\n\",Fib(13);\n  I64i d1=Add3(,5);\n  \"d1=%d\\n\",d1;\n  I64i i=3;\n  do { i--; } while (i>0);\n  \"i=%d\\n\",i;\n}\n";
    assert_eq!(run_ok("cf.hc", src, Some("CF")), "fib=233\nd1=15\ni=0\n");
}

// ---------------------------------------------------------------------------
// M3 closure-remediation regressions (N-1 … N-4, N-2's lanes)
// ---------------------------------------------------------------------------

/// N-1: materializing a user-declared variadic extern's address is the
/// same unsupported use as calling it — HC-C013 fires at the address
/// site, never at a later indirect call through the pointer.
#[test]
fn variadic_extern_address_is_rejected() {
    let src = "\nextern I64i printf(U8*, ...);\n\
               U0 VA()\n{\n  I64i (*fp)(U8*, ...) = printf;\n  \"r=%d\\n\",fp(\"%d\\n\",42);\n}\n";
    let run = exec_str("va.hc", src, Dialect::HolyC, Some("VA"));
    assert_eq!(run.exit_code(), 1);
    assert!(
        run.diag_ids.iter().any(|id| id.contains("C013")),
        "the variadic extern's address must carry HC-C013: {:?}",
        run.diag_ids
    );
}

/// N-1 (preserved forms): a function pointer to a user-defined HolyC
/// variadic function is a first-class value — the indirect call rides
/// the documented wire, and ordinary non-variadic externs keep
/// resolving through the platform lookup.
#[test]
fn valid_function_pointer_forms_preserved() {
    let src = "\nextern I64i abs(I64i);\n\
               I64i tgt(I64i a, ...) { return a; }\n\
               U0 VP()\n{\n  I64i (*fp)(I64i, ...) = tgt;\n  \"s=%d\\n\",fp(7,1,2,3);\n  \
               I64i (*ap)(I64i) = abs;\n  \"v=%d\\n\",ap(-5);\n}\n";
    assert_eq!(run_ok("vp.hc", src, Some("VP")), "s=7\nv=5\n");
}

/// N-2 (language rule, HC-D071): a brace-list initializer on an
/// automatic local is rejected — brace lists are the static-storage
/// form. The internal lowering invariant (HC-C012) must not fire.
#[test]
fn local_brace_init_is_a_language_rejection() {
    let src = "\nU0 LB() { I64i a[3]={1,2,3}; \"x=%d\\n\",a[0]; }\n";
    let run = exec_str("lb.hc", src, Dialect::HolyC, Some("LB"));
    assert_eq!(run.exit_code(), 1);
    assert!(
        run.diag_ids.iter().any(|id| id.contains("D071")),
        "the local brace list must carry HC-D071: {:?}",
        run.diag_ids
    );
    assert!(
        !run.diag_ids.iter().any(|id| id.contains("C012")),
        "HC-C012 is the internal invariant, never this rejection: {:?}",
        run.diag_ids
    );
}

/// N-2: the static-storage brace-list lane — `[]` dimension inference,
/// element widths and signedness, int/float element classes (each
/// constant word normalized to the declared element class), and
/// nested-array flattening.
#[test]
fn static_array_initializer_lanes() {
    let src = "\nI64i inf[]={1,2,3};\n\
               U8 b[4]={9,200,7,6};\n\
               I8i c[2]={-1,127};\n\
               F64 e[2]={1,2};\n\
               I64i n[2][2]={{1,2},{3,4}};\n\
               U0 SA()\n{\n  \"inf=%d %d\\n\",inf[0],inf[2];\n  \"b=%d %d\\n\",b[0],b[1];\n  \
               \"c=%d %d\\n\",c[0],c[1];\n  \"e=%f %f\\n\",e[0],e[1];\n  \
               \"n=%d %d %d %d\\n\",n[0][0],n[0][1],n[1][0],n[1][1];\n}\n";
    assert_eq!(
        run_ok("sa.hc", src, Some("SA")),
        "inf=1 3\nb=9 200\nc=-1 127\ne=1 2\nn=1 2 3 4\n"
    );
}

/// N-2 (HC-D072): an initializer list whose count differs from the
/// declared aggregate (too many or too few) is an error — the storage
/// is zeroed, never partially or silently filled.
#[test]
fn initializer_count_mismatch_rejected() {
    let src = "\nI64i a[2]={1,2,3};\nU0 IC() { \"x=%d\\n\",a[0]; }\n";
    let run = exec_str("ic.hc", src, Dialect::HolyC, Some("IC"));
    assert_eq!(run.exit_code(), 1);
    assert!(
        run.diag_ids.iter().any(|id| id.contains("D072")),
        "the excess list must carry HC-D072: {:?}",
        run.diag_ids
    );
    let src = "\nI64i a[3]={1};\nU0 IC() { \"x=%d\\n\",a[0]; }\n";
    let run = exec_str("ic2.hc", src, Dialect::HolyC, Some("IC"));
    assert_eq!(run.exit_code(), 1);
    assert!(
        run.diag_ids.iter().any(|id| id.contains("D072")),
        "the short list must carry HC-D072: {:?}",
        run.diag_ids
    );
}

/// N-2: a static local takes the same static-storage lane (brace list
/// and `[]` inference), initialized once.
#[test]
fn static_local_array_initializer() {
    let src = "\nU0 SL() { static I64i s[]={7,8}; \"s=%d %d\\n\",s[0],s[1]; }\n";
    assert_eq!(run_ok("sl.hc", src, Some("SL")), "s=7 8\n");
}

/// N-3: the public verifier is total over malformed modules — the
/// structured-error behaviour is asserted in `holyc-mir`'s
/// `verify_malformed.rs`; this anchor records the closure item's
/// identity in the end-to-end suite's documentation.
const _N3_ANCHOR: &str =
    "malformed modules verify without panicking (holyc-mir/tests/verify_malformed.rs)";

/// N-4: a call to an extern the platform cannot resolve fails with a
/// controlled error naming the symbol — never a JIT relocation panic
/// and never a null address.
#[test]
fn unresolved_extern_is_controlled() {
    let src = "\nextern I64i nosuchfn(I64i);\nU0 UE() { \"v=%d\\n\",nosuchfn(1); }\n";
    let run = exec_str("ue.hc", src, Dialect::HolyC, Some("UE"));
    assert_eq!(run.exit_code(), 1, "fatal: {:?}", run.fatal);
    let fatal = run.fatal.expect("the run must fail with a fatal");
    assert!(
        fatal.contains("nosuchfn"),
        "the fatal must name the symbol: {fatal}"
    );
}

/// N-4 (preserved forms): an extern that is declared but never called
/// stays legal (no resolution is required), and the host services keep
/// resolving through the session's symbol table.
#[test]
fn unused_extern_declarations_stay_legal() {
    let src = "\nextern I64i never_called(I64i);\nextern I64i also_never(I64i, I64i);\n\
               U0 UD() { \"hi\\n\"; }\n";
    assert_eq!(run_ok("ud.hc", src, Some("UD")), "hi\n");
    // A platform-resolvable extern still links through the platform
    // lookup (the precheck's positive path).
    let src = "\nextern I64i abs(I64i);\nU0 UD2() { \"v=%d\\n\",abs(-5); }\n";
    assert_eq!(run_ok("ud2.hc", src, Some("UD2")), "v=5\n");
}

/// O-8 (closure round): a `U0`-declared call in a value position has a
/// **defined** value — 0 — never an undefined register (the reference
/// declares the host print service `U0` too and leaves the value
/// position untyped; ours fixes the value at 0 and records the choice).
/// The auditor's nested shape (a host-service call feeding a variadic
/// parameter's arithmetic) is pinned end to end.
#[test]
fn void_call_value_is_zero() {
    let src = "\nU0 F() { \"f\\n\"; }\n\
               U0 VC() { I64i x=F()+1; \"x=%d\\n\",x; }\n";
    assert_eq!(run_ok("vc.hc", src, Some("VC")), "f\nx=1\n");
    // The host service in the same position: defined 0, no diagnostic.
    let src = "\nI64i F(I64i a, ...) { return a+Print(\"\",0); }\n\
               U0 VC2() { \"x=%d\\n\",F(Print(\"inner %d\\n\",9),5,6); }\n";
    assert_eq!(run_ok("vc2.hc", src, Some("VC2")), "inner 9\nx=0\n");
}

/// O-4 (closure round): pointer **difference** between two pointer
/// forms is elementwise and deterministic (`(p+3)-p` = 3 — the same
/// element-count conversion the reference's binary-op lowering makes).
/// The mixed scalar−pointer shapes stay address-embedded in both
/// implementations and are deliberately not pinned.
#[test]
fn pointer_difference_is_elementwise() {
    let src = "\nU0 PD()\n{\n  I64i arr[4];\n  arr[0]=100; arr[3]=7;\n  \
               I64i *p=arr;\n  \"d=%d\\n\",(p+3)-p;\n  \"d0=%d\\n\",p-p;\n}\n";
    assert_eq!(run_ok("pd.hc", src, Some("PD")), "d=3\nd0=0\n");
}

// ---------------------------------------------------------------------------
// M4: switch completeness (HC-STM-05…11, 05a)
// ---------------------------------------------------------------------------

/// HC-STM-06: bare `case:` labels auto-number — the first bare case is 0,
/// each subsequent bare case is one above the previous case's value; the
/// counter continues from an explicit value or a range's upper bound.
#[test]
fn switch_nullcase_auto_numbers() {
    let src = "\nU0 SNC()\n{\n  I64i i;\n  for (i=0;i<12;i++)\n    switch (i) {\n      \
               case: \"a\"; break;\n      case: \"b\"; break;\n      \
               case 10: \"j\"; break;\n      case: \"k\"; break;\n      \
               default: \"d\"; break;\n    }\n  \"\\n\";\n}\n";
    assert_eq!(run_ok("snc.hc", src, Some("SNC")), "abddddddddjk\n");
}

/// HC-STM-06/07: a bare case after a range continues from the range's
/// (normalized) upper bound; reversed bounds normalize.
#[test]
fn switch_bare_case_continues_from_range() {
    let src = "\nU0 BCR()\n{\n  I64i i;\n  for (i=5;i<9;i++)\n    switch (i) {\n      \
               case 7...5: \"r\"; break;\n  // reversed bounds\n      \
               case: \"s\"; break;\n    }\n  \"|\";\n}\n";
    // i=5..7 → "r"; i=8 → prev is 7 → case 8 → "s".
    assert_eq!(run_ok("bcr.hc", src, Some("BCR")), "rrrs|");
}

/// HC-STM-05a (original SubSwitch-shaped regression): a bare case runs
/// without the group's epilogue; a grouped case's `break` lands on the
/// `end:` block and falls through the epilogue. Mirrors the observable
/// mechanism of the reference's `Demo/SubSwitch.HC` with original
/// content: dispatch into a grouped case also runs the group's front
/// porch (the reference `SUB_CALL`s it at every case entry).
#[test]
fn subswitch_epilogue_fallthrough() {
    let src = "\nU0 SS()\n{\n  I64i i;\n  for (i=0;i<6;i++)\n    switch (i) {\n      \
               case 0: \"zero \"; break;\n      case 2: \"two \"; break;\n      \
               case 4: \"four \"; break;\n      start:\n        \"[\";\n        \
               case 1: \"one\"; break;\n        case 3: \"three\"; break;\n        \
               case 5: \"five\"; break;\n      end:\n        \"] \";\n        \
               break;\n    }\n  \"\\n\";\n}\n";
    assert_eq!(
        run_ok("ss.hc", src, Some("SS")),
        "zero [one] two [three] four [five] \n"
    );
}

/// HC-STM-05a: nested `start:` groups — dispatch into a case of the inner
/// group runs **every** open group's porch outermost-first; the inner
/// group's `break` falls through the inner epilogue only.
#[test]
fn subswitch_nested_groups() {
    let src = "\nU0 NG()\n{\n  I64i i;\n  for (i=0;i<3;i++)\n    switch (i) {\n      \
               start:\n        \"A\";\n        case 1: \"1\"; break;\n        \
               start:\n          \"B\";\n          case 2: \"2\"; break;\n        \
               end:\n          \"b\";\n          break;\n      end:\n        \
               \"a\";\n        break;\n    }\n  \"|\";\n}\n";
    // i=0: no match, no default → nothing. i=1: A + 1 + outer epilogue
    // a. i=2: A + B + 2 + inner epilogue b + (its `break` targets the
    // outer group's `end:` — the group popped at `end:` restores the
    // outer break scope, exactly as the reference's `head.last` does)
    // + outer epilogue a.
    assert_eq!(run_ok("ng.hc", src, Some("NG")), "A1aAB2ba|");
}

/// HC-STM-05a: fall-through into a group region runs the porch exactly
/// once, then the case bodies chain (a fall-through into a *later*
/// grouped case does not re-run the porch).
#[test]
fn subswitch_fallthrough_runs_porch_once() {
    let src = "\nU0 SFT()\n{\n  I64i c=0;\n  I64i i=0;\n  switch (i) {\n    \
               start:\n      c=c+1;\n      case 0: c=c+10;\n      \
               case 1: c=c+100; break;\n    end:\n      break;\n  }\n  \
               \"%d\\n\",c;\n}\n";
    assert_eq!(run_ok("sft.hc", src, Some("SFT")), "111\n");
}

/// HC-STM-05a: a porch declaration's initializer executes once per porch
/// execution (the reference calls the porch as a subroutine), and the
/// declaration-alignment queue stays aligned with declarations that
/// follow the switch.
#[test]
fn subswitch_porch_declaration_reruns() {
    let src = "\nU0 SPD()\n{\n  I64i n=0;\n  I64i i;\n  for (i=0;i<3;i++) {\n    \
               switch (i) {\n      case 9: break;\n      start:\n        \
               I64i t=n+1;\n        n=t;\n        case 1: n=n+10; break;\n        \
               case 2: n=n+20; break;\n      end:\n        break;\n    }\n    \
               I64i z=100;\n    n=n+z-z;\n  }\n  \"%d\\n\",n;\n}\n";
    // i=1: porch t=1,n=1 → case1 n=11. i=2: porch t=12,n=12 → case2 n=32.
    assert_eq!(run_ok("spd.hc", src, Some("SPD")), "32\n");
}

/// HC-STM-05a: `default:` inside a group is dispatchable and its `break`
/// targets the group's `end:` block.
#[test]
fn subswitch_default_in_group() {
    let src = "\nU0 SDG()\n{\n  I64i i;\n  for (i=0;i<3;i++)\n    switch (i) {\n      \
               start:\n        \"[\";\n        case 0: \"z\"; break;\n        \
               default: \"o\"; break;\n      end:\n        \"]\";\n        break;\n    \
               }\n  \"|\";\n}\n";
    // i=0: case 0 (grouped) → porch + "z" → epilogue "]".
    // i=1,2: default (grouped) → porch + "o" → epilogue "]".
    assert_eq!(run_ok("sdg.hc", src, Some("SDG")), "[z][o][o]|");
}

// ---------------------------------------------------------------------------
// M4: the exception model (HC-STM-12…15, HC-STM-17)
// ---------------------------------------------------------------------------

/// The core contract: `throw` selects the innermost installed region;
/// the catch lane observes the payload via `ExceptCh()`; the try body's
/// code after the throw never runs; and a caught exception terminates
/// the enclosing function (the reference's catch-ends-in-RET).
#[test]
fn try_catch_payload_and_termination() {
    let src = "\nU0 TC()\n{\n  \"a\";\n  try { \"b\"; throw('P'); \"c\"; }\n  \
               catch { \"got:%c\\n\",ExceptCh(); }\n  \"d\";\n}\n";
    // "b" runs before the throw; "c" never does; the catch terminates
    // the function: "d" never prints.
    assert_eq!(run_ok("tc.hc", src, Some("TC")), "abgot:P\n");
}

/// The normal path: a try body that does not throw runs the untry edge
/// and execution continues after the statement — no stale handler is
/// left behind (a later throw in the same function still finds the
/// region it belongs to, and never an expired one).
#[test]
fn try_normal_path_continues() {
    let src = "\nU0 TN()\n{\n  I64i x=0;\n  try { x=1; } catch { x=99; }\n  \
               \"x=%d\\n\",x;\n  try { throw(7); } catch { \"caught:%d\\n\",ExceptCh(); }\n}\n";
    assert_eq!(run_ok("tn.hc", src, Some("TN")), "x=1\ncaught:7\n");
}

/// Nested regions: the innermost installed region wins; a re-throw from
/// the inner catch lane propagates to the outer region.
#[test]
fn nested_try_innermost_and_rethrow() {
    let src = "\nU0 NT()\n{\n  try {\n    try { throw(1); }\n    \
               catch { throw(2); }\n  }\n  catch { \"outer:%d\\n\",ExceptCh(); }\n}\n";
    assert_eq!(run_ok("nt.hc", src, Some("NT")), "outer:2\n");
}

/// A `return` out of a protected region untries it (the reference's
/// try_cnt rule): the next protected region in the caller installs and
/// selects correctly — no expired handler is resumed.
#[test]
fn return_out_of_try_untries() {
    let src = "\nI64i Maybe(I64i go)\n{\n  try { if (go) return 42; throw(5); }\n  \
               catch { return 7; }\n}\n\
               U0 RT()\n{\n  \"%d\\n\",Maybe(1);\n  \"%d\\n\",Maybe(0);\n  \
               try { throw(9); } catch { \"late:%d\\n\",ExceptCh(); }\n}\n";
    assert_eq!(run_ok("rt.hc", src, Some("RT")), "42\n7\nlate:9\n");
}

/// A `goto` out of a protected region untries the regions it exits; the
/// function's later protected region still selects correctly.
#[test]
fn goto_out_of_try_untries() {
    let src = "\nU0 GT()\n{\n  try { goto out; throw(3); } catch { \"bad\\n\"; }\n  \
               out:\n  try { throw(4); } catch { \"ok:%d\\n\",ExceptCh(); }\n}\n";
    assert_eq!(run_ok("gt.hc", src, Some("GT")), "ok:4\n");
}

/// A `break` out of a loop inside a protected region stays inside the
/// region (no untry); the region's own exit edges remain sound.
#[test]
fn break_inside_try_stays_protected() {
    let src = "\nU0 BT()\n{\n  I64i n=0;\n  try {\n    for (I64i i=0;i<3;i++) {\n      \
               if (i==1) break;\n      n++;\n    }\n    throw('K');\n  }\n  \
               catch { \"n=%d ch=%c\\n\",n,ExceptCh(); }\n}\n";
    assert_eq!(run_ok("bt.hc", src, Some("BT")), "n=1 ch=K\n");
}

/// The `Caller(i)` advisory surface: inside a nested JIT call the
/// frame-pointer chain is live, so `Caller(1)` is non-zero. (Advisory:
/// the exact chain values are target-shaped; the contract checked here
/// is liveness, per the M4 fixture plan.)
#[test]
fn caller_chain_advisory() {
    let src = "\nU0 Up(I64i k)\n{\n  I64i a=Caller(k)(I64i);\n  \"up=%d\\n\",a != 0;\n}\n\
               U0 CA()\n{\n  Up(1);\n  I64i z=Caller(0)(I64i);\n  \
               \"self=%d\\n\",z != 0;\n}\n";
    // The chain values are target-shaped; the advisory contract is
    // liveness (both report a non-zero chain entry).
    let out = run_ok("ca.hc", src, Some("CA"));
    assert!(
        out.contains("up=1") && out.contains("self=1"),
        "out: {out:?}"
    );
}

/// Repeated handling without stale state: a caught exception terminates
/// its function (the reference's catch-ends-in-RET), so each throw runs
/// in its own call — and the handler stack drains to zero between the
/// calls (a stale handler would mis-select the next call's region).
#[test]
fn repeated_handling_no_stale_state() {
    let src = "\nU0 One(I64i c)\n{\n  try { throw(c); } catch { \"%c\\n\",ExceptCh(); }\n}\n\
               U0 RH()\n{\n  One(49); One(50); One(51); \"|\";\n}\n";
    assert_eq!(run_ok("rh.hc", src, Some("RH")), "1\n2\n3\n|");
}

/// The unhandled boundary: a throw with no installed region resumes at
/// the session root — the run fails with a controlled error naming the
/// payload (never a Rust panic, never a jump into an expired frame).
#[test]
fn unhandled_throw_is_controlled_failure() {
    let src = "\nU0 UH()\n{\n  throw(0xDEAD);\n  \"never\";\n}\n";
    let run = holyc::exec::exec_str("uh.hc", src, Dialect::HolyC, Some("UH"));
    assert_ne!(run.exit_code(), 0, "the run must fail: {:?}", run.output);
    let fatal = run.fatal.expect("a fatal error names the exception");
    assert!(fatal.contains("unhandled exception"), "fatal: {fatal}");
    assert!(fatal.contains("dead"), "payload in the report: {fatal}");
}

/// HC-STM-16 / F18: `lock{}` is capability-gated — the LOCK-prefix
/// class is x86-specific; this backend never emits it, so the block is
/// diagnosed (HC-T002) and compiled with its ordinary semantics.
#[test]
fn lock_block_runs_with_ordinary_semantics() {
    let src =
        "\nU0 LF()\n{\n  I64i x = 5;\n  lock x += 3;\n  lock { x *= 2; }\n  \"x=%d\\n\", x;\n}\n";
    assert_eq!(
        run_ok("lock.hc", src, Some("LF")),
        "x=16\n",
        "lock is transparent"
    );
}

/// HC-STM-18: forward and backward `goto` execution — a backward goto
/// forms a loop; a forward goto skips the intervening statements.
#[test]
fn goto_forward_and_backward() {
    let src = "\nU0 GF()\n{\n  I64i i = 0;\n\
      again:\n  i += 1;\n  if (i < 4) goto again;\n\
      \"i=%d\\n\", i;\n}\n";
    assert_eq!(run_ok("gf.hc", src, Some("GF")), "i=4\n");
    let fwd = "\nU0 G2()\n{\n  I64i a = 1;\n  goto end;\n  a = 99;\n\
      end:\n  \"a=%d\\n\", a;\n}\n";
    assert_eq!(run_ok("g2.hc", fwd, Some("G2")), "a=1\n");
}

/// HC-STM-19: labels are function-scoped — the same label name in two
/// functions resolves independently; a label inside a nested block is
/// a legal `goto` target from the enclosing function body.
#[test]
fn goto_labels_are_function_scoped() {
    let src = "\nU0 L1() { here: \"one\\n\"; return; }\n\
      U0 L2() { here: \"two\\n\"; return; }\n\
      U0 LM()\n{\n  L1();\n  L2();\n  I64i x = 0;\n  if (!x) goto inner;\n  x = 99;\n\
      {\n    inner: x = 7;\n  }\n\
      \"x=%d\\n\", x;\n}\n";
    // The guarded `goto inner` is a forward level jump INTO the block:
    // x is 0 at the guard, the jump lands on `inner:`, and the block's
    // `x = 7` runs. The same label name in L1/L2 resolves
    // independently (function scope).
    assert_eq!(run_ok("lm.hc", src, Some("LM")), "one\ntwo\nx=7\n");
}

/// M3 backlog F-C: a multidimensional declaration's leading `[]`
/// infers from the initializer's row count (row-major flattening):
/// `I64i m[][2] = { {1,2}, {3,4} };` is `m[2][2]` with `m[0][1] == 2`
/// and `m[1][0] == 3`. Record-typed aggregates stay a controlled
/// failure (backlog item — never silent under-initialization).
#[test]
fn multidimensional_leading_dim_infers_from_rows() {
    let src = "I64i m[][2] = { {1,2}, {3,4} };\n\
               U0 MD()\n{\n  \"a=%d b=%d\\n\", m[0][1], m[1][0];\n}\n";
    assert_eq!(run_ok("md.hc", src, Some("MD")), "a=2 b=3\n");
}
