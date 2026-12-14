// SPDX-License-Identifier: AGPL-3.0-only
//! End-to-end diagnostic-identity tests: each construct below must emit the
//! expected diagnostic condition (its stable `HC-D###` code), and the run's
//! exit status must reflect error severity.
//!
//! These assert diagnostic *identity* and exit behavior — never message
//! wording. Messages are original and are not part of the conformance
//! surface (see `AGENTS.md`, Design principles); the stable codes are.

use holyc::driver;
use holyc_frontend::dialect::Dialect;

/// `(fixture source, expected diagnostic code)`.
const CASES: &[(&str, &str)] = &[
    (
        "U0 F(I64 x) { switch (x) { start: a=1; } }\n",
        "HC-D021", // switch 'start:' group without 'end:'
    ),
    ("U0 F() { try { a=1; } }\n", "HC-D022"), // try without catch
    ("break;\n", "HC-D024"),                  // break outside loop/switch
    ("return 1;\n", "HC-D025"),               // return-with-value at file scope
    ("F32 x;\n", "HC-D034"),                  // unimplemented type -> expected type
    ("U0 Bad(U8 arr[10]) { }\n", "HC-D030"),  // array parameter
    ("class A { U8 a; };\nclass C : A, B { U8 c; };\n", "HC-D015"), // second base class
    ("top:\n", "HC-D027"),                    // label at global scope
    ("U0 F() { extern void G(); }\n", "HC-D029"), // global-only decl in function
    ("U0 F() { I64 ***** x; }\n", "HC-D032"), // pointer too deep
    ("U0 F() { x=(I64i)y; }\n", "HC-D010"),   // prefix cast
    ("U0 F() { I64 i; do i++ while (i<10) }\n", "HC-D044"), // do..while missing trailing ';'
    ("#define FOO(a) a+1\n", "HC-D060"),      // function-like #define
];

/// Each case emits its expected diagnostic identity and exits nonzero.
#[test]
fn constructs_emit_expected_diagnostic_identities() {
    for (src, want) in CASES {
        let run = driver::parse_str("t.hc", src, Dialect::HolyC);
        assert!(
            run.diag_ids.iter().any(|id| id == want),
            "{src:?}: expected {want} among {:?}\nrendered: {:?}",
            run.diag_ids,
            run.diagnostics
        );
        assert_eq!(
            run.exit_code(),
            1,
            "{src:?}: an error-severity diagnostic must exit 1"
        );
    }
}

/// A clean program emits no diagnostics and exits zero.
#[test]
fn clean_program_exits_zero() {
    let run = driver::parse_str("t.hc", "U0 F(I64 x) { return x; }\n", Dialect::HolyC);
    assert!(run.diag_ids.is_empty(), "unexpected: {:?}", run.diag_ids);
    assert_eq!(run.exit_code(), 0);
}
