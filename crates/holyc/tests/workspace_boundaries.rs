// SPDX-License-Identifier: AGPL-3.0-only
//! Workspace boundary and licensing rules (`docs/01-architecture.md` §10,
//! §11). These tests enforce, mechanically, the documented dependency
//! arrows and license split — they fail if a future change quietly
//! violates the architecture (e.g. the runtime picking up a Cranelift
//! dependency, or `holy-asm` growing a compiler dependency).

use std::process::Command;

fn cargo_tree(pkg: &str) -> String {
    cargo_tree_depth(pkg, None)
}

fn cargo_tree_depth(pkg: &str, depth: Option<u32>) -> String {
    let mut args = vec![
        "tree".to_string(),
        "-p".into(),
        pkg.into(),
        "--prefix".into(),
        "none".into(),
    ];
    if let Some(d) = depth {
        args.push("--depth".into());
        args.push(d.to_string());
    }
    let out = Command::new("cargo")
        .args(&args)
        .output()
        .expect("cargo tree must run in the dev environment");
    assert!(
        out.status.success(),
        "cargo tree -p {pkg} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn depends_on(tree: &str, dep: &str) -> bool {
    // cargo tree lines look like "├── holyc-frontend v0.0.0 (path+file:///...)"
    // or "holyc-frontend v0.0.0" for the root; match `<dep> v`.
    tree.lines()
        .any(|l| l.contains(&format!("{dep} v")) || l.contains(&format!("{dep}@")))
}

/// `holy-asm` is an independently usable assembler library: it must depend
/// on nothing in the workspace (and, at M0, on nothing at all).
#[test]
fn holy_asm_is_independent() {
    let tree = cargo_tree("holy-asm");
    for workspace_crate in [
        "holyc",
        "holyc-frontend",
        "holyc-mir",
        "holyc-codegen",
        "holyc-runtime",
    ] {
        assert!(
            !depends_on(&tree, workspace_crate),
            "holy-asm must not depend on {workspace_crate}:\n{tree}"
        );
    }
}

/// `holyc-runtime` is the permissive, freestanding runtime: zero
/// dependencies of any kind (no std, no allocator, no libc, no Cranelift,
/// no AGPL crates).
#[test]
fn runtime_has_zero_dependencies() {
    let tree = cargo_tree("holyc-runtime");
    let deps: Vec<&str> = tree
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    // The tree contains exactly the root package line.
    assert_eq!(
        deps.len(),
        1,
        "holyc-runtime must have no dependencies, got:\n{tree}"
    );
    assert!(deps[0].starts_with("holyc-runtime v"), "{tree}");
}

/// Dependency arrows point downward only (§11): MIR must not depend on
/// codegen or the driver; codegen must not depend on the frontend or the
/// driver.
///
/// The rule constrains the *declared* arrows (direct dependencies):
/// the transitive closure is the architecture's own pipeline layering
/// (frontend → mir → codegen), so a closure check would forbid the
/// pipeline the architecture documents. What must never appear is a
/// crate *declaring* an arrow across its layer (e.g. codegen reaching
/// into the frontend's AST/Analysis instead of consuming MIR).
#[test]
fn dependency_arrows_point_downward() {
    let mir = cargo_tree_depth("holyc-mir", Some(1));
    for forbidden in ["holyc-codegen", "holyc "] {
        assert!(
            !depends_on(&mir, forbidden.trim()),
            "holyc-mir must not depend on {forbidden:?}:\n{mir}"
        );
    }
    let codegen = cargo_tree_depth("holyc-codegen", Some(1));
    for forbidden in ["holyc-frontend", "holyc "] {
        assert!(
            !depends_on(&codegen, forbidden.trim()),
            "holyc-codegen must not depend on {forbidden:?}:\n{codegen}"
        );
    }
}

/// The license split (D11): compiler-side crates are AGPL-3.0-only; the
/// runtime is permissively licensed. Checked against the manifests via
/// `cargo metadata`-free text inspection of each Cargo.toml.
#[test]
fn license_split_is_correct() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let crates_dir = manifest_dir.parent().expect("crates/");
    let expected = [
        ("holyc", "AGPL-3.0-only"),
        ("holyc-frontend", "AGPL-3.0-only"),
        ("holyc-mir", "AGPL-3.0-only"),
        ("holyc-codegen", "AGPL-3.0-only"),
        ("holy-asm", "AGPL-3.0-only"),
        ("holyc-runtime", "MIT OR Apache-2.0"),
    ];
    for (name, license) in expected {
        let toml_path = crates_dir.join(name).join("Cargo.toml");
        let text = std::fs::read_to_string(&toml_path)
            .unwrap_or_else(|e| panic!("reading {}: {e}", toml_path.display()));
        if name == "holyc-runtime" {
            assert!(
                text.contains(&format!("license = \"{license}\"")),
                "{name} must declare license = \"{license}\" directly"
            );
        } else {
            // Compiler crates inherit the workspace license; verify the
            // inheritance chain resolves to AGPL-3.0-only.
            assert!(
                text.contains("license.workspace = true"),
                "{name} must inherit the workspace license"
            );
        }
    }
    let root = std::fs::read_to_string(crates_dir.parent().unwrap().join("Cargo.toml"))
        .expect("workspace manifest");
    assert!(
        root.contains("license = \"AGPL-3.0-only\""),
        "workspace license must be AGPL-3.0-only"
    );
}

