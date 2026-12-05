// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

#![cfg(unix)]

use rusteda_flow::{
    cli, exec,
    exec::{Options, identity::identity, manifest},
    flow,
    layout::{LayoutRenderSpec, LayoutXorSpec, MAX_RECEIPT_BYTES, RENDER_REPORT, TOOL, XOR_REPORT},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x40\0\0\0\x40\x08\0\0\0\0\
    \x8f\x02\x2e\x02\0\0\0\x1bIDAT\x78\x9c\xed\xc1\x81\0\0\0\0\xc3\xa0\xf9\x53\xdf\
    \xe0\x04\x55\x01\0\0\0\x7c\x03\x10\x40\0\x01\x46\x38\x0d\x1d\0\0\0\0IEND\xae\x42\x60\x82";

const MOCK_LAYOUT: &str = r#"#!/bin/sh
set -eu
case "$1" in
    render)
        [ "$#" -eq 9 ]
        [ "$3" = --out ] && [ "$5" = --preset ] && [ "$6" = ihp-sg13g2 ]
        [ "$7" = --width ] && [ "$8" = 64 ] && [ "$9" = --json ]
        mkdir -p "$(dirname "$4")"
        cp "$(dirname "$2")/fixture.png" "$4"
        printf '{"schema":"rusteda.v1","file":"%s","out":"%s","adapter":"mock","backend":"test","width":64,"height":64,"bbox_dbu":[0,0,10,10],"load_ms":0.1,"render_stats":{"timings":{"total_ms":0.2}},"total_ms":0.3}\n' "$2" "$4"
        ;;
    diff)
        a=$2
        b=$3
        [ "$4" = --exact-dbu ]
        visual=
        if [ "$5" = --out ]; then
            mkdir -p "$(dirname "$6")"
            cp "$(dirname "$a")/fixture.png" "$6"
            visual=$(printf ',"out":"%s","width":64,"height":64,"diff_pixels":0,"total_pixels":4096,"diff_percent":0.0,"render_stats":{"timings":{"total_ms":0.2}}' "$6")
            shift 2
        fi
        [ "$#" -eq 6 ] && [ "$5" = --fail-on-diff ] && [ "$6" = --json ]
        case "$(cat "$b")" in
            truncated)
                printf '{"schema":"rusteda.v1",'
                exit 0
                ;;
            clean)
                exact='"identical":true,"total_diff_boxes":0,"total_diff_area_dbu2":0,"diff_layers":{},"diffs":[],"tiles_pruned_identical":1'
                status=0
                ;;
            *)
                exact='"identical":false,"total_diff_boxes":1,"total_diff_area_dbu2":1,"diff_layers":{"68/20":{"diff_boxes":1,"bbox_dbu":[4,4,5,5]}},"diffs":[{"layer":68,"datatype":20,"bbox_dbu":[4,4,5,5]}],"tiles_pruned_identical":0'
                status=1
                if [ "$(cat "$b")" = mutant-zero-exit ]; then status=0; fi
                ;;
        esac
        printf '{"schema":"rusteda.v1","a":"%s","b":"%s"%s,"exact_dbu":{"status":"verified",%s,"layers_checked":1,"tiles_checked":1,"truncated":false},"exact_elapsed_ms":0.1}\n' "$a" "$b" "$visual" "$exact"
        exit "$status"
        ;;
    *) exit 99 ;;
esac
"#;

fn script(path: &Path, body: &str) {
    let status = Command::new("/bin/sh")
        .args([
            "-c",
            "printf '%s' \"$1\" > \"$2\" && chmod 755 \"$2\"",
            "sh",
            body,
        ])
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

fn pin(path: &Path) -> Value {
    let found = identity(path).unwrap();
    json!({"path": found.path, "sha256": found.sha256, "bytes": found.bytes})
}

fn cpu() -> usize {
    #[cfg(target_os = "linux")]
    {
        let status = fs::read_to_string("/proc/self/status").unwrap();
        let list = status
            .lines()
            .find_map(|line| line.strip_prefix("Cpus_allowed_list:"))
            .unwrap();
        list.trim()
            .split([',', '-'])
            .next()
            .unwrap()
            .parse()
            .unwrap()
    }
    #[cfg(not(target_os = "linux"))]
    0
}

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    data: Value,
}

