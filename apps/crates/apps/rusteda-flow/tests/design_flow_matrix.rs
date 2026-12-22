// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

#![deny(unsafe_code)]

mod fixtures;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

fn write(dir: &Path, name: &str, data: impl AsRef<[u8]>) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, data).unwrap();
    path
}

fn read(path: impl AsRef<Path>) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn config(name: &str, pdk: &str) -> Value {
    json!({
        "schema":"rusteda.design.v1","design_name":name,"rtl_files":[format!("{name}.v")],
        "pdk":pdk,"clock_port":"clk","clock_period_ns":100.0,"threads":2,"macros":[]
    })
}

const DESIGNS: [(&str, &str); 5] = [
    (
        "datapath",
        "module datapath(input clk, input [7:0] a, b, output reg [7:0] q);
        always @(posedge clk) q <= a ^ b;
      endmodule\n",
    ),
    (
        "alu",
        "module alu(input clk, op, input [3:0] a, b, output reg [3:0] q);
        wire [3:0] sum = a + b;
        always @(posedge clk) q <= op ? sum : (a ^ b);
      endmodule\n",
    ),
    (
        "aes_round",
        "module aes_round(input clk, input [3:0] a, key, output reg [3:0] q);
        reg [3:0] s;
        always @* begin
          case (a)
            4'h0: s=4'h3; 4'h1: s=4'hc; 4'h2: s=4'h7; 4'h3: s=4'hb;
            4'h4: s=4'h2; 4'h5: s=4'hb; 4'h6: s=4'hf; 4'h7: s=4'h5;
            4'h8: s=4'h0; 4'h9: s=4'h1; 4'ha: s=4'h7; 4'hb: s=4'hb;
            4'hc: s=4'hE; 4'hd: s=4'h7; 4'he: s=4'hb; 4'hf: s=4'h6;
          endcase
        end
        always @(posedge clk) q <= s ^ key;
      endmodule\n",
    ),
    (
        "sha_round",
        "module sha_round(input clk, rst_n, rst_p, input [3:0] e, f, g,
        output reg [3:0] q, output reg valid);
        wire [3:0] choose = (e & f) ^ (~e & g);
        wire [3:0] sigma = {e[0], e[3:1]} ^ {e[1:0], e[3:2]};
        always @(posedge clk or negedge rst_n) begin
          if (!rst_n) q <= 0; else q <= choose + sigma;
        end
        always @(posedge clk or posedge rst_p) begin
          if (rst_p) valid <= 0; else valid <= e[0];
        end
      endmodule\n",
    ),
    (
        "and2",
        "module and2(input data_in, control, output data_out);
        assign data_out = data_in & control;
      endmodule\n",
    ),
];

fn rusteda() -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(4)?;
    let explicit = std::env::var_os("RUSTEDA_TEST_CLI").map(PathBuf::from);
    let test_target = std::env::current_exe().ok().and_then(|path| {
        path.ancestors()
            .skip(1)
            .map(|dir| dir.join("rusteda"))
            .find(|bin| bin.is_file())
    });
    let default = root.join(".work/target/RustEDA/debug/rusteda");
    explicit
        .into_iter()
        .chain(test_target)
        .chain([default])
        .find(|bin| {
            bin.is_file()
                && Command::new(bin)
                    .args(["flow", "design-plan", "--help"])
                    .output()
                    .is_ok_and(|output| output.status.success())
        })
}

fn check_cli(bin: &Path, args: &[&OsStr]) -> (bool, Value) {
    let output = Command::new(bin)
        .env("RUSTLVS_RUSTRCX", "/missing-test-extractor")
        .arg("flow")
        .args(args)
        .output()
        .unwrap();
    let json: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "{args:?}: {e}: {} / {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert_eq!(json["schema"], "rusteda.v1");
    assert_eq!(json["python_subprocesses"], 0);
    (output.status.success(), json)
}