/// Q6/Q14 resolution: the license *texts* exist and match the SPDX
/// identifiers declared by the manifests (verified 2026-12-13).
#[test]
fn license_texts_match_spdx_identifiers() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo = manifest_dir.parent().unwrap().parent().unwrap();

    // AGPL-3.0-only (compiler crates): the repo-root LICENSE must be the
    // GNU AGPL v3 text. (It is the owner's pre-existing file; a cosmetic
    // line-wrap in the appendix differs from the current gnu.org snapshot —
    // substantively identical, see research/notes/m0-implementation.md.)
    let agpl = std::fs::read_to_string(repo.join("LICENSE")).expect("root LICENSE");
    assert!(
        agpl.contains("GNU AFFERO GENERAL PUBLIC LICENSE") && agpl.contains("Version 3"),
        "root LICENSE must be the GNU AGPL v3 text"
    );

    // MIT OR Apache-2.0 (holyc-runtime): both texts must be present.
    let runtime = manifest_dir.join("..").join("holyc-runtime");
    let mit =
        std::fs::read_to_string(runtime.join("LICENSE-MIT")).expect("holyc-runtime/LICENSE-MIT");
    assert!(
        mit.contains("Permission is hereby granted, free of charge")
            && mit.contains("THE SOFTWARE IS PROVIDED"),
        "LICENSE-MIT must be the MIT permission text"
    );
    let apache = std::fs::read_to_string(runtime.join("LICENSE-APACHE"))
        .expect("holyc-runtime/LICENSE-APACHE");
    assert!(
        apache.contains("Apache License") && apache.contains("Version 2.0"),
        "LICENSE-APACHE must be the Apache-2.0 text"
    );

    // No third-party copyright claims may ride along in our license texts
    // (the MIT slot uses the official <year>/<copyright holders> placeholders
    // until the owner fills them in — fabricating attribution is forbidden).
    assert!(
        mit.contains("<copyright holders>"),
        "LICENSE-MIT must keep the placeholder attribution line"
    );
    assert!(
        !apache.contains("The Rust Project") && !apache.contains("libc"),
        "LICENSE-APACHE must not carry third-party attribution"
    );
}

/// Every crate source file carries the SPDX header matching its license
/// class (roadmap M0 item 2).
#[test]
fn spdx_headers_present() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let crates_dir = manifest_dir.parent().expect("crates/");
    let mut checked = 0;
    let mut stack = vec![crates_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir)
            .expect("readable crates dir")
            .flatten()
        {
            let path = e.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|x| x == "rs") {
                let first = std::fs::read_to_string(&path)
                    .unwrap()
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_string();
                let is_runtime = path.starts_with(crates_dir.join("holyc-runtime"));
                let expected = if is_runtime {
                    "// SPDX-License-Identifier: MIT OR Apache-2.0"
                } else {
                    "// SPDX-License-Identifier: AGPL-3.0-only"
                };
                assert_eq!(
                    first.trim_end(),
                    expected,
                    "{}: first line must be the SPDX header",
                    path.display()
                );
                checked += 1;
            }
        }
    }
    assert!(
        checked >= 10,
        "expected the M0 crate sources, checked {checked}"
    );
}
