// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

//! Dependency edges between the workspace crates (the layout rules, Rule 1.3) and of the shared
//! crates of the RustEDA tools.
//!
//! By group: `core` ← `formats` ← `engines` ← `gui`, `apps`; `verify` uses only `core` and
//! `formats` (other verification crates only as development dependencies); engines never use one
//! another; nothing depends on `apps`. Development dependencies of `core`, `formats` and `engines`
//! may also name verification crates (fixtures). Crates below `gui` and `apps` use no
//! user-interface crate (by name prefix, so that a toolkit's companion crates count too).
//!
//! The shared crates form their own layer below the tools ([`SHARED_DEPS`]): of the workspace
//! crates, `rusteda-core` uses none, `rusteda-workspace`, `rusteda-formats` and `rusteda-compute`
//! use only `rusteda-core`, and `rusteda-cli` uses only shared crates, in every kind of
//! dependency. GPU bindings ([`GPU_PREFIXES`]) are dependencies of `rusteda-compute` only.
//!
//! The workbench ([`STUDIO`]) uses only `rusteda-core` and `rusteda-workspace` of the workspace
//! crates (plan §2), and its user-interface crates are optional normal dependencies, turned on by
//! its `gui` feature, so that its headless model builds and is tested without them.

use super::Report;
use super::manifest::{self, Kind};
use std::collections::BTreeMap;
use std::path::Path;

/// Name prefixes of user-interface crates (a prefix matches the name itself and names continuing
/// with `-` or `_`): only `gui` and `apps` crates may use them.
const UI_PREFIXES: [&str; 9] = [
    "gpui",
    "egui",
    "eframe",
    "epaint",
    "ecolor",
    "emath",
    "winit",
    "ratatui",
    "crossterm",
];

/// Name prefixes of GPU binding crates: only [`COMPUTE`] may use them.
const GPU_PREFIXES: [&str; 5] = ["cudarc", "objc2", "cubecl", "wgpu", "metal"];

/// Name prefixes of Python and ML framework crates: forbidden by Rule 1.3.
const PYTHON_ML_PREFIXES: [&str; 10] = [
    "pyo3",
    "rustpython",
    "tch",
    "candle",
    "ort",
    "burn",
    "tract",
    "tensorflow",
    "onnxruntime",
    "numpy",
];

/// The shared crate that holds every GPU binding.
const COMPUTE: &str = "rusteda-compute";

/// The workspace crates each shared crate may depend on.
const SHARED_DEPS: [(&str, &[&str]); 8] = [
    ("rusteda-ams-contract", &[]),
    ("rusteda-focus", &[]),
    ("rusteda-rf-contract", &[]),
    ("rusteda-core", &[]),
    ("rusteda-workspace", &["rusteda-core"]),
    ("rusteda-compute", &["rusteda-core"]),
    ("rusteda-formats", &["rusteda-core"]),
    (
        "rusteda-cli",
        &[
            "rusteda-core",
            "rusteda-workspace",
            "rusteda-compute",
            "rusteda-formats",
            "rusteda-studio",
            "rusteda-flow",
        ],
    ),
];

/// The workbench and the workspace crates it may use (plan §2).
const STUDIO: (&str, &[&str]) = (
    "rusteda-studio",
    &["rusteda-core", "rusteda-workspace", "rusteda-focus"],
);

/// True when `name` is `prefix` or continues it with `-` or `_`.
fn has_prefix(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['-', '_']))
}

fn is_ui(name: &str) -> bool {
    UI_PREFIXES.iter().any(|p| has_prefix(name, p))
}

fn is_gpu_binding(name: &str) -> bool {
    GPU_PREFIXES.iter().any(|p| has_prefix(name, p))
}

fn is_python_or_ml(name: &str) -> bool {
    PYTHON_ML_PREFIXES.iter().any(|p| has_prefix(name, p))
}

fn is_exact_version_pin(version: &str) -> bool {
    let Some(rest) = version.trim().strip_prefix('=') else {
        return false;
    };
    !rest.is_empty()
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
}