fn flow_cli(
    bin: &Path,
    operation: &str,
    config: &Path,
    output: &Path,
    extra: &[&str],
) -> (bool, Value) {
    let mut args = vec![
        OsStr::new(operation),
        OsStr::new("--config"),
        config.as_os_str(),
        OsStr::new(if operation == "run" { "-w" } else { "--output" }),
        output.as_os_str(),
    ];
    args.extend(extra.iter().map(OsStr::new));
    check_cli(bin, &args)
}

fn stage<'a>(receipt: &'a Value, name: &str) -> &'a Value {
    receipt["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["step"] == name)
        .unwrap_or_else(|| panic!("missing step {name}: {receipt}"))
}

#[test]
fn native_optional_stages_plan_and_validate_cached_outputs() {
    let Some(bin) = rusteda() else {
        eprintln!("optional design flow integration needs the rusteda executable");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    write(
        path,
        "demo.v",
        "module demo(input clk, a, output reg q); always @(posedge clk) q <= a; endmodule\n",
    );
    write(
        path,
        "extra.v",
        "module unused(input a, output q); assign q = a; endmodule\n",
    );
    let stimulus = "\x60timescale 1ns/1ps\nmodule tb;
        reg clk=0, a=0;
        wire q;
        demo dut(.clk(clk), .a(a), .q(q));
        initial begin
          #10 a=1; #10 clk=1; #8 if (q !== 1'b1) $fatal(1);
          #2 clk=0; a=0; #10 clk=1; #8 if (q !== 1'b0) $fatal(1);
          #2 $finish;
        end
      endmodule\n";
    let bench = write(path, "bench.sv", stimulus);
    let mut settings = config("demo", "ihp");
    settings["rtl_files"] = json!(["demo.v", "extra.v"]);
    settings["lint"] = json!(true);
    settings["lec"] = json!(true);
    settings["simulation"] = json!({
        "testbench":"bench.sv", "top":"tb", "vcd":"waves/run.vcd", "vcd_scope":"tb/dut",
    });
    let config = write(path, "design.json", settings.to_string());
    let output = path.join("run");
    let require = std::env::var_os("RUSTEDA_TEST_REAL_PDKS").is_some();
    let (probe_ok, inferred) = flow_cli(&bin, "plan", &config, &output, &["--infer-sram"]);
    if !probe_ok {
        let external = matches!(
            inferred["error"]["code"].as_str(),
            Some("TOOL_UNAVAILABLE" | "PDK_ASSET" | "PDK_UNAVAILABLE")
        );
        assert!(external && !require, "{inferred}");
        eprintln!(
            "optional design flow integration unavailable: {}",
            inferred["error"]
        );
        return;
    }
    let plan = |args: &[&str]| {
        let (ok, result) = flow_cli(&bin, "plan", &config, &output, args);
        assert!(ok, "{result}");
        result
    };
    let normal = plan(&[]);
    let step = |plan: &Value, id: &str| {
        plan["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()
            .clone()
    };
    assert!(!output.exists());
    assert_eq!(normal["infer_sram"], false);
    assert_eq!(inferred["infer_sram"], true);
    assert_eq!(step(&inferred, "compile_srams")["runtime_tool"], "rustsram");
    assert_eq!(step(&normal, "lint")["commands"][0]["args"][0], "lint");
    assert!(
        step(&normal, "synth")["depends_on"]
            .as_array()
            .unwrap()
            .contains(&json!("lint"))
    );
    assert_ne!(
        step(&normal, "synth")["cache_key"],
        step(&inferred, "synth")["cache_key"]
    );
    assert_eq!(
        step(&normal, "lec_routed")["depends_on"],
        json!(["close_antenna"])
    );
    assert!(
        step(&normal, "power")["depends_on"]
            .as_array()
            .unwrap()
            .contains(&json!("sim"))
    );

    let run = |extra| flow_cli(&bin, "run", &config, &output, extra);
    let selection = ["--infer-sram", "--to", "sim"];
    let (ok, first) = run(&selection);
    assert!(ok, "{first}");
    for id in ["lint", "compile_srams", "lec", "lec_routed", "sim"] {
        assert_eq!(stage(&first, id)["status"], "completed", "{first}");
    }
    let compiler = read(output.join("steps/compile_srams.receipt.json"));
    assert_eq!(compiler["evidence"]["metrics"]["macro_instances"], 0);
    assert!(
        compiler["processes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|process| {
                process["program"]
                    .as_str()
                    .is_some_and(|program| program.ends_with("rustroad"))
            })
    );
    assert_eq!(compiler["python_subprocesses"], 0);
    let (_, cached) = run(&selection);
    for id in ["lint", "compile_srams", "lec", "lec_routed", "sim"] {
        assert_eq!(stage(&cached, id)["status"], "cached");
    }
    write(path, "bench.sv", format!("{stimulus}\n// changed bench\n"));
    let modified = plan(&["--infer-sram"]);
    assert_eq!(
        step(&inferred, "lec_routed")["cache_key"],
        step(&modified, "lec_routed")["cache_key"]
    );
    assert_ne!(
        step(&inferred, "sim")["cache_key"],
        step(&modified, "sim")["cache_key"]
    );
    let (ok, third) = run(&selection);
    assert!(ok, "{third}");
    assert_eq!(stage(&third, "sim")["status"], "completed");
    assert_eq!(stage(&third, "compile_srams")["status"], "cached");
    let waveform = output.join("artifacts/sim/waves/run.vcd");
    assert!(waveform.metadata().unwrap().len() > 0);
    fs::write(&waveform, "tampered").unwrap();
    let (ok, repaired) = run(&selection);
    assert!(ok, "{repaired}");
    assert_eq!(stage(&repaired, "sim")["status"], "completed");
    assert!(waveform.metadata().unwrap().len() > 8);

    fs::write(path.join("timing.sdf"), "(DELAYFILE)").unwrap();
    settings["simulation"]["sdf"] = json!("timing.sdf");
    settings["simulation"]["sdf_corner"] = json!("max");
    settings["simulation"]["sdf_scope"] = json!("tb.dut");
    fs::write(&config, settings.to_string()).unwrap();
    let sdf_plan = plan(&[]);
    let sim = step(&sdf_plan, "sim");
    let args = sim["commands"][0]["args"].as_array().unwrap();
    assert!(
        args.windows(2)
            .any(|p| p == [json!("--sdf-corner"), json!("max")])
    );
    assert!(
        args.windows(2)
            .any(|p| p == [json!("--sdf-scope"), json!("tb.dut")])
    );
    assert!(sim["inputs"].as_array().unwrap().iter().any(|entry| {
        entry["path"]
            .as_str()
            .is_some_and(|path| path.ends_with("timing.sdf"))
            && entry["sha256"].is_string()
    }));
    assert!(bench.is_file());
}

fn check_signoff(target: &Path, first: &Value, pdk: &str, name: &str) {
    let report = read(target.join("manufacturability.json"));
    let checks = &report["details"]["checks"];
    assert_eq!(report["metrics"]["missing"], 0, "{pdk}/{name}: {report}");
    assert_eq!(report["metrics"]["total"], 17);
    assert_eq!(report["metrics"]["skipped"], 3);
    for id in ["lint", "lec", "lec_routed"] {
        assert_eq!(checks[id]["verdict"], "skipped");
    }
    let mut partial = false;
    for corner in ["tt", "ss", "ff"] {
        let raw = read(target.join(format!("artifacts/sta/report-{corner}.json")));
        let drv = &raw["metrics"]["drv_status"];
        assert!(
            drv == "met" || drv == "partial",
            "{pdk}/{name}/{corner}: {drv}"
        );
        partial |= drv == "partial";
        assert_eq!(
            &checks["sta"]["metrics"][corner]["metrics"]["drv_status"],
            drv
        );
        for key in [
            "max_transition_violating",
            "max_capacitance_violating",
            "max_fanout_violating",
            "violating_endpoints",
            "hold_violating_endpoints",
        ] {
            assert_eq!(raw["metrics"][key], 0, "{pdk}/{name}/{corner}: {key}");
        }
    }
    assert_eq!(report["metrics"]["partial"], u32::from(partial));
    assert_eq!(
        stage(first, "sta")["status"],
        if partial { "partial" } else { "completed" }
    );
    assert_eq!(report["ok"], false);
    assert_eq!(first["ok"], report["ok"]);
    assert_eq!(
        first["manufacturability"]["verdict"],
        report["details"]["verdict"]
    );
    let markdown = fs::read_to_string(target.join("manufacturability.md")).unwrap();
    for (step, suite) in [("drc_main", "main"), ("drc_antenna", "antenna")] {
        let dir = target.join("artifacts").join(step);
        let raw = read(dir.join("report.json"));
        assert_eq!(raw["schema"], "rusteda.v1");
        assert_eq!(raw["pdk"], first["pdk"]);
        assert_eq!(raw["top"], name);
        assert_eq!(raw["suite"], suite);
        assert!(raw["rules_evaluated"].as_u64().unwrap() > 0);
        assert!(matches!(
            raw["status"].as_str(),
            Some("clean" | "violations")
        ));
        assert_eq!(
            raw["total_violations"],
            checks[step]["metrics"]["total_violations"]
        );
        let clean = raw["status"] == "clean";
        assert_eq!(raw["ok"], clean);
        assert_eq!(
            checks[step]["verdict"],
            if clean { "passed" } else { "failed" }
        );
        assert_eq!(checks[step]["metrics"]["engine"], "rustdrc");
        assert!(dir.join(format!("{step}.lyrdb")).is_file());
        assert_eq!(
            read(dir.join(format!("{step}_overlay.json")))["schema"],
            "rustlayout.overlay.v1"
        );
        assert!(markdown.contains(&format!("| {} |", step.replace('_', " "))));
        if suite == "antenna" || name == "and2" {
            assert!(clean, "{pdk}/{name}: {raw}");
        }
        if suite == "antenna" {
            assert_eq!(checks[step]["metrics"]["scope"], "gds_process_order");
        }
    }
    let lvs = target.join("artifacts/lvs");
    let raw = read(lvs.join("report.json"));
    assert_eq!(raw["schema"], "rusteda.v1");
    assert!(
        matches!(raw["verdict"].as_str(), Some("pass" | "fail")),
        "{raw}"
    );
    assert_eq!(
        checks["lvs"]["verdict"],
        if raw["verdict"] == "pass" {
            "passed"
        } else {
            "failed"
        }
    );
    assert_eq!(
        checks["lvs"]["metrics"]["mismatches"],
        raw["mismatches"].as_array().unwrap().len()
    );
    assert_eq!(read(lvs.join("lvs_overlay.json"))["kind"], "lvs");
    assert!(
        fs::read_to_string(lvs.join("powered.v"))
            .unwrap()
            .contains("inout wire VDD")
    );
    assert!(markdown.contains("| lvs |"));
    let main_count = checks["drc_main"]["metrics"]["total_violations"]
        .as_u64()
        .unwrap();
    eprintln!(
        "{pdk}/{name} main DRC {main_count} violations, LVS {}",
        raw["verdict"]
    );
}

fn run_family(bin: &Path, root: &Path, pdk: &str) {
    let started = Instant::now();
    for (name, code) in DESIGNS {
        let dir = root.join(pdk).join(name);
        fs::create_dir_all(&dir).unwrap();
        let rtl = write(&dir, &format!("{name}.v"), code);
        let mut settings = config(name, pdk);
        let close_antenna = name != "and2" || pdk != "sky130";
        if name == "and2" {
            settings.as_object_mut().unwrap().remove("clock_port");
            settings["close_antenna"] = json!(close_antenna);
        }
        // SKY130 and GF180 have no library fanout limit. Exercise real DRV
        // checks with a fixture constraint instead of accepting null counts.
        if pdk != "ihp" || name == "and2" {
            let sdc = if name == "and2" {
                "set_max_fanout 16 [current_design]\n"
            } else {
                fixtures::CLOCKED_SDC
            };
            write(&dir, "design.sdc", sdc);
            settings["sdc"] = json!("design.sdc");
        }
        if name == "sha_round" {
            settings["reset_ports"] = json!(["rst_n", "rst_p"]);
        }
        let source = write(&dir, "design.json", settings.to_string());
        let target = dir.join("output");
        let (ok, plan) = flow_cli(bin, "plan", &source, &target, &[]);
        assert!(ok, "{pdk}/{name}: {plan}");
        assert!(!target.exists());
        assert_eq!(plan["design_name"], name);
        assert!(plan["pdk_assets"]["liberty"]["ff"].is_string());
        assert!(
            plan["pdk_assets"]["cell_cdl"]
                .as_str()
                .is_some_and(|path| Path::new(path).is_file()),
            "{pdk}/{name}: missing cell netlist in plan"
        );
        for tool in ["rustdrc", "rustlvs"] {
            assert!(
                plan["tools"][tool]["sha256"]
                    .as_str()
                    .is_some_and(|sha| sha.len() == 64)
            );
        }
        assert!(plan["steps"].as_array().unwrap().iter().all(|step| {
            step["cache_key"]
                .as_str()
                .is_some_and(|key| key.len() == 64)
        }));
        let (ok, first) = flow_cli(bin, "run", &source, &target, &[]);
        assert_eq!(ok, first["ok"]);
        if close_antenna {
            assert_eq!(
                stage(&first, "close_antenna")["status"],
                "completed",
                "{first}"
            );
        } else {
            assert!(!target.join("steps/close_antenna.receipt.json").exists());
        }
        for step in [
            "check_netlist_assigns",
            "check_disconnected_pins",
            "report_wirelength",
            "report_cell_frequency",
            "check_power_grid",
            "export_gds",
            "power",
        ] {
            assert_eq!(
                stage(&first, step)["status"],
                "completed",
                "{pdk}/{name}/{step}: {first}"
            );
        }
        for entry in fs::read_dir(target.join("steps")).unwrap() {
            assert_eq!(read(entry.unwrap().path())["python_subprocesses"], 0);
        }
        let artifact = |name| target.join("artifacts").join(name);
        assert!(artifact("export_gds/design.gds").metadata().unwrap().len() > 0);
        assert!(target.join("manufacturability.md").is_file());
        assert_eq!(
            read(artifact("prepare_inputs/floorplan.json"))["pin_buses"],
            json!({})
        );
        assert_eq!(
            read(artifact("floorplan/floorplan.json"))["pin_buses"],
            json!({})
        );
        assert_eq!(
            read(target.join("flow-receipt.json"))["python_subprocesses"],
            0
        );
        assert_eq!(
            read(target.join("manufacturability.json"))["python_subprocesses"],
            0
        );
        check_signoff(&target, &first, pdk, name);

        if name == "datapath" && pdk == "sky130" {
            assert_eq!(stage(&first, "drc_main")["status"], "completed");
            planted_gds_defect(bin, &source, &target, name);
        }

        if name == "datapath" && pdk == "gf180" {
            let raw = fs::read_to_string(artifact("synth/raw.v")).unwrap();
            assert!(raw.contains(r"wire \q[0] "));
            let mapped = fs::read_to_string(artifact("synth/mapped.v")).unwrap();
            assert!(!mapped.contains(r"\q[0]"));
            assert!(!mapped.contains("assign"));
            assert_eq!(stage(&first, "cts")["status"], "completed");
            exercise_cache(bin, &source, &target, &rtl, code, &first);
        }
        eprintln!(
            "{pdk}/{name} routed in {:.3}s with manufacturability {}",
            first["elapsed_seconds"].as_f64().unwrap(),
            first["manufacturability"]["verdict"]
        );
    }
    eprintln!(
        "{pdk} design plan and flow tests in {:.3}s",
        started.elapsed().as_secs_f64()
    );
}

fn planted_gds_defect(bin: &Path, source: &Path, target: &Path, top: &str) {
    let path = fs::canonicalize(target.join("artifacts/export_gds/design.gds")).unwrap();
    let mut bytes = fs::read(&path).unwrap();
    let mut offset = 0;
    let mut in_top = false;
    // Locate the top cell's ENDSTR so the marker is placed in the routed design.
    while offset < bytes.len() {
        let size = usize::from(u16::from_be_bytes([bytes[offset], bytes[offset + 1]]));
        assert!(size >= 4 && offset + size <= bytes.len());
        let kind = bytes[offset + 2];
        if kind == 0x06 {
            let name = &bytes[offset + 4..offset + size];
            in_top = name.strip_suffix(&[0]).unwrap_or(name) == top.as_bytes();
        }
        if kind == 0x07 && in_top {
            break;
        }
        offset += size;
    }
    assert!(offset < bytes.len());
    // GDSII boundary on SKY130 met1 drawing (68/20) with an off-grid edge.
    let mut shape = vec![
        0, 4, 8, 0, 0, 6, 13, 2, 0, 68, 0, 6, 14, 2, 0, 20, 0, 44, 16, 3,
    ];
    for (x, y) in [
        (1_000_001i32, 1_000_000i32),
        (1_001_000, 1_000_000),
        (1_001_000, 1_001_000),
        (1_000_001, 1_001_000),
        (1_000_001, 1_000_000),
    ] {
        shape.extend(x.to_be_bytes());
        shape.extend(y.to_be_bytes());
    }
    shape.extend([0, 4, 17, 0]);
    bytes.splice(offset..offset, shape);
    fs::write(&path, &bytes).unwrap();
    // Bind the mutated GDS as an exporter output so cache validation admits it.
    let export = target.join("steps/export_gds.receipt.json");
    let mut receipt = read(&export);
    receipt["outputs"][path.to_str().unwrap()] = json!({
        "sha256": format!("{:x}", Sha256::digest(&bytes)), "bytes": bytes.len(), "directory": false
    });
    fs::write(export, receipt.to_string()).unwrap();
    let (ok, flow) = flow_cli(bin, "run", source, target, &["--skip", "export_gds"]);
    assert!(!ok, "{flow}");
    let drc = &stage(&flow, "drc_main")["evidence"];
    assert_eq!(drc["error"]["code"], "DRC_MAIN_VIOLATIONS", "{drc}");
    assert!(
        drc["metrics"]["rule_counts"]["m1_OFFGRID"]
            .as_u64()
            .is_some_and(|count| count > 0),
        "{drc}"
    );
    assert_eq!(flow["manufacturability"]["verdict"], "failed");
    let report = read(target.join("manufacturability.json"));
    assert_eq!(report["details"]["checks"]["drc_main"], *drc);
    assert!(
        fs::read_to_string(target.join("manufacturability.md"))
            .unwrap()
            .contains("| drc main | Failed | DRC_MAIN_VIOLATIONS")
    );
}

fn exercise_cache(bin: &Path, source: &Path, target: &Path, rtl: &Path, text: &str, first: &Value) {
    let (ok, second) = flow_cli(bin, "run", source, target, &[]);
    assert_eq!(ok, first["ok"]);
    for step in first["steps"].as_array().unwrap() {
        let expected = if step["status"] == "completed" || step["status"] == "partial" {
            "cached"
        } else {
            "failed"
        };
        assert_eq!(
            stage(&second, step["step"].as_str().unwrap())["status"],
            expected,
            "warm run of {} (first verdict {})",
            step["step"],
            step["evidence"]["verdict"]
        );
    }
    let (ok, selected) = flow_cli(
        bin,
        "run",
        source,
        target,
        &[
            "--from",
            "report_wirelength",
            "--to",
            "report_cell_frequency",
            "--skip",
            "report_wirelength",
            "--only",
            "report_cell_frequency",
        ],
    );
    assert!(ok, "{selected}");
    assert_eq!(
        stage(&selected, "report_cell_frequency")["status"],
        "cached"
    );
    assert_eq!(stage(&selected, "report_wirelength")["status"], "skipped");
    assert_eq!(stage(&selected, "export_gds")["status"], "skipped");

    let edited = target.join("artifacts/report_wirelength/report.json");
    fs::write(&edited, "{}\n").unwrap();
    let (ok, repaired) = flow_cli(bin, "run", source, target, &["--only", "report_wirelength"]);
    assert!(ok, "{repaired}");
    assert_eq!(stage(&repaired, "report_wirelength")["status"], "completed");
    assert!(read(&edited)["metrics"]["total_vias"].as_u64().unwrap() > 0);

    let (ok, planned) = flow_cli(
        bin,
        "run",
        source,
        &target.join("dry-run-check"),
        &[
            "--only",
            "synth",
            "--verify",
            "native",
            "--threads",
            "3",
            "--dry-run",
        ],
    );
    assert!(ok, "{planned}");
    assert_eq!(planned["threads"], 3);
    assert!(!target.join("dry-run-check").exists());
    fs::write(rtl, text.replace("a ^ b", "a & b")).unwrap();
    let (ok, changed) = flow_cli(bin, "run", source, target, &[]);
    assert_eq!(ok, changed["ok"]);
    assert_eq!(
        stage(&changed, "export_gds")["status"],
        "completed",
        "{changed}"
    );
    assert_eq!(stage(&changed, "prepare_inputs")["status"], "cached");
    for id in [
        "synth",
        "import_pdk",
        "route",
        "close_antenna",
        "drc_main",
        "drc_antenna",
        "lvs",
        "sta",
        "report_manufacturability",
    ] {
        assert_ne!(
            stage(first, id)["cache_key"],
            stage(&changed, id)["cache_key"],
            "{id}"
        );
        assert_ne!(stage(&changed, id)["status"], "cached");
    }
}

#[test]
fn three_pdk_real_rtl_to_gds_matrix() {
    let require = std::env::var_os("RUSTEDA_TEST_REAL_PDKS").is_some();
    let Some(bin) = rusteda() else {
        assert!(
            !require,
            "build the headless rusteda binary before running the real-PDK tests"
        );
        eprintln!("real-PDK test requires a built headless rusteda binary");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    write(path, "datapath.v", DESIGNS[0].1);
    for pdk in ["ihp", "sky130", "gf180"] {
        let config = write(path, "probe.json", config("datapath", pdk).to_string());
        let (ok, probe) = flow_cli(
            &bin,
            "design-plan",
            &config,
            &path.join("probe-output"),
            &[],
        );
        if !ok {
            let external = matches!(
                probe["error"]["code"].as_str(),
                Some("TOOL_UNAVAILABLE" | "PDK_ASSET" | "PDK_UNAVAILABLE")
            );
            assert!(external && !require, "{probe}");
            eprintln!("real-PDK test unavailable: {}", probe["error"]);
            return;
        }
    }
    let start = Instant::now();
    std::thread::scope(|scope| {
        let tasks: Vec<_> = ["ihp", "sky130", "gf180"]
            .into_iter()
            .map(|pdk| {
                let bin = &bin;
                scope.spawn(move || run_family(bin, path, pdk))
            })
            .collect();
        for task in tasks {
            task.join().unwrap();
        }
    });
    eprintln!(
        "three-PDK matrix including cache controls took {:.3}s",
        start.elapsed().as_secs_f64()
    );
    assert!(
        start.elapsed() < Duration::from_secs(30),
        "real-PDK fixture exceeded 30 seconds"
    );
}
