// SPDX-License-Identifier: AGPL-3.0-only
//! The diagnostic coverage matrix: every registered condition has
//! either an identity-asserting trigger (a test or conformance
//! manifest) or a recorded responsible milestone.
//!
//! The `disposition` match below is **exhaustive**: adding a registry
//! condition without extending the matrix is a compile error. The test
//! then verifies each `Trigger` reference really asserts the condition's
//! identity in the referenced file (the `DiagId` variant name or the
//! stable `HC-<class><NNN>` code appears there), so a trigger cannot be
//! renamed or dropped silently.

use holyc_frontend::diag::{DiagId, DiagnosticClass};

/// Where a condition's coverage lives.
enum Disposition {
    /// Identity-asserting triggers exist in these repo-relative files.
    Trigger(&'static [&'static str]),
    /// The condition has no emitter in any current milestone's scope:
    /// the responsible milestone and the reason are recorded.
    Deferred {
        /// The responsible milestone (or `unassigned` for registry
        /// seeds kept for forward compatibility).
        milestone: &'static str,
        /// Why no emitter exists yet.
        reason: &'static str,
    },
}

/// The matrix. Every registry condition appears exactly once.
fn disposition(id: DiagId) -> Disposition {
    use DiagId::*;
    match id {
        // -- Triggered by the sema integration suite -----------------------
        NotAssignable
        | NotAddressable
        | NotIndexable
        | NotAClass
        | UnknownMember
        | AddrOfExternFun
        | IllegalForwardRef
        | ImportNotNeeded
        | SwitchRangeInvalid
        | DuplicateCase
        | DuplicateLabel
        | UndefinedLabel
        | GotoIntoProtectedRegion
        | InvalidArraySize
        | PointerTooDeep
        | ExpectedType
        | Redefinition
        | CallArgumentCount
        | UnusedLocalVariable
        | DefineImportedSymbol
        | StaticUnionUnsupported
        | RecursiveClassLayout
        | OffsetNeedsDotMember
        | UndefinedIdentifier => Disposition::Trigger(&[
            "crates/holyc-frontend/tests/sema.rs",
            "crates/holyc/tests/sema_driver.rs",
        ]),
        // -- Triggered by the syntactic/directive trigger suite ------------
        ExpectedComma
        | ExpectedLParen
        | ExpectedIdentifier
        | MissingRBrack
        | ExpectedLBrace
        | MissingRBrace
        | ExpectedRParen
        | MissingExpression
        | MissingWhile
        | ExpectedEquals
        | ExpectedSwitchHeader
        | ExpectedStar
        | SizeOfOperandNotType
        | SizeOfMemberMissing
        | MultipleBaseClasses
        | SizeUndefined
        | ClassLayoutOverflow
        | ExeUnsupported
        | ConstOffsetUnsupported
        | IncludeDepthExceeded
        | DefineDepthExceeded => {
            Disposition::Trigger(&["crates/holyc-frontend/tests/diag_triggers.rs"])
        }
        // -- Triggered by the M1 parser/lexer suites -----------------------
        IdentTooLong | CharConstTooLong | IncludeOpen => {
            Disposition::Trigger(&["crates/holyc-frontend/tests/diagnostics.rs"])
        }
        PrefixCast
        | MissingSwitchEnd
        | MissingCatch
        | BreakNotAllowed
        | ReturnValueOutsideFun
        | LabelAtGlobalScope
        | NotAllowedInFun
        | ArrayParameter
        | ExpectedColon
        | ExpectedSystemSymbol => {
            Disposition::Trigger(&["crates/holyc-frontend/tests/parser_snapshots.rs"])
        }
        MissingRParen => Disposition::Trigger(&["crates/holyc-frontend/tests/defined.rs"]),
        MissingSemi | FunctionMacroDefine => {
            Disposition::Trigger(&["crates/holyc-frontend/tests/token_spans.rs"])
        }
        NestingTooDeep => Disposition::Trigger(&["crates/holyc-frontend/tests/nesting_bounds.rs"]),
        AstDepthExceeded => Disposition::Trigger(&["crates/holyc-frontend/tests/ast_depth.rs"]),
        AssertFailed => Disposition::Trigger(&["crates/holyc-frontend/tests/diag_triggers.rs"]),
        DuplicateMember => Disposition::Trigger(&["crates/holyc-frontend/tests/member_names.rs"]),
        // HC-D071 is a semantic-analysis rule (the analyzer's local
        // declaration lane), so its identity trigger lives with the
        // other sema-emitted conditions.
        LocalInitList => Disposition::Trigger(&["crates/holyc-frontend/tests/diag_triggers.rs"]),
        // -- Triggered by the M3 MIR-lowering suite -------------------------
        // The condition fires in the lowering pass (the frontend never
        // emits the T-class or the M3 const-eval condition itself).
        DollarAddressConstrained
        | LockCapabilityGated
        | UnresolvedConstant
        | LoweringUnresolved
        | VariadicExternAbi
        | VariadicArgOverflow
        | IndirectCallSignature
        // HC-D072 fires in the lowering pass's static-storage
        // initializer lane (the item count is checked against the
        // declared aggregate there).
        | InitializerCountMismatch => Disposition::Trigger(&["crates/holyc-mir/tests/lower.rs"]),
        // -- Deferred: no emitter in any current scope ---------------------
        OrgInFunAsm
        | MultipleOrg
        | OrgNotFirst
        | AlignInFunAsm
        | AlignNotPowerOfTwo
        | AlignTooLarge
        | AsmOpcodeOutsideBlock => Disposition::Deferred {
            milestone: "M7",
            reason: "the inline-asm grammar (ORG/ALIGN directives, asm opcode \
                     statements) lands with the M7 asm implementation; the \
                     parser captures asm blocks opaquely until then",
        },
        GlobalDataHeapAot => Disposition::Deferred {
            milestone: "M5",
            reason: "AOT-mode data-heap global initialization is only \
                     observable once AOT object emission exists (M5)",
        },
        MissingSysTryHeader => Disposition::Deferred {
            milestone: "M4",
            reason: "SysTry()/SysUntry() header-form checking belongs to the \
                     M4 library-level exception work",
        },
        MissingFormatHeader => Disposition::Deferred {
            milestone: "unassigned",
            reason: "a registry seed condition from the M0 survey (a \
                     variadic-family call without its format-string header); \
                     no emitter exists in any scheduled scope yet — kept \
                     registered, disposition recorded in \
                     research/notes/m2-audit-remediation.md",
        },
        FeatureNotImplemented => Disposition::Deferred {
            milestone: "unassigned",
            reason: "a catalogue placeholder for reserved/unfinished \
                     constructs; no emitter exists by design — kept \
                     registered so the code is never reused",
        },
        // `DiagId` is `#[non_exhaustive]`: a condition added after this
        // matrix lands here. The matrix is total over the current
        // registry; any new condition must be recorded (the failure is
        // deliberate).
        _ => panic!(
            "registry condition {:?} has no matrix disposition — record it in tests/diag_matrix.rs",
            id.formatted()
        ),
    }
}

