// SPDX-License-Identifier: AGPL-3.0-only
//! Regression tests pinning each diagnostic's numeric ID to the reference
//! message the catalog renders for it.
//!
//! The parser's `p_diag` constants and the catalog in
//! `holyc_frontend::diag::catalog` must agree on the ID of every condition.
//! A past off-by-one in the statement/declaration-error region made the
//! parser emit IDs that rendered the *wrong* reference message — a missing
//! `end:` rendered "Missing 'catch' at", and `break` outside a loop rendered
//! "Not in fun.  Can't return a val ". These cases pin the rendered ID *and*
//! message together so the drift cannot recur silently: changing either side
//! without the other fails here.

use holyc::driver;
use holyc_frontend::diag::Dialect;

/// `(fixture source, expected `HC-D###` id, expected reference-message
/// substring)`. Messages are verbatim from the catalog (including the
/// reference's trailing spaces and the double space in ID 25).
const CASES: &[(&str, &str, &str)] = &[
    (
        "U0 F(I64 x) { switch (x) { start: a=1; } }\n",
        "HC-D021",
        "Missing 'end' at ",
    ),
    ("U0 F() { try { a=1; } }\n", "HC-D022", "Missing 'catch' at"),
    ("break;\n", "HC-D024", "'break' not allowed"),
    ("return 1;\n", "HC-D025", "Not in fun.  Can't return a val "),
    ("F32 x;\n", "HC-D034", "Expecting type at "),
    (
        "U0 Bad(U8 arr[10]) { }\n",
        "HC-D030",
        "No arrays in fun args at ",
    ),
    (
        "class A { U8 a; };\nclass C : A, B { U8 c; };\n",
        "HC-D015",
        "Only one base class allowed at this time at ",
    ),
    ("top:\n", "HC-D027", "No global labels at "),
    (
        "U0 F() { extern void G(); }\n",
        "HC-D029",
        "Not allowed in fun",
    ),
    ("U0 F() { I64 ***** x; }\n", "HC-D032", "Too many *'s at "),
    (
        "U0 F() { x=(I64i)y; }\n",
        "HC-D010",
        "Use TempleOS postfix typecasting at ",
    ),
    (
        "U0 F() { I64 i; do i++ while (i<10) }\n",
        "HC-D044",
        "Missing ';' at",
    ),
    (
        "#define FOO(a) a+1\n",
        "HC-D060",
        "#define function macros are not supported ",
    ),
];

/// Every case renders its catalogued reference message under the expected ID.
#[test]
fn diagnostic_ids_render_reference_messages() {
    for (src, want_id, want_msg) in CASES {
        let run = driver::parse_str("t.hc", src, Dialect::HolyC);
        let got = run
            .diagnostics
            .first()
            .unwrap_or_else(|| panic!("expected a diagnostic for {src:?}"));
        assert!(
            got.contains(want_id),
            "{src:?}: expected {want_id} in {got:?}"
        );
        assert!(
            got.contains(want_msg),
            "{src:?}: expected message {want_msg:?} in {got:?}"
        );
    }
}