impl Fixture {
    fn new(candidate: &str, xor_png: bool) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("layout test");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("reference.gds"), "clean").unwrap();
        fs::write(root.join("candidate.gds"), candidate).unwrap();
        fs::write(root.join("fixture.png"), PNG).unwrap();
        script(&root.join(TOOL), MOCK_LAYOUT);
        script(
            &root.join("time"),
            "#!/bin/sh\n: > \"$3\"\nshift 3\nexec \"$@\"\n",
        );

        let mut render =
            LayoutRenderSpec::new("{files:reference}", "images/layout.png", "ihp-sg13g2");
        render.width = 64;
        let render = render.build().unwrap();
        let mut xor = LayoutXorSpec::new("{files:reference}", "{output}/candidate.gds");
        xor.png = xor_png.then(|| "images/diff.png".into());
        let xor = xor.build().unwrap();
        let gates: serde_json::Map<String, Value> = rusteda_flow::ihp::GATES
            .iter()
            .map(|&name| (name.into(), json!("done.json")))
            .collect();
        let data = json!({
            "schema": "rusteda.ihp-flow.v1", "name": "layout_test", "pdk": "ihp-sg13g2",
            "library": "ez130_8t", "corners": ["tt", "ss"],
            "files": {"reference": pin(&root.join("reference.gds")),
                "candidate": pin(&root.join("candidate.gds"))},
            "tools": {"rustroad": pin(Path::new("/bin/sh")), "gnu_time": pin(&root.join("time")),
                "rustlayout": pin(&root.join(TOOL))},
            "scope": {"threads": 1, "cpu_affinity": [cpu()], "memory_mib": 512,
                "max_log_bytes": 8192, "max_stdout_artifact_bytes": 2 * MAX_RECEIPT_BYTES},
            "steps": [
                {"id": "produce", "kind": "command", "tool": "rustroad",
                    "arguments": ["-c", "cp \"$1\" \"$2\"", "produce", "{files:candidate}",
                        "{output}/candidate.gds"], "timeout_s": 10},
                render.step, xor.step,
                {"id":"done", "kind":"render", "destination":"done.json", "content":{}}
            ],
            "stdout_artifacts": {"layout_render": render.stdout_artifact, "layout_xor": xor.stdout_artifact},
            "gates": gates,
            "artifacts": {"layout_png":"images/layout.png"}
        });
        Self {
            _temp: temp,
            root,
            data,
        }
    }

    fn options(&self) -> Options {
        let options = Options {
            project: self.root.clone(),
            manifest: self.root.join("manifest.json"),
            output: self.root.join("run/output"),
            base_rev: "empty".into(),
            worker_id: Some("a".repeat(64)),
            ownership: Some(self.root.join("run/ownership")),
            ..Options::default()
        };
        fs::write(&options.manifest, self.data.to_string()).unwrap();
        options
    }
}