fn is_exact_git_rev(rev: &str) -> bool {
    rev.len() == 40 && rev.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Extracts `allow-git = [...]` URLs under `[sources]` in `deny.toml`, if `deny.toml` exists.
fn deny_allowed_git(root: &Path) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(root.join("deny.toml")).ok()?;
    let mut in_sources = false;
    let mut collecting = false;
    let mut buf = String::new();
    for raw in text.lines() {
        let mut quote: Option<char> = None;
        let mut end = raw.len();
        for (i, c) in raw.char_indices() {
            match quote {
                Some(q) if c == q => quote = None,
                Some(_) => {}
                None if c == '"' || c == '\'' => quote = Some(c),
                None if c == '#' => {
                    end = i;
                    break;
                }
                None => {}
            }
        }
        let line = raw[..end].trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_sources = line[1..line.len() - 1].trim() == "sources";
            collecting = false;
            continue;
        }
        if !in_sources {
            continue;
        }
        if !collecting {
            if let Some(rest) = line.strip_prefix("allow-git")
                && let Some(rhs) = rest.trim_start().strip_prefix('=')
            {
                let rhs = rhs.trim_start();
                if rhs.starts_with('[') {
                    buf.push_str(rhs);
                    if rhs.contains(']') {
                        break;
                    }
                    collecting = true;
                }
            }
        } else {
            buf.push(' ');
            buf.push_str(line);
            if line.contains(']') {
                break;
            }
        }
    }
    let mut urls = Vec::new();
    let mut chars = buf.chars();
    while let Some(c) = chars.next() {
        if c == '"' || c == '\'' {
            let mut s = String::new();
            for ch in chars.by_ref() {
                if ch == c {
                    break;
                }
                s.push(ch);
            }
            urls.push(s);
        }
    }
    Some(urls)
}

fn check_pin(
    at: &str,
    pkg: &str,
    version: Option<&str>,
    git: Option<&str>,
    rev: Option<&str>,
    floating_git_ref: bool,
    allowed_git: Option<&[String]>,
    r: &mut Report,
) {
    if let Some(v) = version
        && !is_exact_version_pin(v)
    {
        r.errors.push(format!(
            "{at}: {pkg} version {v:?} must be an exact pin (`=x.y.z`), Dependencies policy"
        ));
    }
    if let Some(url) = git {
        if floating_git_ref {
            r.errors.push(format!(
                "{at}: {pkg} git dependency must pin an exact `rev`, never `branch` or `tag`"
            ));
        } else if !rev.is_some_and(is_exact_git_rev) {
            r.errors.push(format!(
                "{at}: {pkg} git dependency must pin a 40-char lowercase hex `rev`"
            ));
        }
        if let Some(allowed) = allowed_git
            && !allowed.iter().any(|a| a == url)
        {
            r.errors.push(format!(
                "{at}: {pkg} git source {url:?} is not listed in deny.toml [sources].allow-git"
            ));
        }
    }
}

/// A workspace crate: its manifest path and group.
struct Member {
    manifest: String,
    group: String,
}

/// Groups a crate of `group` may depend on through a dependency of `kind`.
fn allowed_groups(group: &str, kind: Kind) -> &'static [&'static str] {
    let dev = kind == Kind::Dev;
    match group {
        "core" if dev => &["core", "formats", "verify"],
        "core" => &["core"],
        "formats" if dev => &["core", "formats", "verify"],
        "formats" => &["core", "formats"],
        "engines" if dev => &["core", "formats", "verify"],
        "engines" => &["core", "formats"],
        "verify" if dev => &["core", "formats", "verify"],
        "verify" => &["core", "formats"],
        "gui" | "apps" => &["core", "formats", "engines", "verify", "gui", "apps"],
        _ => &[],
    }
}