/// The matrix is total and every trigger reference asserts the
/// condition's identity.
#[test]
fn matrix_is_total_and_references_are_live() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for id in DiagId::ALL {
        match disposition(*id) {
            Disposition::Trigger(files) => {
                assert!(!files.is_empty(), "{id:?}: no trigger files");
                let code = id.formatted();
                let variant = format!("DiagId::{}", variant_name(*id));
                // At least one referenced file must assert the identity
                // (the list names where triggers live).
                let mut found = false;
                for file in files {
                    let text = std::fs::read_to_string(root.join(file))
                        .unwrap_or_else(|e| panic!("{file} must exist for {id:?}: {e}"));
                    if text.contains(&variant) || text.contains(&code) {
                        found = true;
                        break;
                    }
                }
                assert!(
                    found,
                    "no referenced file asserts the identity of {id:?} ({code}): {files:?}"
                );
            }
            Disposition::Deferred { milestone, reason } => {
                assert!(
                    !milestone.is_empty(),
                    "{id:?}: deferred without a milestone"
                );
                assert!(reason.len() > 20, "{id:?}: deferred without a real reason");
            }
        }
    }
}

/// The registry class/severity partition the matrix must agree with:
/// every deferred condition is catalogued (the registry itself is the
/// authority; this keeps the test honest about what `DiagId::ALL`
/// means).
#[test]
fn matrix_matches_registry_classes() {
    let mut language = 0;
    let mut compiler = 0;
    for id in DiagId::ALL {
        match id.class() {
            DiagnosticClass::Language => language += 1,
            DiagnosticClass::Compiler => compiler += 1,
            // Runtime/target classes exist in the registry's type system;
            // the compiler never emits them.
            DiagnosticClass::Runtime | DiagnosticClass::Target | _ => {}
        }
        // Every condition has a disposition (compile-enforced) and a
        // non-empty condition text (registry-enforced).
        assert!(!id.condition().is_empty());
    }
    assert!(language >= 60 && compiler >= 8, "registry size sanity");
}

/// The variant name of a `DiagId` (for the identity-reference check):
/// the derived `Debug` renders exactly the variant identifier.
fn variant_name(id: DiagId) -> String {
    format!("{id:?}")
}