#[test]
fn layout_steps_validate_and_dry_run_with_pinned_argv() {
    let fixture = Fixture::new("clean", true);
    let options = fixture.options();
    let plan = exec::plan(&options).unwrap();
    let steps = plan["steps"].as_array().unwrap();
    let render = &steps[1];
    assert_eq!(render["id"], "layout_render");
    assert_eq!(render["tool"], TOOL);
    assert_eq!(render["stdout_artifact"]["format"], RENDER_REPORT);
    assert_eq!(render["argv"][4], json!(fixture.root.join(TOOL)));
    assert_eq!(render["argv"][6], json!(fixture.root.join("reference.gds")));
    assert_eq!(
        render["argv"][8],
        json!(options.output.join("images/layout.png"))
    );
    assert_eq!(render["argv"][10], "ihp-sg13g2");
    let xor = &steps[2];
    assert_eq!(xor["stdout_artifact"]["format"], XOR_REPORT);
    assert_eq!(xor["argv"][7], json!(options.output.join("candidate.gds")));
    assert_eq!(xor["argv"][8], "--exact-dbu");
    assert_eq!(xor["argv"][9], "--out");
    assert_eq!(
        xor["argv"][10],
        json!(options.output.join("images/diff.png"))
    );
    assert_eq!(xor["argv"][11], "--fail-on-diff");
    assert_eq!(xor["argv"][12], "--json");
    assert_eq!(
        cli::run(vec![
            "rusteda flow".into(),
            "exec".into(),
            "--dry-run".into(),
            "--manifest".into(),
            options.manifest.into(),
            "--output".into(),
            options.output.clone().into(),
        ]),
        ExitCode::SUCCESS
    );
    assert!(!options.output.exists());
}

#[test]
fn layout_commands_require_pins_safe_paths_and_declared_receipts() {
    let fixture = Fixture::new("clean", false);
    let validate = |pointer: &str, value: Value, code: &str| {
        let mut data = fixture.data.clone();
        *data.pointer_mut(pointer).unwrap() = value;
        assert_eq!(
            manifest::parse(data.to_string().as_bytes())
                .unwrap_err()
                .code,
            code,
            "{pointer}"
        );
    };
    validate("/steps/2/arguments/4", json!("--json"), "STEP_INVALID");
    validate("/steps/2/arguments/3", json!("--visual"), "STEP_INVALID");
    validate(
        "/steps/1/arguments/1",
        json!("{files:unbound}"),
        "STEP_INVALID",
    );
    validate(
        "/steps/1/arguments/3",
        json!("{output}/../escape.png"),
        "STEP_INVALID",
    );
    validate("/steps/1/arguments/7", json!("8193"), "STEP_INVALID");
    validate(
        "/stdout_artifacts/layout_render/format",
        json!(XOR_REPORT),
        "STDOUT_ARTIFACT_POLICY",
    );
    validate(
        "/stdout_artifacts/layout_xor/max_bytes",
        json!(MAX_RECEIPT_BYTES + 1),
        "STDOUT_ARTIFACT_POLICY",
    );
    validate(
        "/steps/1/stdout_artifact",
        json!(null),
        "STDOUT_ARTIFACT_POLICY",
    );

    let mut unpinned = fixture.data.clone();
    unpinned["tools"].as_object_mut().unwrap().remove(TOOL);
    assert_eq!(
        manifest::parse(unpinned.to_string().as_bytes())
            .unwrap_err()
            .code,
        "STEP_INVALID"
    );
    assert!(
        LayoutRenderSpec::new("/tmp/chip.gds", "chip.png", "auto")
            .build()
            .is_err()
    );
    assert!(
        LayoutRenderSpec::new("{files:gds}", "chip.png", "unknown")
            .build()
            .is_err()
    );
    let mut xor = LayoutXorSpec::new("{files:a}", "{files:b}");
    xor.timeout_s = 0;
    assert!(xor.build().is_err());
}