/// Checks every crate manifest in `files`; `[workspace.dependencies]` renames of the root manifest
/// apply to members that inherit a dependency. GPU bindings are looked for in every manifest.
pub(super) fn check(root: &Path, files: &[String], r: &mut Report) {
    let ws = manifest::workspace_deps(root);
    let allowed_git = deny_allowed_git(root);
    for (key, dep) in &ws {
        let at = format!("Cargo.toml:{} [workspace.dependencies]", dep.line);
        if is_python_or_ml(&dep.package) {
            r.errors.push(format!(
                "{at}: workspace must not depend on {} (Python and ML crates are forbidden, Rule 1.3)",
                dep.package
            ));
        }
        check_pin(
            &at,
            key,
            dep.version.as_deref(),
            dep.git.as_deref(),
            dep.rev.as_deref(),
            dep.floating_git_ref,
            allowed_git.as_deref(),
            r,
        );
    }
    let mut members: BTreeMap<String, Member> = BTreeMap::new();
    let mut parsed = Vec::new();
    for f in files {
        let parts: Vec<&str> = f.split('/').collect();
        if f != "Cargo.toml" && !f.ends_with("/Cargo.toml") {
            continue;
        }
        let m = manifest::load_member(root, f, &ws);
        let group = match parts.as_slice() {
            ["crates", group, _, "Cargo.toml"] => group.to_string(),
            // Other manifests (the workspace root, `xtask`) are checked for GPU bindings only.
            _ => String::new(),
        };
        if !group.is_empty()
            && let Some(name) = &m.name
        {
            members.insert(
                name.clone(),
                Member {
                    manifest: f.clone(),
                    group: group.clone(),
                },
            );
        }
        parsed.push((f.clone(), group, m));
    }
    for (f, group, m) in &parsed {
        let me = m.name.as_deref().unwrap_or(f);
        let shared = SHARED_DEPS.iter().find(|(n, _)| *n == me);
        for d in &m.deps {
            let q = d.package.as_str();
            let at = format!("{f}:{} [{}]", d.line, d.kind.section());
            check_pin(
                &at,
                q,
                d.version.as_deref(),
                d.git.as_deref(),
                d.rev.as_deref(),
                d.floating_git_ref,
                allowed_git.as_deref(),
                r,
            );
            let mut deny = |why: &str| {
                r.errors
                    .push(format!("{at}: {me} must not depend on {q} ({why})"));
            };
            if is_python_or_ml(q) {
                deny("Python and ML crates are forbidden, Rule 1.3");
                continue;
            }
            if matches!(
                me,
                "rusteda-ams-contract" | "rusteda-focus" | "rusteda-rf-contract"
            ) && (q == COMPUTE
                || q.starts_with("rustsim")
                || q.starts_with("rustspice")
                || (me == "rusteda-rf-contract"
                    && (q.starts_with("rustems")
                        || q.starts_with("rustschem")
                        || q.starts_with("rustlayout")
                        || q.starts_with("rustrcx")
                        || q.starts_with("rustdrc")
                        || q.starts_with("rustlvs"))))
            {
                deny("wire contracts do not depend on simulators or GPU compute");
                continue;
            }
            if me != COMPUTE && is_gpu_binding(q) {
                deny("GPU bindings are used only by rusteda-compute, RustEDA contract 1");
                continue;
            }
            if group.is_empty() {
                continue;
            }
            if group != "gui" && group != "apps" && is_ui(q) {
                deny("user-interface crates are used only by gui and apps crates, Rule 1.3");
                continue;
            }
            if me == STUDIO.0 && d.kind == Kind::Normal && is_ui(q) && !d.optional {
                deny(
                    "the workbench's user-interface crates are optional, so that its model builds \
                     without them",
                );
                continue;
            }
            let Some(t) = members.get(q) else {
                continue;
            };
            if t.group == "apps"
                && !(me == "rusteda-cli" && matches!(q, "rusteda-flow" | "rusteda-studio"))
            {
                deny("nothing depends on an apps crate, the layout rules");
            } else if me == STUDIO.0 && !STUDIO.1.contains(&q) {
                deny(&format!(
                    "of the workspace crates, {me} uses only {}, plan §2",
                    STUDIO.1.join(", ")
                ));
            } else if let Some((_, ok)) = shared
                && !ok.contains(&q)
            {
                deny(&if ok.is_empty() {
                    format!("{me} uses no other workspace crate, RustEDA contract 1")
                } else {
                    format!(
                        "of the workspace crates, {me} uses only {}, RustEDA contract 1",
                        ok.join(", ")
                    )
                });
            } else if group == "engines" && t.group == "engines" {
                deny("engines never depend on another engine, the layout rules");
            } else if group == "verify" && t.group == "engines" {
                deny("verification crates never depend on an engine, Rule 8.2");
            } else if !allowed_groups(group, d.kind).contains(&t.group.as_str()) {
                deny(&format!(
                    "a {group} crate does not depend on the {} group ({}), the layout rules",
                    t.group, t.manifest
                ));
            }
        }
    }
    for f in files {
        if f.starts_with("crates/verify/")
            && f.ends_with("-check/src/lib.rs")
            && let Ok(text) = std::fs::read_to_string(root.join(f))
            && !text.contains("#![forbid(unsafe_code)]")
        {
            r.errors.push(format!(
                "{f}: checker crate must carry #![forbid(unsafe_code)], Rule 8.2"
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Tree, manifest};

    /// A tree with the crates of the workspace, the shared crates that come later, a second engine,
    /// a user-interface crate and the given extra dependency lines.
    fn tree(tag: &str, extra: &[(&str, &str, &str)]) -> Tree {
        let t = Tree::new(tag);
        let crates = [
            ("core/rusteda-core", "rusteda-core"),
            ("core/rusteda-ams-contract", "rusteda-ams-contract"),
            ("core/rusteda-focus", "rusteda-focus"),
            ("core/rusteda-rf-contract", "rusteda-rf-contract"),
            ("core/rusteda-workspace", "rusteda-workspace"),
            ("core/rusteda-compute", "rusteda-compute"),
            ("formats/rusteda-formats", "rusteda-formats"),
            ("engines/demo-engine", "demo-engine"),
            ("engines/demo", "demo-other"),
            ("verify/demo-check", "demo-check"),
            ("verify/demo-fixtures", "demo-fixtures"),
            ("gui/view", "demo-view"),
            ("apps/demo-cli", "demo-cli"),
            ("apps/rusteda-cli", "rusteda-cli"),
            ("apps/rusteda-studio", "rusteda-studio"),
        ];
        for (dir, name) in crates {
            let mut rest = String::new();
            for (who, section, line) in extra {
                if *who == name {
                    rest.push_str(&format!("[{section}]\n{line}\n\n"));
                }
            }
            t.file(&format!("crates/{dir}/Cargo.toml"), &manifest(name, &rest));
        }
        let mut rest = String::new();
        for (who, section, line) in extra {
            if *who == "xtask" {
                rest.push_str(&format!("[{section}]\n{line}\n\n"));
            }
        }
        t.file("xtask/Cargo.toml", &manifest("xtask", &rest));
        t
    }

    fn errors(t: &Tree) -> Vec<String> {
        let mut r = Report::default();
        check(t.root(), &t.files(), &mut r);
        r.errors
    }

    #[test]
    fn wire_contracts_reject_simulators_and_compute_even_through_aliases() {
        let t = tree(
            "wire-contracts",
            &[
                (
                    "rusteda-ams-contract",
                    "dependencies",
                    r#"sim = { package = "rustsim-core", version = "=1.0.0" }"#,
                ),
                (
                    "rusteda-focus",
                    "dev-dependencies",
                    r#"rustspice = "=1.0.0""#,
                ),
                (
                    "rusteda-focus",
                    "build-dependencies",
                    "rusteda-compute.workspace = true",
                ),
                (
                    "rusteda-rf-contract",
                    "dependencies",
                    r#"rustems = "=0.1.0""#,
                ),
            ],
        );
        let issues = errors(&t);
        assert_eq!(issues.len(), 4, "{issues:?}");
        assert!(issues.iter().all(|e| e.contains("wire contracts")));
    }

    // the layout rules, 7.1, 9.2 and the RustEDA contract: the edges of the workspace pass, and those of
    // the shared crates that come later.
    #[test]
    fn allowed_edges() {
        let t = tree(
            "deps-ok",
            &[
                (
                    "rusteda-compute",
                    "dependencies",
                    "cudarc = { workspace = true, optional = true }\nobjc2-metal = { version = \"=0.3.0\", optional = true }\nrusteda-core.workspace = true",
                ),
                (
                    "rusteda-formats",
                    "dependencies",
                    "rusteda-core.workspace = true\nthiserror.workspace = true",
                ),
                (
                    "rusteda-workspace",
                    "dependencies",
                    "rusteda-core.workspace = true\nmemmap2.workspace = true",
                ),
                (
                    "rusteda-cli",
                    "dependencies",
                    "rusteda-core.workspace = true\nrusteda-workspace.workspace = true\nrusteda-formats.workspace = true\nclap.workspace = true\ncrossterm.workspace = true",
                ),
                (
                    "demo-fixtures",
                    "dev-dependencies",
                    "rusteda-formats.workspace = true",
                ),
                (
                    "demo-engine",
                    "dependencies",
                    "rusteda-core.workspace = true\nrusteda-formats.workspace = true\nrusteda-compute = { workspace = true, optional = true }\nrayon.workspace = true",
                ),
                (
                    "demo-engine",
                    "dev-dependencies",
                    "demo-fixtures.workspace = true\nserde_json.workspace = true",
                ),
                (
                    "demo-check",
                    "dependencies",
                    "rusteda-core.workspace = true\nrusteda-formats.workspace = true\nserde_json = \"=1.0.157\"",
                ),
                (
                    "demo-check",
                    "dev-dependencies",
                    "demo-fixtures.workspace = true",
                ),
                (
                    "demo-view",
                    "dependencies",
                    "rusteda-core.workspace = true\ndemo-engine.workspace = true\ndemo-check.workspace = true\negui = \"=1.0.0\"",
                ),
                (
                    "demo-cli",
                    "dependencies",
                    "rusteda-core.workspace = true\nrusteda-formats.workspace = true\ndemo-engine.workspace = true\ndemo-check.workspace = true\ncrossterm.workspace = true",
                ),
                (
                    "demo-cli",
                    "dev-dependencies",
                    "demo-fixtures.workspace = true",
                ),
                ("xtask", "dependencies", "demo-fixtures.workspace = true"),
                (
                    "rusteda-studio",
                    "dependencies",
                    "rusteda-core.workspace = true\nrusteda-workspace.workspace = true\nrusteda-focus.workspace = true\ngpui = { workspace = true, optional = true }",
                ),
                (
                    "rusteda-studio",
                    "dev-dependencies",
                    "gpui = { workspace = true, features = [\"test-support\"] }",
                ),
            ],
        );
        t.file(
            "Cargo.toml",
            "[workspace.dependencies]\ncudarc = { version = \"=0.19.10\" }\n",
        );
        assert_eq!(errors(&t), Vec::<String>::new());
    }

    // the layout rules, 7.1, 9.2 and the RustEDA contract: forbidden edges are reported with their
    // manifest line and section.
    #[test]
    fn forbidden_edges() {
        let cases: [(&str, &str, &str, &str); 33] = [
            (
                "demo-engine",
                "dependencies",
                "demo-other.workspace = true",
                "another engine",
            ),
            (
                "demo-other",
                "dev-dependencies",
                "demo-engine.workspace = true",
                "another engine",
            ),
            (
                "demo-engine",
                "dependencies",
                "demo-view.workspace = true",
                "crate does not depend on the gui group",
            ),
            (
                "demo-engine",
                "dependencies",
                "crossterm = \"=0.29.0\"",
                "user-interface",
            ),
            (
                "demo-engine",
                "dependencies",
                "egui = \"=1.0.0\"",
                "user-interface",
            ),
            // A companion crate of a toolkit counts by its name prefix.
            (
                "rusteda-core",
                "dependencies",
                "crossterm_winapi = \"=0.9.1\"",
                "user-interface",
            ),
            (
                "rusteda-formats",
                "dependencies",
                "epaint = \"=1.0.0\"",
                "user-interface",
            ),
            (
                "demo-check",
                "dependencies",
                "demo-view.workspace = true",
                "a verify crate does not depend on the gui group",
            ),
            (
                "demo-check",
                "dependencies",
                "demo-engine.workspace = true",
                "never depend on an engine",
            ),
            (
                "demo-check",
                "dev-dependencies",
                "demo-engine.workspace = true",
                "never depend on an engine",
            ),
            (
                "demo-fixtures",
                "dev-dependencies",
                "demo-engine.workspace = true",
                "never depend on an engine",
            ),
            (
                "demo-fixtures",
                "dependencies",
                "demo-check.workspace = true",
                "verify group",
            ),
            (
                "demo-engine",
                "dependencies",
                "demo-cli.workspace = true",
                "apps crate",
            ),
            (
                "demo-view",
                "dev-dependencies",
                "rusteda-cli.workspace = true",
                "apps crate",
            ),
            (
                "demo-cli",
                "dependencies",
                "rusteda-cli.workspace = true",
                "apps crate",
            ),
            // The shared crates: none uses a crate of the tool, and of the shared crates only those
            // below it.
            (
                "rusteda-formats",
                "dependencies",
                "demo-engine.workspace = true",
                "rusteda-formats uses only rusteda-core",
            ),
            (
                "rusteda-formats",
                "dev-dependencies",
                "demo-fixtures.workspace = true",
                "rusteda-formats uses only rusteda-core",
            ),
            (
                "rusteda-formats",
                "dependencies",
                "rusteda-compute.workspace = true",
                "rusteda-formats uses only rusteda-core",
            ),
            (
                "rusteda-compute",
                "dependencies",
                "rusteda-workspace.workspace = true",
                "rusteda-compute uses only rusteda-core",
            ),
            (
                "rusteda-workspace",
                "build-dependencies",
                "rusteda-formats.workspace = true",
                "rusteda-workspace uses only rusteda-core",
            ),
            (
                "rusteda-core",
                "dependencies",
                "rusteda-compute.workspace = true",
                "rusteda-core uses no other workspace crate",
            ),
            (
                "rusteda-cli",
                "dependencies",
                "demo-check.workspace = true",
                "rusteda-cli uses only rusteda-core, rusteda-workspace",
            ),
            // GPU bindings belong to rusteda-compute, also as companion crates and in the
            // manifests outside the crate groups.
            (
                "demo-engine",
                "dependencies",
                "cudarc = { workspace = true, optional = true }",
                "GPU bindings",
            ),
            (
                "demo-cli",
                "dependencies",
                "wgpu-core = \"=25.0.0\"",
                "GPU bindings",
            ),
            (
                "rusteda-core",
                "dev-dependencies",
                "objc2-metal = \"=0.3.0\"",
                "GPU bindings",
            ),
            (
                "demo-engine",
                "dependencies",
                "cubecl = { version = \"=0.6.0\" }",
                "GPU bindings",
            ),
            (
                "demo-check",
                "dependencies",
                "metal = \"=0.32.0\"",
                "GPU bindings",
            ),
            (
                "rusteda-workspace",
                "dependencies",
                "cudarc_sys = \"=1.0.0\"",
                "GPU bindings",
            ),
            (
                "xtask",
                "dependencies",
                "cudarc = \"=0.19.0\"",
                "GPU bindings",
            ),
            // The workbench: the core and the workspace only, and optional user-interface
            // crates; the framework is a user-interface crate for every other crate.
            (
                "rusteda-studio",
                "dependencies",
                "rusteda-formats.workspace = true",
                "rusteda-studio uses only rusteda-core, rusteda-workspace",
            ),
            (
                "rusteda-studio",
                "dependencies",
                "gpui.workspace = true",
                "user-interface crates are optional",
            ),
            (
                "demo-engine",
                "dependencies",
                "gpui-component = \"=0.7.0\"",
                "user-interface",
            ),
            (
                "rusteda-core",
                "dependencies",
                "gpui = \"=0.2.2\"",
                "user-interface",
            ),
        ];
        for (who, section, line, why) in cases {
            let t = tree("deps-bad", &[(who, section, line)]);
            let e = errors(&t);
            assert_eq!(e.len(), 1, "{who} [{section}] {line}: {e:?}");
            assert!(e[0].contains(why), "{who} {line}: {}", e[0]);
            assert!(e[0].contains(&format!("[{section}]")), "{}", e[0]);
            assert!(
                e[0].contains(&format!("{who} must not depend on")),
                "{}",
                e[0]
            );
        }
    }

    // Rule 8.2: a renamed dependency is judged by its package, also when the rename is made in
    // a value over several lines or in the root manifest's workspace dependencies.
    #[test]
    fn renames_do_not_hide_edges() {
        for (root, line) in [
            ("", "engine = { package = \"demo-engine\", path = \"x\" }"),
            (
                "",
                "engine = { path = \"x\", features = [\n    \"a\",\n], package = \"demo-engine\" }",
            ),
            (
                "[workspace.dependencies]\nengine = { path = \"x\", package = \"demo-engine\" }\n",
                "engine.workspace = true",
            ),
            (
                "[workspace.dependencies]\ngpu = { version = \"=0.19.10\", package = \"cudarc\" }\n",
                "gpu.workspace = true",
            ),
        ] {
            let t = tree("deps-rename", &[("demo-check", "dependencies", line)]);
            if !root.is_empty() {
                t.file("Cargo.toml", root);
            }
            let e = errors(&t);
            assert_eq!(e.len(), 1, "{line}: {e:?}");
            assert!(
                e[0].contains("must not depend on demo-engine")
                    || e[0].contains("must not depend on cudarc"),
                "{}",
                e[0]
            );
        }
    }

    // Rule 8.2: checker crates must carry `#![forbid(unsafe_code)]`.
    #[test]
    fn checker_forbids_unsafe_code() {
        let ok = tree("deps-check-ok", &[]);
        ok.file(
            "crates/verify/demo-check/src/lib.rs",
            "#![forbid(unsafe_code)]\n",
        );
        assert!(errors(&ok).is_empty());

        let bad = tree("deps-check-bad", &[]);
        bad.file("crates/verify/demo-check/src/lib.rs", "// missing forbid\n");
        let e = errors(&bad);
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(e[0].contains("#![forbid(unsafe_code)]"), "{}", e[0]);
    }

    // Rule 1.3: Python and ML framework crates are forbidden across workspace crates.
    #[test]
    fn python_and_ml_crates_are_rejected() {
        for (who, line) in [
            ("demo-engine", "pyo3 = \"=0.24.0\""),
            ("rusteda-core", "candle-core = \"=0.8.0\""),
            ("demo-cli", "tch = \"=0.18.0\""),
            ("xtask", "ort = \"=2.0.0\""),
        ] {
            let t = tree("deps-pyml", &[(who, "dependencies", line)]);
            let e = errors(&t);
            assert_eq!(e.len(), 1, "{who} {line}: {e:?}");
            assert!(e[0].contains("Python and ML crates"), "{}", e[0]);
        }
    }

    // Dependencies policy & shared-foundation: versions must be exact (`=x.y.z`), and git
    // dependencies must pin a 40-char lowercase hex `rev`, never `branch` or `tag`.
    #[test]
    fn unpinned_versions_and_floating_git_refs_are_rejected() {
        let t = tree(
            "deps-pins",
            &[("demo-cli", "dependencies", "foo = \"1.2\"")],
        );
        t.file(
            "Cargo.toml",
            "[workspace.dependencies]\n\
             exact = \"=1.2.3\"\n\
             caret = \"^1.2\"\n\
             common_ok = { git = \"https://github.com/lab-emi/RustEDA-Common.git\", rev = \"a7de83cec7cf0f44ce84f3d9ee31a7fbad947c5c\" }\n\
             common_branch = { git = \"https://github.com/lab-emi/RustEDA-Common.git\", branch = \"main\" }\n\
             common_norev = { git = \"https://github.com/lab-emi/RustEDA-Common.git\" }\n",
        );
        let e = errors(&t);
        assert_eq!(e.len(), 4, "{e:?}");
        assert!(
            e.iter()
                .any(|s| s.contains("caret") && s.contains("exact pin"))
        );
        assert!(
            e.iter()
                .any(|s| s.contains("foo") && s.contains("exact pin"))
        );
        assert!(
            e.iter()
                .any(|s| s.contains("common_branch") && s.contains("never `branch` or `tag`"))
        );
        assert!(
            e.iter()
                .any(|s| s.contains("common_norev") && s.contains("40-char lowercase hex"))
        );
    }

    #[test]
    fn git_dependencies_must_match_deny_allow_git() {
        let ok = tree("deps-deny-ok", &[]);
        ok.file(
            "Cargo.toml",
            "[workspace.dependencies]\n\
             common = { git = \"https://github.com/lab-emi/RustEDA-Common.git\", rev = \"a7de83cec7cf0f44ce84f3d9ee31a7fbad947c5c\" }\n",
        );
        ok.file(
            "deny.toml",
            "[sources]\nallow-git = [\"https://github.com/lab-emi/RustEDA-Common.git\"]\n",
        );
        assert!(errors(&ok).is_empty(), "{:?}", errors(&ok));

        let bad = tree("deps-deny-bad", &[]);
        bad.file(
            "Cargo.toml",
            "[workspace.dependencies]\n\
             common = { git = \"https://github.com/lab-emi/RustEDA-Common.git\", rev = \"a7de83cec7cf0f44ce84f3d9ee31a7fbad947c5c\" }\n",
        );
        bad.file(
            "deny.toml",
            "[sources]\nallow-git = [\"ssh://git@github.com/lab-emi/RustEDA-Common.git\"]\n",
        );
        let e = errors(&bad);
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(e[0].contains("deny.toml [sources].allow-git"), "{}", e[0]);
    }
}
