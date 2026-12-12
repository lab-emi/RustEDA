// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

//! Rules on the sources of the crate (`docs/specs/studio/README.md`).

use std::path::{Path, PathBuf};

fn read(rel: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)).unwrap()
}

fn collect_rs(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

// STUDIO-REQ-0240: the headless model never names the user-interface framework, the framework
// is an optional dependency of the `gui` feature only, and the front end is compiled only
// with that feature.
#[test]
fn model_has_no_gui_dependency() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/model");
    let files = collect_rs(&dir);
    for path in &files {
        let text = std::fs::read_to_string(path).unwrap();
        assert!(
            !text.contains("gpui"),
            "{} names the GUI framework",
            path.display()
        );
    }
    assert!(files.len() >= 10);
    let manifest = read("Cargo.toml");
    assert!(manifest.contains("gpui = { workspace = true, optional = true }"));
    assert!(manifest.contains("gui = [\"dep:gpui\""));
    let lib = read("src/lib.rs");
    assert!(lib.contains("#[cfg(feature = \"gui\")]\npub mod gui;"));
}

// Rule 3.1: the headless model never uses Rc<RefCell<_>> graphs.
#[test]
fn model_has_no_rc_refcell() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/model");
    for path in collect_rs(&dir) {
        let text = std::fs::read_to_string(&path).unwrap();
        for (idx, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            assert!(
                !code.contains("RefCell") && !code.contains("std::rc::Rc") && !code.contains("Rc<"),
                "{}:{} uses Rc/RefCell in headless model",
                path.display(),
                idx + 1
            );
        }
    }
}

// STUDIO-REQ-0004: the GUI front end never mutates workspace tables directly.
#[test]
fn gui_never_mutates_workspace() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gui");
    for path in collect_rs(&dir) {
        let text = std::fs::read_to_string(&path).unwrap();
        for forbidden in [
            "Workspace::init",
            "Workspace::commit",
            "Workspace::revert",
            "write_table",
        ] {
            assert!(
                !text.contains(forbidden),
                "{} directly mutates workspace via `{forbidden}`",
                path.display()
            );
        }
    }
}

// STUDIO-REQ-0241 + ADR-06: of the RustEDA crates, the workbench uses only core, workspace, and
// the tool-neutral semantic focus channel.
#[test]
fn uses_core_and_workspace_only() {
    let manifest = read("Cargo.toml");
    let deps: Vec<&str> = manifest
        .lines()
        .filter(|l| l.starts_with("rusteda-"))
        .map(|l| l.split(['.', ' ', '=']).next().unwrap_or(""))
        .collect();
    assert_eq!(deps, ["rusteda-core", "rusteda-focus", "rusteda-workspace"]);
}