#[test]
fn doctor_uses_the_native_manifest_pin_and_checks_a_configured_tool() {
    let mut fixture = Fixture::new("clean", false);
    for key in ["contract", "rtl", "sdc", "sram_qualification"] {
        fixture.data["files"][key] = json!(pin(&fixture.root.join("reference.gds")));
    }
    fixture.data["scope"]["memory_mib"] = json!(8192);
    let options = fixture.options();
    let config_file = fixture.root.join("config.json");
    let mut config = json!({
        "design_name": "layout_test", "pdk": "ihp-sg13g2", "flow": "rusteda",
        "road": {"project": ".", "manifest": "manifest.json", "executor": "native"},
        "tools": {"rustroad": "/bin/sh", "gnu_time": "./time", "podman": "/bin/sh"},
        "limits": {"memory_mib": 8192, "threads": 1, "max_log_bytes": 8192}
    });
    fs::write(&config_file, config.to_string()).unwrap();
    let workspace = fixture.root.join("workspace");
    flow::init(&workspace, &config_file, "empty").unwrap();
    let doctor = flow::doctor(&workspace, "HEAD").unwrap();
    assert_eq!(doctor["ok"], true, "{doctor}");
    let check = doctor["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["tool"] == TOOL)
        .unwrap();
    assert_eq!(check["path"], fixture.data["tools"][TOOL]["path"]);
    assert_eq!(check["availability"], "available");
    assert!(!options.output.exists());

    config["tools"][TOOL] = json!("/bin/sh");
    fs::write(&config_file, config.to_string()).unwrap();
    assert_eq!(
        flow::init(
            &fixture.root.join("different_workspace"),
            &config_file,
            "empty"
        )
        .unwrap_err()
        .code,
        "TOOL_ARGUMENT_MISMATCH"
    );
}

#[cfg(target_os = "linux")]
fn read_receipts(output: &Path) -> Value {
    serde_json::from_slice(&fs::read(output.join("step-receipts.json")).unwrap()).unwrap()
}

#[cfg(target_os = "linux")]
#[test]
fn mock_rustlayout_render_and_exact_xor_leave_verified_artifacts() {
    let fixture = Fixture::new("clean", true);
    let options = fixture.options();
    let outcome = exec::execute(&options).unwrap();
    assert_eq!(outcome.exit_code, 0, "{}", outcome.value);
    let receipts = read_receipts(&options.output);
    assert_eq!(receipts[1]["layout_verification"]["render_ms"], 0.2);
    assert_eq!(receipts[2]["layout_verification"]["identical"], true);
    assert_eq!(receipts[2]["layout_verification"]["total_diff_boxes"], 0);
    assert_eq!(receipts[2]["stdout_artifact"]["format"], XOR_REPORT);
    for image in ["images/layout.png", "images/diff.png"] {
        assert_eq!(fs::read(options.output.join(image)).unwrap(), PNG);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn mock_rustlayout_xor_differences_and_malformed_receipts_stop_the_run() {
    for (candidate, process_exit, code, parallel) in [
        ("mutant", 1, "LAYOUT_XOR_DIFFERENT", false),
        ("mutant-zero-exit", 0, "LAYOUT_XOR_DIFFERENT", true),
        ("truncated", 0, "LAYOUT_RECEIPT_INVALID", false),
    ] {
        let mut fixture = Fixture::new(candidate, false);
        if parallel {
            fixture.data["parallel_groups"] = json!([{"max_parallel": 1, "max_memory_mib": 128,
            "steps": {
                "layout_render": {"depends_on": [], "cpu_slots": [0], "memory_mib": 32},
                "layout_xor": {"depends_on": ["layout_render"], "cpu_slots": [0], "memory_mib": 32}
            }}]);
        }
        let options = fixture.options();
        let outcome = exec::execute(&options).unwrap();
        assert_eq!(outcome.exit_code, 1, "{}", outcome.value);
        assert_eq!(outcome.value["error"]["code"], code);
        assert_eq!(outcome.value["error"]["step"], "layout_xor");
        assert!(!options.output.join("done.json").exists());
        let receipts = read_receipts(&options.output);
        assert_eq!(receipts[2]["exit_code"], process_exit);
        assert_eq!(receipts[2]["verification_error"]["code"], code);
        if candidate.starts_with("mutant") {
            assert_eq!(receipts[2]["layout_verification"]["identical"], false);
            assert_eq!(receipts[2]["layout_verification"]["total_diff_boxes"], 1);
        }
        let status = exec::status(&options.output, Some(&options.manifest)).unwrap();
        assert_eq!(status["state"], "failed");
        assert_eq!(status["steps"]["failed"], json!(["layout_xor"]));
    }
}
