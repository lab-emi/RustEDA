// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

#![deny(unsafe_code)]

use rusteda_flow::{
    checks::{self, CellSource},
    design::{Design, Pdk, ResourceLimits, VerifyMode},
    design_flow,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const LEF: &str = r#"
VERSION 5.8 ;
MACRO BUF_X1
  CLASS CORE ;
  SIZE 2 BY 1 ;
  PIN A
    DIRECTION INPUT ;
    PORT
      LAYER M1 ;
      RECT 0 0 0.2 0.2 ;
    END
  END A
  PIN Y
    DIRECTION OUTPUT ;
    PORT
      LAYER M1 ;
      RECT 1.8 0 2 0.2 ;
    END
  END Y
END BUF_X1
MACRO TAP_X1
  CLASS CORE WELLTAP ;
  SIZE 1 BY 1 ;
END TAP_X1
END LIBRARY
"#;

const DEF: &str = r#"
VERSION 5.8 ;
DESIGN demo ;
UNITS DISTANCE MICRONS 1000 ;
COMPONENTS 2 ;
- u0 BUF_X1 + PLACED ( 10000 10000 ) N ;
- u1 BUF_X1 + PLACED ( 20000 10000 ) N ;
END COMPONENTS
PINS 1 ;
- y + NET y + FIXED ( 30000 10000 ) N ;
END PINS
NETS 2 ;
- long ( u0 Y ) ( u1 A ) + ROUTED M1 ( 10000 10000 ) ( 20000 * ) VIA12
    NEW M2 ( 20000 10000 ) ( * 15000 ) ;
- y ( u1 Y ) ( PIN y ) + ROUTED M1 ( 20000 10000 ) ( 30000 * ) ;
END NETS
END DESIGN
"#;

fn write(dir: &Path, name: &str, data: impl AsRef<[u8]>) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, data).unwrap();
    path
}

fn read(path: impl AsRef<Path>) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn disconnected_pins_see_missing_connections_drivers_and_ports() {
    let dir = tempfile::tempdir().unwrap();
    let lef = write(dir.path(), "cells.lef", LEF);
    let bounds = ResourceLimits::default();
    let netlist = write(
        dir.path(),
        "clean.v",
        "module top(input a, output y); BUF_X1 u0 (.A(a), .Y(y)); endmodule",
    );
    let run = |path| checks::disconnected_pins(path, &[&lef], &[], 0, &bounds).unwrap();
    assert!(run(&netlist).ok);
    let mutant = write(
        dir.path(),
        "mutant.v",
        "module top(input a, output y, output dangling); wire open; \
         BUF_X1 u0 (.Y(y)); BUF_X1 u1 (.A(open), .Y(y)); endmodule",
    );
    let report = run(&mutant);
    assert!(!report.ok);
    assert_eq!(report.error.unwrap().code, "DISCONNECTED_PINS");
    assert_eq!(
        report.details["floating_input_pins"],
        json!([{"instance":"u0","master":"BUF_X1","pin":"A"}])
    );
    assert_eq!(
        report.details["undriven_nets"],
        json!([
            {"net":"dangling","sinks":["port:dangling"]}, {"net":"open","sinks":["u1/A"]}
        ])
    );
    assert_eq!(
        report.details["disconnected_output_ports"],
        json!(["dangling"])
    );
    assert_eq!(
        report.details["multi_driven_nets"],
        json!([{"net":"y","drivers":["u0/Y","u1/Y"]}])
    );

    let liberty = write(
        dir.path(),
        "cells.lib",
        r#"
      library(example) {
        cell(BUF_X1) {
          pin(A) { direction : input; }
          pin(Y) { direction : output; }
        }
      }
    "#,
    );
    assert!(
        checks::disconnected_pins(&netlist, &[], &[&liberty], 0, &bounds)
            .unwrap()
            .ok
    );
    let empty_pin = write(
        dir.path(),
        "empty.v",
        "module top(input a, output y); BUF_X1 u0 (.A(), .Y(y)); endmodule",
    );
    assert_eq!(
        checks::disconnected_pins(&empty_pin, &[], &[&liberty], 0, &bounds)
            .unwrap()
            .metrics["floating_input_pins"],
        1
    );
    let cycle = write(
        dir.path(),
        "cycle.v",
        "module top(output y); wire w; assign w = y; assign y = w; endmodule",
    );
    assert_eq!(
        checks::disconnected_pins(&cycle, &[], &[], 0, &bounds)
            .unwrap()
            .details["disconnected_output_ports"],
        json!(["y"])
    );
}

#[test]
fn macro_pin_buses_resolve_structural_concatenations() {
    let dir = tempfile::tempdir().unwrap();
    let cells = write(
        dir.path(),
        "macro.lef",
        r#"
        MACRO BANK
          CLASS BLOCK ;
          SIZE 11 BY 7 ;
          PIN A[1]
            DIRECTION INPUT ;
          END A[1]
          PIN A[0]
            DIRECTION INPUT ;
          END A[0]
          PIN Y
            DIRECTION OUTPUT ;
          END Y
        END BANK
        END LIBRARY
    "#,
    );
    let clean = write(
        dir.path(),
        "clean.v",
        "module top(input a, b, output y); BANK bank (.A({a,b}), .Y(y)); endmodule",
    );
    let check = |path| {
        checks::disconnected_pins(path, &[&cells], &[], 0, &ResourceLimits::default()).unwrap()
    };
    assert!(check(&clean).ok);
    let mutant = write(
        dir.path(),
        "mutant.v",
        "module top(input a, output y); wire open; BANK bank (.A({a,open}), .Y(y)); endmodule",
    );
    assert_eq!(
        check(&mutant).details["undriven_nets"],
        json!([{"net":"open","sinks":["bank/A[0]"]}])
    );
}

#[test]
fn routed_wirelength_reports_exact_geometry_and_fails_over_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "demo.def", DEF);
    let report = |max| checks::wirelength(&path, &[], max, &ResourceLimits::default()).unwrap();
    let clean = report(Some(25.0));
    assert!(clean.ok);
    assert_eq!(clean.metrics["total_hpwl_um"], 20.0);
    assert_eq!(clean.metrics["total_routed_wirelength_um"], 25.0);
    assert_eq!(clean.metrics["total_vias"], 1);
    assert_eq!(clean.details["nets"][0]["name"], "long");
    assert_eq!(clean.details["nets"][0]["routed_wirelength_um"], 15.0);
    assert_eq!(clean.details["top_10_longest_nets"], json!(["long", "y"]));
    let over = report(Some(24.99));
    assert!(!over.ok);
    assert_eq!(over.error.unwrap().code, "WIRELENGTH_LIMIT");
    assert_eq!(
        over.details["threshold_metric"],
        "total_routed_wirelength_um"
    );
    let geometry = write(dir.path(), "cells.lef", LEF);
    let with_pins = write(
        dir.path(),
        "pins.def",
        DEF.replace(
            "- y + NET y + FIXED",
            "- y + NET y + LAYER M1 ( 0 0 ) ( 200 200 ) + FIXED",
        ),
    );
    let report =
        checks::wirelength(&with_pins, &[&geometry], None, &ResourceLimits::default()).unwrap();
    assert_eq!(report.details["missing_pin_geometries"], 0);
    assert_eq!(report.metrics["total_hpwl_um"], 16.4);
    let diagonal = write(
        dir.path(),
        "diagonal.def",
        DEF.replace("( 20000 * )", "( 20000 10001 )"),
    );
    assert_eq!(
        checks::wirelength(&diagonal, &[], None, &ResourceLimits::default())
            .unwrap_err()
            .code,
        "CHECK_DEF"
    );
}

#[test]
fn cell_frequency_tracks_planted_instances_and_missing_lef_area() {
    let dir = tempfile::tempdir().unwrap();
    let lef = write(dir.path(), "cells.lef", LEF);
    let path = write(dir.path(), "demo.def", DEF);
    let run = |path| {
        checks::cell_frequency(
            CellSource::Def(path),
            &[&lef],
            &[],
            &ResourceLimits::default(),
        )
        .unwrap()
    };
    let clean = run(&path);
    assert!(clean.ok);
    assert_eq!(clean.metrics["total_instances"], 2);
    assert_eq!(clean.metrics["total_cell_area_um2"], 4.0);
    assert_eq!(clean.details["classes"]["buffer"], 2);
    let with_tap = DEF.replace("COMPONENTS 2 ;", "COMPONENTS 3 ;").replace(
        "END COMPONENTS",
        "- tap TAP_X1 + FIXED ( 0 0 ) N ;\nEND COMPONENTS",
    );
    let planted = write(dir.path(), "planted.def", &with_tap);
    let report = run(&planted);
    assert!(report.ok);
    assert_eq!(report.metrics["total_instances"], 3);
    assert_eq!(report.metrics["total_cell_area_um2"], 5.0);
    assert_eq!(report.details["classes"]["tap"], 1);
    assert_eq!(report.details["cells"][1]["master"], "TAP_X1");
    let unknown = write(
        dir.path(),
        "unknown.def",
        with_tap.replace("TAP_X1", "UNKNOWN"),
    );
    let report = run(&unknown);
    assert_eq!(report.error.unwrap().code, "CELL_AREA_MISSING");
    assert_eq!(report.metrics["instances_without_area"], 1);
}

#[test]
fn assigns_ignore_comments_but_reject_signal_aliases_and_report_ties() {
    let dir = tempfile::tempdir().unwrap();
    let source = write(
        dir.path(),
        "mapped.v",
        "module top(input b, output a);\n  /* assign fake = b; */ BUF_X1 u (.A(b), .Y(a));\nendmodule\n",
    );
    let bounds = ResourceLimits::default();
    assert!(checks::netlist_assigns(&source, false, &bounds).unwrap().ok);
    let source = write(
        dir.path(),
        "mutant.v",
        "module top(input b, output a, output t);\n// assign fake = b;\nassign t = 1'b0;\nassign a = b;\nendmodule\n",
    );
    let raw = checks::netlist_assigns(&source, false, &bounds).unwrap();
    assert_eq!(raw.metrics["forbidden_assign_statements"], 2);
    let waived = checks::netlist_assigns(&source, true, &bounds).unwrap();
    assert!(!waived.ok);
    assert_eq!(waived.error.unwrap().code, "NETLIST_ASSIGNS");
    assert_eq!(waived.metrics["constant_assign_statements"], 1);
    assert_eq!(waived.metrics["forbidden_assign_statements"], 1);
    assert_eq!(
        waived.details["statements"][1],
        json!({"line":4,"kind":"signal","assignments":[{"lhs":"a","rhs":"b","constant":false}]})
    );
    let source = write(
        dir.path(),
        "tie.v",
        "module top(output t); assign t = 1'b0; endmodule",
    );
    assert!(checks::netlist_assigns(&source, true, &bounds).unwrap().ok);
    let malformed = write(
        dir.path(),
        "broken.v",
        "module top(output t); assign t = ; endmodule",
    );
    assert_eq!(
        checks::netlist_assigns(&malformed, true, &bounds)
            .unwrap_err()
            .code,
        "CHECK_VERILOG"
    );
    let bounds = ResourceLimits {
        max_tokens: 3,
        ..bounds
    };
    assert_eq!(
        checks::netlist_assigns(&source, false, &bounds)
            .unwrap_err()
            .code,
        "DESIGN_BUDGET"
    );
}

#[test]
fn power_grid_detects_open_nodes_floating_islands_and_incomplete_schema() {
    let dir = tempfile::tempdir().unwrap();
    let bounds = ResourceLimits::default();
    let mut report = json!({
        "schema":"rusteda.pdn-connectivity.v1", "open_nodes":0, "floating_islands":[],
        "unconnected_instances":0,"worst_ir_drop_v":0.012, "em_violations":[]
    });
    let path = write(dir.path(), "grid.json", report.to_string());
    assert!(checks::power_grid(&path, &bounds).unwrap().ok);
    report["floating_islands"] = json!([{"layer":"M2","at_dbu":[20,30],"nodes":["a","b"]}]);
    report["open_nodes"] = json!([{"name":"b","at_dbu":[40,60]}]);
    let path = write(dir.path(), "grid.json", report.to_string());
    let report = checks::power_grid(&path, &bounds).unwrap();
    assert!(!report.ok);
    assert_eq!(report.error.unwrap().code, "POWER_GRID_CONNECTIVITY");
    assert_eq!(report.metrics["open_nodes"], 1);
    assert_eq!(
        report.details["floating_islands"][0]["at_dbu"],
        json!([20, 30])
    );
    assert_eq!(report.details["open_nodes"][0]["name"], "b");
    let malformed = write(
        dir.path(),
        "missing.json",
        r#"{"schema":"rusteda.pdn-connectivity.v1","open_nodes":0}"#,
    );
    assert_eq!(
        checks::power_grid(&malformed, &bounds).unwrap_err().code,
        "CHECK_PDN_SCHEMA"
    );
}

#[test]
fn manufacturability_reports_failed_missing_and_changed_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let artifact = write(root, "evidence.json", "{}\n");
    let digest = format!("{:x}", Sha256::digest(b"{}\n"));
    let steps = root.join("steps");
    fs::create_dir(&steps).unwrap();
    for step in [
        "drc",
        "drc_main",
        "drc_antenna",
        "lvs",
        "check_latchup",
        "check_density",
        "check_disconnected_pins",
        "check_netlist_assigns",
        "report_wirelength",
        "report_cell_frequency",
        "sta",
        "power",
        "ir_drop",
        "check_power_grid",
    ] {
        let path = artifact.to_str().unwrap();
        let data = json!({
            "schema":"rusteda.v1","kind":"design-step-receipt","step":step,"status":"completed",
            "recipe_key":"seed","cache_key":"hash","elapsed_seconds":0.001,"inputs":{},
            "outputs":{path:{"sha256":digest,"bytes":3,"directory":false}},"processes":[],
            "evidence":{"verdict":"passed","metrics":{},"error":null},"python_subprocesses":0
        });
        write(&steps, &format!("{step}.receipt.json"), data.to_string());
    }
    let run = || design_flow::report_manufacturability(root, None, VerifyMode::Native).unwrap();
    assert!(run().ok);
    for (step, code, metrics) in [
        (
            "drc_main",
            "DRC_MAIN_VIOLATIONS",
            json!({"total_violations": 1}),
        ),
        ("lvs", "LVS_MISMATCH", json!({"mismatches": 1})),
    ] {
        let path = steps.join(format!("{step}.receipt.json"));
        let good = read(&path);
        let mut bad = good.clone();
        bad["status"] = json!("failed");
        bad["evidence"] = json!({
            "verdict": "failed", "error": {"code": code, "message": "planted defect"}, "metrics": metrics
        });
        fs::write(&path, bad.to_string()).unwrap();
        let report = run();
        assert!(!report.ok);
        assert_eq!(report.details["verdict"], "failed");
        assert_eq!(report.metrics["failed_or_blocked"], 1);
        assert_eq!(report.details["checks"][step]["error"]["code"], code);
        assert!(
            fs::read_to_string(root.join("manufacturability.md"))
                .unwrap()
                .contains(&format!(
                    "| {} | Failed | {code} planted defect |",
                    step.replace('_', " ")
                ))
        );
        fs::write(&path, good.to_string()).unwrap();
        assert!(run().ok);
    }
    let sta = steps.join("sta.receipt.json");
    let mut failed = read(&sta);
    failed["status"] = json!("failed");
    failed["evidence"]["verdict"] = json!("failed");
    failed["evidence"]["error"] = json!({"code":"STA_CHECK","message":"hold violation on u1/D"});
    fs::write(sta, failed.to_string()).unwrap();
    fs::remove_file(steps.join("check_latchup.receipt.json")).unwrap();
    let mutant = run();
    assert_eq!(mutant.error.unwrap().code, "MANUFACTURABILITY_INCOMPLETE");
    assert_eq!(mutant.metrics["missing"], 1);
    assert_eq!(mutant.metrics["failed_or_blocked"], 1);
    assert_eq!(
        mutant.details["checks"]["check_latchup"]["verdict"],
        "missing"
    );
    assert_eq!(
        mutant.details["checks"]["sta"]["error"]["message"],
        "hold violation on u1/D"
    );
    assert!(
        fs::read_to_string(root.join("manufacturability.md"))
            .unwrap()
            .contains("| sta | Failed | STA_CHECK hold violation on u1/D |")
    );
    fs::write(artifact, "changed").unwrap();
    assert_eq!(
        run().details["checks"]["drc"]["error"]["code"],
        "DESIGN_ARTIFACT_CHANGED"
    );
}

fn config(name: &str, pdk: &str) -> Value {
    json!({
        "schema":"rusteda.design.v1","design_name":name,"rtl_files":[format!("{name}.v")],
        "pdk":pdk,"clock_port":"clk","clock_period_ns":100.0,"threads":2,"macros":[]
    })
}

#[test]
fn schema_is_strict_and_pdk_aliases_canonicalize() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    for (name, pdk, scl) in [
        ("ihp", Pdk::Ihp, "sg13g2_stdcell"),
        ("sky130", Pdk::Sky130, "sky130_fd_sc_hd"),
        ("gf180", Pdk::Gf180, "gf180mcu_fd_sc_mcu7t5v0"),
    ] {
        let design = Design::load(&write(
            path,
            "design.json",
            config("demo", name).to_string(),
        ))
        .unwrap();
        assert_eq!(design.pdk, pdk);
        assert_eq!(design.scl(), scl);
        assert_eq!(design.top(), "demo");
        assert!(!design.infer_sram && !design.lint && !design.lec);
        assert!(design.simulation.is_none());
    }
    let mut malformed = config("demo", "ihp");
    malformed["additional_field"] = json!(false);
    assert_eq!(
        Design::load(&write(path, "bad.json", malformed.to_string()))
            .unwrap_err()
            .code,
        "DESIGN_SCHEMA"
    );
    let mut malformed = config("demo", "ihp");
    malformed["limits"] = json!({"resources":{"max_tokens":0}});
    assert_eq!(
        Design::load(&write(path, "bad.json", malformed.to_string()))
            .unwrap_err()
            .code,
        "DESIGN_LIMITS"
    );
}

#[test]
fn simulation_configuration_validates_outputs_and_sdf_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = config("demo", "ihp");
    for spec in [
        json!({"testbench":"bench.sv"}),
        json!({"top":"invalid top"}),
        json!({"sdf_corner":"min"}),
        json!({"sdf":"", "sdf_corner":"max"}),
        json!({"vcd":"../wave.vcd"}),
        json!({"vcd":"/tmp/wave.vcd"}),
        json!({"vcd":"wave.vcd", "vcd_scope":"tb//dut"}),
    ] {
        settings["simulation"] = spec;
        let config = write(dir.path(), "design.json", settings.to_string());
        assert_eq!(Design::load(&config).unwrap_err().code, "DESIGN_SIMULATION");
    }
    settings["simulation"] = json!({
        "testbench":"bench.sv", "top":"tb", "sdf":"timing.sdf", "sdf_corner":"min",
        "sdf_scope":"tb.dut", "vcd":"waves/run.vcd", "vcd_scope":"tb/dut",
    });
    settings["lint"] = json!(true);
    settings["lec"] = json!(true);
    settings["infer_sram"] = json!(true);
    let config = write(dir.path(), "design.json", settings.to_string());
    let loaded = Design::load(&config).unwrap();
    assert!(loaded.infer_sram && loaded.lint && loaded.lec);
    assert_eq!(
        loaded.simulation.unwrap().vcd.as_deref(),
        Some(Path::new("waves/run.vcd"))
    );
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
    let plan = |args: &[&str]| {
        let (ok, result) = flow_cli(&bin, "plan", &config, &output, args);
        assert!(ok, "{result}");
        result
    };
    let normal = plan(&[]);
    let inferred = plan(&["--infer-sram"]);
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
    assert_eq!(report["metrics"]["partial"], 0, "{pdk}/{name}: {report}");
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
            write(&dir, "design.sdc", "# Combinational fixture\n");
            settings.as_object_mut().unwrap().remove("clock_port");
            settings["sdc"] = json!("design.sdc");
            settings["close_antenna"] = json!(close_antenna);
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
            "sta",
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
        let expected = if step["status"] == "completed" {
            "cached"
        } else {
            "failed"
        };
        assert_eq!(
            stage(&second, step["step"].as_str().unwrap())["status"],
            expected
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

#[test]
fn macro_place_and_pdn_schema_validation_and_backwards_compat() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();

    // Existing rusteda.design.v1 configs without macro_place / pdn stay untouched.
    let base = Design::load(&write(path, "base.json", config("demo", "ihp").to_string())).unwrap();
    assert!(base.macro_place.is_none());
    assert!(base.pdn.is_none());

    // Defaults deserialize cleanly.
    let mut defaults = config("demo", "ihp");
    defaults["macro_place"] = json!({});
    defaults["pdn"] = json!({});
    let loaded = Design::load(&write(path, "defaults.json", defaults.to_string())).unwrap();
    let mp = loaded.macro_place.unwrap();
    assert!(!mp.enabled);
    assert!(mp.halo_um.is_none());
    assert!(mp.channel_um.is_none());
    assert!(mp.peripheral_weight.is_none());
    assert!(mp.seed.is_none());
    assert!(mp.max_clusters.is_none());
    let pdn = loaded.pdn.unwrap();
    assert!(pdn.spec.is_none());
    assert!(pdn.validate_ir);

    // Full valid configuration.
    let mut full = config("demo", "ihp");
    full["macro_place"] = json!({
        "enabled": true,
        "halo_um": 8.0,
        "channel_um": 12.0,
        "peripheral_weight": 1.5,
        "seed": 42,
        "max_clusters": 128
    });
    full["pdn"] = json!({
        "spec": "pdn.json",
        "validate_ir": false
    });
    let loaded = Design::load(&write(path, "full.json", full.to_string())).unwrap();
    let mp = loaded.macro_place.unwrap();
    assert!(mp.enabled);
    assert_eq!(mp.halo_um, Some(8.0));
    assert_eq!(mp.channel_um, Some(12.0));
    assert_eq!(mp.peripheral_weight, Some(1.5));
    assert_eq!(mp.seed, Some(42));
    assert_eq!(mp.max_clusters, Some(128));
    let pdn = loaded.pdn.unwrap();
    assert_eq!(pdn.spec.as_deref(), Some(Path::new("pdn.json")));
    assert!(!pdn.validate_ir);

    // Invalid bounds for macro_place are rejected with DESIGN_MACRO_PLACE.
    for bad_mp in [
        json!({"enabled": true, "halo_um": -1.0}),
        json!({"enabled": true, "halo_um": 20000.0}),
        json!({"enabled": true, "channel_um": -0.5}),
        json!({"enabled": true, "peripheral_weight": -0.1}),
        json!({"enabled": true, "peripheral_weight": 5000.0}),
        json!({"enabled": true, "max_clusters": 0}),
        json!({"enabled": true, "max_clusters": 200000}),
    ] {
        let mut settings = config("demo", "ihp");
        settings["macro_place"] = bad_mp;
        let file = write(path, "bad-mp.json", settings.to_string());
        assert_eq!(Design::load(&file).unwrap_err().code, "DESIGN_MACRO_PLACE");
    }

    // Unknown fields inside macro_place and pdn are rejected by deny_unknown_fields.
    let mut bad_unknown_mp = config("demo", "ihp");
    bad_unknown_mp["macro_place"] = json!({"enabled": true, "extra_key": 1});
    assert_eq!(
        Design::load(&write(path, "unk-mp.json", bad_unknown_mp.to_string()))
            .unwrap_err()
            .code,
        "DESIGN_SCHEMA"
    );
    let mut bad_unknown_pdn = config("demo", "ihp");
    bad_unknown_pdn["pdn"] = json!({"spec": "pdn.json", "extra_key": true});
    assert_eq!(
        Design::load(&write(path, "unk-pdn.json", bad_unknown_pdn.to_string()))
            .unwrap_err()
            .code,
        "DESIGN_SCHEMA"
    );

    // Empty PDN spec path rejected with DESIGN_PDN.
    let mut bad_pdn = config("demo", "ihp");
    bad_pdn["pdn"] = json!({"spec": ""});
    assert_eq!(
        Design::load(&write(path, "bad-pdn.json", bad_pdn.to_string()))
            .unwrap_err()
            .code,
        "DESIGN_PDN"
    );
}

fn build_mock_native_tool(dir: &Path) -> PathBuf {
    let src = write(
        dir,
        "mock_tool.rs",
        r#"
use std::{env, fs, path::PathBuf, process};

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].as_str())
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let known = [
        "synth", "gds-layer-map", "rc-profile", "bundle-cell-gds", "macro-place", "pdn",
        "import-pdk", "place", "clock-tree", "route", "close-antenna", "export-def",
        "export-verilog", "export-gds", "info", "extract", "init", "import", "run",
        "report", "power", "ir-drop", "verify-workspace", "check-density", "check", "compare",
    ];
    let sub = args.iter().find(|a| known.contains(&a.as_str())).map(String::as_str).unwrap_or("");
    let ws = flag(&args, "--workspace").or_else(|| flag(&args, "-w")).map(PathBuf::from);
    match sub {
        "synth" => {
            let out = flag(&args, "--out").unwrap();
            let rep = flag(&args, "--report").unwrap();
            fs::write(out, "module demo(input clk, input a, output q); sg13g2_buf_1 u0 (.A(a), .X(q)); SRAM_MACRO u_mem (.A(a), .Y(q)); endmodule\n").unwrap();
            fs::write(rep, "{}\n").unwrap();
        }
        "gds-layer-map" | "rc-profile" | "bundle-cell-gds" => {
            fs::write(flag(&args, "--out").unwrap(), "{}\n").unwrap();
        }
        "macro-place" => {
            let out_fp = flag(&args, "--out-floorplan").unwrap();
            let out_phys = flag(&args, "--out-physical-config").unwrap();
            let out_rep = flag(&args, "--out-report").unwrap();
            if flag(&args, "--seed") == Some("999") {
                fs::write(out_rep, "{\"ok\":false,\"status\":\"failed\",\"error\":{\"code\":\"MACRO_OVERLAP\",\"message\":\"planted macro overlap\"}}\n").unwrap();
                process::exit(1);
            }
            let fp_in = fs::read_to_string(flag(&args, "--floorplan").unwrap()).unwrap();
            let phys_in = fs::read_to_string(flag(&args, "--physical-config").unwrap()).unwrap();
            let updated_fp = fp_in.replace(
                "\"macro_placements\": {}",
                "\"macro_placements\": {\"u_mem\": {\"x\": 20000, \"y\": 20000, \"orientation\": \"N\"}}",
            );
            fs::write(out_fp, updated_fp).unwrap();
            fs::write(out_phys, phys_in.replace("{", "{\"macro_place_tag\":\"auto\",")).unwrap();
            let argv_json: Vec<String> = args.iter().map(|s| format!("{:?}", s)).collect();
            fs::write(
                out_rep,
                format!("{{\"ok\":true,\"status\":\"placed\",\"macros_placed\":1,\"hpwl_um\":42.5,\"argv\":[{}]}}\n", argv_json.join(",")),
            ).unwrap();
        }
        "pdn" => {
            let spec_text = fs::read_to_string(flag(&args, "--spec").unwrap()).unwrap();
            let out_pdn = flag(&args, "--out-pdn").unwrap();
            let out_def = flag(&args, "--out-def");
            let out_rep = flag(&args, "--out-report").unwrap();
            let argv_json: Vec<String> = args.iter().map(|s| format!("{:?}", s)).collect();
            if spec_text.contains("\"simulate_fail\":\"ir\"") {
                fs::write(
                    out_rep,
                    format!("{{\"ok\":false,\"status\":\"violations\",\"ir_violations\":3,\"open_nodes\":1,\"error\":{{\"code\":\"IR_DROP\",\"message\":\"planted pdn ir violation\"}},\"argv\":[{}]}}\n", argv_json.join(",")),
                ).unwrap();
                process::exit(1);
            }
            if spec_text.contains("\"simulate_fail\":\"crash\"") {
                eprintln!("simulated pdn tool crash");
                process::exit(2);
            }
            fs::write(out_pdn, "{\"schema\":\"rustroad.pdn.v1\",\"stripes\":8}\n").unwrap();
            if let Some(def_out) = out_def {
                fs::write(def_out, "VERSION 5.8 ;\nDESIGN demo ;\nEND DESIGN\n").unwrap();
            }
            fs::write(
                out_rep,
                format!("{{\"ok\":true,\"status\":\"passed\",\"open_nodes\":0,\"floating_islands\":0,\"unconnected_instances\":0,\"em_violations\":0,\"ir_violations\":0,\"worst_ir_drop_percent\":0.42,\"argv\":[{}]}}\n", argv_json.join(",")),
            ).unwrap();
        }
        "import-pdk" => {
            let ws = ws.unwrap();
            fs::create_dir_all(&ws).unwrap();
            fs::write(ws.join("HEAD"), "rev1\n").unwrap();
            fs::copy(flag(&args, "--floorplan").unwrap(), ws.join("imported-floorplan.json")).unwrap();
            fs::copy(flag(&args, "--physical-config").unwrap(), ws.join("imported-physical.json")).unwrap();
            println!("{{\"rev\":\"rev1\"}}");
        }
        "place" => {
            fs::write(ws.unwrap().join("HEAD"), "rev2\n").unwrap();
            println!("{{}}");
        }
        "clock-tree" => {
            fs::write(ws.unwrap().join("HEAD"), "rev3\n").unwrap();
            println!("{{}}");
        }
        "route" => {
            fs::write(ws.unwrap().join("HEAD"), "rev4\n").unwrap();
            println!("{{}}");
        }
        "close-antenna" => {
            fs::write(ws.unwrap().join("HEAD"), "rev5\n").unwrap();
            println!("{{\"schema\":\"rusteda.v1\",\"engine\":\"rustroad\",\"command\":\"rustroad close-antenna\",\"ok\":true,\"pdk\":\"ihp-sg13g2\",\"status\":\"closed\",\"base_rev\":\"rev4\",\"new_rev\":\"rev5\",\"violations_before\":0,\"violations_after\":0,\"diodes_inserted\":0,\"metal_jumpers_applied\":0,\"via_offsets_applied\":0,\"rounds\":1,\"partial_model_nets\":0}}");
        }
        "export-def" => {
            println!("VERSION 5.8 ;\nDESIGN demo ;\nUNITS DISTANCE MICRONS 1000 ;\nCOMPONENTS 1 ;\n- u0 sg13g2_buf_1 + PLACED ( 10000 10000 ) N ;\nEND COMPONENTS\nPINS 1 ;\n- q + NET q + FIXED ( 20000 10000 ) N ;\nEND PINS\nNETS 1 ;\n- q ( u0 X ) ( PIN q ) + ROUTED Metal1 ( 10000 10000 ) ( 20000 * ) ;\nEND NETS\nEND DESIGN");
        }
        "export-verilog" => {
            if args.iter().any(|a| a == "--include-power") {
                println!("module demo(inout wire VDD, inout wire VSS, input clk, input a, output q); sg13g2_buf_1 u0 (.A(a), .X(q), .VDD(VDD), .VSS(VSS)); endmodule");
            } else {
                println!("module demo(input clk, input a, output q); sg13g2_buf_1 u0 (.A(a), .X(q)); endmodule");
            }
        }
        "export-gds" => {
            fs::write(flag(&args, "--out").unwrap(), b"GDS-MOCK-DATA").unwrap();
            println!("{{}}");
        }
        "info" => {
            println!("{{\"top\":\"demo\"}}");
        }
        "extract" => {
            fs::write(flag(&args, "--out").unwrap(), "*SPEF \"IEEE 1481-1998\"\n").unwrap();
            println!("{{}}");
        }
        "init" => {
            let ws = ws.unwrap();
            fs::create_dir_all(&ws).unwrap();
            fs::write(ws.join("HEAD"), "rev0\n").unwrap();
            println!("{{}}");
        }
        "import" | "run" => {
            println!("{{}}");
        }
        "report" => {
            let corner = flag(&args, "--corner").unwrap();
            println!("{{\"schema\":\"rusteda.v1\",\"ok\":true,\"scope\":{{\"corner\":\"{corner}\",\"wire_model\":\"spef_rc\"}},\"metrics\":{{\"wns_ns\":0.0,\"whs_ns\":0.0,\"violating_endpoints\":0,\"hold_violating_endpoints\":0,\"worst_setup_slack_ns\":5.0,\"worst_hold_slack_ns\":0.5,\"max_transition_violating\":0,\"max_capacitance_violating\":0,\"max_fanout_violating\":0}}}}");
        }
        "power" => {
            fs::write(flag(&args, "--out-rbin").unwrap(), b"RBIN").unwrap();
            println!("{{\"schema\":\"rusteda.v1\",\"ok\":true,\"corners\":[{{\"corner\":\"tt\",\"total_power_w\":0.001,\"instances\":[{{\"name\":\"u0\",\"internal_w\":0.0004,\"switching_w\":0.0005,\"leakage_w\":0.0001,\"total_w\":0.001}}]}},{{\"corner\":\"ss\",\"total_power_w\":0.0009,\"instances\":[]}},{{\"corner\":\"ff\",\"total_power_w\":0.0012,\"instances\":[]}}]}}");
        }
        "ir-drop" => {
            println!("{{\"schema\":\"rusteda.pdn-connectivity.v1\",\"open_nodes\":0,\"floating_islands\":[],\"unconnected_instances\":0,\"worst_ir_drop_v\":0.002,\"worst_ir_drop_percent\":0.13,\"em_violations\":[]}}");
        }
        "verify-workspace" => {
            println!("{{\"status\":\"validated\",\"revision\":\"rev5\"}}");
        }
        "check-density" => {
            println!("{{\"status\":\"passed\",\"final_nonfiller_utilization_percent\":25.0,\"max_percent\":85.0}}");
        }
        "check" => {
            let suite = flag(&args, "--suite").unwrap();
            if let Some(rdb) = flag(&args, "--out-rdb") {
                fs::write(rdb, "<report-database/>").unwrap();
            }
            if let Some(ov) = flag(&args, "--out-overlay") {
                fs::write(ov, "{\"schema\":\"rustlayout.overlay.v1\",\"kind\":\"drc\"}\n").unwrap();
            }
            println!("{{\"schema\":\"rusteda.v1\",\"ok\":true,\"status\":\"clean\",\"pdk\":\"ihp-sg13g2\",\"suite\":\"{suite}\",\"deck\":\"IHP\",\"top\":\"demo\",\"rules_evaluated\":10,\"total_violations\":0,\"rule_counts\":{{}},\"violations\":[],\"diagnostic\":null}}");
        }
        "compare" => {
            if let Some(ov) = flag(&args, "--out-overlay") {
                fs::write(ov, "{\"schema\":\"rustlayout.overlay.v1\",\"kind\":\"lvs\"}\n").unwrap();
            }
            println!("{{\"schema\":\"rusteda.v1\",\"ok\":true,\"verdict\":\"pass\",\"subcircuits_matched\":1,\"devices_layout\":2,\"devices_schematic\":2,\"nets_layout\":4,\"nets_schematic\":4,\"mismatches\":[],\"erc_issues\":[],\"error\":null}}");
        }
        other => {
            eprintln!("unexpected mock command: {other:?} args={args:?}");
            process::exit(99);
        }
    }
}
"#,
    );
    let bin = dir.join("mock-native-tool");
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| OsStr::new("rustc").to_os_string());
    let status = Command::new(rustc)
        .args(["-O", "-o"])
        .arg(&bin)
        .arg(&src)
        .status()
        .expect("compile mock native tool");
    assert!(status.success(), "rustc failed to build mock tool");
    bin
}

fn create_mock_ihp_pdk(root: &Path) -> PathBuf {
    let pdk = root.join("ihp-sg13g2");
    let scl = pdk.join("libs.ref/sg13g2_stdcell");
    for sub in [
        "libs.ref/sg13g2_stdcell/lef",
        "libs.ref/sg13g2_stdcell/lib",
        "libs.ref/sg13g2_stdcell/gds",
        "libs.ref/sg13g2_stdcell/cdl",
        "libs.tech/klayout/tech",
        "libs.tech/librelane/openrcx",
        "libs.tech/magic",
    ] {
        fs::create_dir_all(pdk.join(sub)).unwrap();
    }
    write(
        &scl.join("lef"),
        "sg13g2_tech.lef",
        "VERSION 5.8 ;\nUNITS DATABASE MICRONS 1000 ; END UNITS\nMANUFACTURINGGRID 0.005 ;\nLAYER Metal1 TYPE ROUTING ; END Metal1\nLAYER Via1 TYPE CUT ; END Via1\nSITE CoreSite CLASS CORE ; SIZE 0.48 BY 3.78 ; END CoreSite\nEND LIBRARY\n",
    );
    write(
        &scl.join("lef"),
        "sg13g2_stdcell.lef",
        "VERSION 5.8 ;\nMACRO sg13g2_buf_1\n  CLASS CORE ;\n  SIZE 1.44 BY 3.78 ;\n  SITE CoreSite ;\n  PIN A DIRECTION INPUT ; END A\n  PIN X DIRECTION OUTPUT ; END X\nEND sg13g2_buf_1\nMACRO sg13g2_tiehi\n  CLASS CORE TIEHIGH ;\n  SIZE 0.96 BY 3.78 ;\n  SITE CoreSite ;\n  PIN L_HI DIRECTION OUTPUT ; END L_HI\nEND sg13g2_tiehi\nMACRO sg13g2_tielo\n  CLASS CORE TIELOW ;\n  SIZE 0.96 BY 3.78 ;\n  SITE CoreSite ;\n  PIN L_LO DIRECTION OUTPUT ; END L_LO\nEND sg13g2_tielo\nEND LIBRARY\n",
    );
    for suffix in ["_typ_1p50V_25C", "_slow_1p35V_125C", "_fast_1p65V_m40C"] {
        write(
            &scl.join("lib"),
            &format!("sg13g2_stdcell{suffix}.lib"),
            "library(sg13g2) {}\n",
        );
    }
    write(&scl.join("gds"), "sg13g2_stdcell.gds", b"MOCK-STDCELL-GDS");
    write(
        &scl.join("cdl"),
        "sg13g2_stdcell.cdl",
        ".SUBCKT sg13g2_buf_1 A X VDD VSS\n.ENDS\n",
    );
    write(
        &pdk.join("libs.tech/klayout/tech"),
        "sg13g2.map",
        "Metal1 8 0\n",
    );
    write(
        &pdk.join("libs.tech/librelane/openrcx"),
        "ihp-sg13g2.nom.magic.rules",
        "# mock\n",
    );
    write(
        &pdk.join("libs.tech/magic"),
        "ihp-sg13g2.tech",
        "tech\nend\n",
    );
    write(
        &pdk.join("libs.tech/magic"),
        "ihp-sg13g2-extract.tech",
        "extract\nend\n",
    );
    pdk
}

#[test]
fn macro_place_and_pdn_end_to_end_argv_dag_and_failure_propagation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let tool = build_mock_native_tool(root);
    let pdk = create_mock_ihp_pdk(root);
    write(
        root,
        "demo.v",
        "module demo(input clk, input a, output q); assign q = a; endmodule\n",
    );
    let macro_lef = write(
        root,
        "sram.lef",
        "VERSION 5.8 ;\nMACRO SRAM_MACRO\n  CLASS BLOCK ;\n  SIZE 12 BY 10 ;\n  PIN A DIRECTION INPUT ; END A\n  PIN Y DIRECTION OUTPUT ; END Y\nEND SRAM_MACRO\nEND LIBRARY\n",
    );
    write(root, "sram.gds", b"MOCK-MACRO-GDS");
    write(root, "sram.lib", "library(sram) {}\n");
    let pdn_spec = write(
        root,
        "pdn.json",
        json!({"schema": "rustroad.pdn.v1", "voltage_domains": [{"name": "CORE", "vdd": "VDD", "vss": "VSS"}]}).to_string(),
    );

    let tools_cfg = json!({
        "rustsys": tool,
        "rustroad": tool,
        "ruststa": tool,
        "rustrcx": tool,
        "rustlayout": tool,
        "rustdrc": tool,
        "rustlvs": tool,
        "rusteda": tool,
    });

    // 1. Backwards compatibility: omitted macro_place/pdn vs disabled macro_place/empty pdn.
    let mut base_cfg = config("demo", "ihp");
    base_cfg["pdk_root"] = json!(pdk);
    base_cfg["tools"] = tools_cfg.clone();
    let base_path = write(root, "base-design.json", base_cfg.to_string());
    let base_plan = design_flow::plan(
        &base_path,
        &design_flow::Options {
            output: Some(root.join("out-base")),
            ..Default::default()
        },
    )
    .unwrap();
    let step_ids = |plan: &Value| -> Vec<String> {
        plan["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap().to_string())
            .collect()
    };
    let find_step = |plan: &Value, id: &str| -> Value {
        plan["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == id)
            .unwrap_or_else(|| panic!("missing step {id}"))
            .clone()
    };
    assert!(!step_ids(&base_plan).contains(&"macro_place".to_string()));
    assert!(!step_ids(&base_plan).contains(&"pdn".to_string()));
    assert_eq!(base_plan["macro_place"], false);
    assert_eq!(base_plan["pdn"], false);
    assert_eq!(base_plan["python_subprocesses"], 0);

    // 2. Full macro_place + pdn (validate_ir default = true) plan & run.
    let mut cfg = base_cfg.clone();
    cfg["macros"] = json!([{
        "master": "SRAM_MACRO",
        "lef": "sram.lef",
        "gds": "sram.gds",
        "liberty": "sram.lib",
        "placements": {}
    }]);
    cfg["macro_place"] = json!({
        "enabled": true,
        "halo_um": 8.0,
        "channel_um": 12.0,
        "peripheral_weight": 1.25,
        "seed": 7,
        "max_clusters": 64
    });
    cfg["pdn"] = json!({
        "spec": "pdn.json"
    });
    let cfg_path = write(root, "design.json", cfg.to_string());
    let out_pass = root.join("out-pass");
    let opts = design_flow::Options {
        output: Some(out_pass.clone()),
        ..Default::default()
    };
    let plan = design_flow::plan(&cfg_path, &opts).unwrap();
    assert_eq!(plan["macro_place"], true);
    assert_eq!(plan["pdn"], true);
    assert_eq!(plan["python_subprocesses"], 0);

    // Verify exact DAG ordering: floorplan < macro_place < import_pdk < ... < power < pdn < report_manufacturability
    let ids = step_ids(&plan);
    let pos = |name: &str| ids.iter().position(|id| id == name).unwrap();
    assert!(pos("floorplan") < pos("macro_place"));
    assert_eq!(pos("macro_place"), pos("floorplan") + 1);
    assert!(pos("macro_place") < pos("import_pdk"));
    assert!(pos("power") < pos("pdn"));
    assert!(pos("pdn") < pos("report_manufacturability"));

    // Verify exact macro_place argv construction & dependencies.
    let mp_step = find_step(&plan, "macro_place");
    assert_eq!(
        mp_step["depends_on"],
        json!(["prepare_inputs", "synth", "floorplan"])
    );
    let mp_args: Vec<&str> = mp_step["commands"][0]["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let has_pair = |args: &[&str], k: &str, v_suffix: &str| {
        args.windows(2)
            .any(|w| w[0] == k && w[1].ends_with(v_suffix))
    };
    assert!(mp_args.contains(&"macro-place"));
    assert!(has_pair(&mp_args, "--tech-lef", "sg13g2_tech.lef"));
    assert!(has_pair(&mp_args, "--cell-lef", "sg13g2_stdcell.lef"));
    assert!(has_pair(
        &mp_args,
        "--macro-lef",
        macro_lef.file_name().unwrap().to_str().unwrap()
    ));
    assert!(has_pair(&mp_args, "--netlist", "artifacts/synth/mapped.v"));
    assert!(has_pair(
        &mp_args,
        "--floorplan",
        "artifacts/floorplan/floorplan.json"
    ));
    assert!(has_pair(
        &mp_args,
        "--physical-config",
        "artifacts/prepare_inputs/physical.json"
    ));
    assert!(has_pair(&mp_args, "--halo-um", "8"));
    assert!(has_pair(&mp_args, "--channel-um", "12"));
    assert!(has_pair(&mp_args, "--peripheral-weight", "1.25"));
    assert!(has_pair(&mp_args, "--seed", "7"));
    assert!(has_pair(&mp_args, "--max-clusters", "64"));
    assert!(has_pair(
        &mp_args,
        "--out-floorplan",
        "artifacts/macro_place/floorplan.json"
    ));
    assert!(has_pair(
        &mp_args,
        "--out-physical-config",
        "artifacts/macro_place/physical.json"
    ));
    assert!(has_pair(
        &mp_args,
        "--out-report",
        "artifacts/macro_place/report.json"
    ));

    // Verify import_pdk consumes macro_place outputs.
    let imp_step = find_step(&plan, "import_pdk");
    assert!(
        imp_step["depends_on"]
            .as_array()
            .unwrap()
            .contains(&json!("macro_place"))
    );
    let imp_args: Vec<&str> = imp_step["commands"][0]["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(has_pair(
        &imp_args,
        "--floorplan",
        "artifacts/macro_place/floorplan.json"
    ));
    assert!(has_pair(
        &imp_args,
        "--physical-config",
        "artifacts/macro_place/physical.json"
    ));

    // Verify pdn argv construction & dependencies (validate_ir = true).
    let pdn_step = find_step(&plan, "pdn");
    assert_eq!(
        pdn_step["depends_on"],
        json!(["macro_place", "close_antenna", "power"])
    );
    let pdn_args: Vec<&str> = pdn_step["commands"][0]["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(pdn_args.contains(&"pdn"));
    assert!(has_pair(&pdn_args, "--spec", "pdn.json"));
    assert!(has_pair(&pdn_args, "--tech-lef", "sg13g2_tech.lef"));
    assert!(has_pair(&pdn_args, "--cell-lef", "sg13g2_stdcell.lef"));
    assert!(has_pair(&pdn_args, "--macro-lef", "sram.lef"));
    assert!(has_pair(
        &pdn_args,
        "--floorplan",
        "artifacts/macro_place/floorplan.json"
    ));
    assert!(has_pair(
        &pdn_args,
        "--def",
        "artifacts/close_antenna/routed.def"
    ));
    assert!(has_pair(
        &pdn_args,
        "--power-report",
        "artifacts/power/report.json"
    ));
    assert!(has_pair(&pdn_args, "--out-pdn", "artifacts/pdn/pdn.json"));
    assert!(has_pair(&pdn_args, "--out-def", "artifacts/pdn/pdn.def"));
    assert!(has_pair(
        &pdn_args,
        "--out-report",
        "artifacts/pdn/report.json"
    ));

    // Execute full end-to-end flow with native mock tool.
    let summary = design_flow::run(&cfg_path, &opts).unwrap();
    assert_eq!(summary["ok"], true, "{summary}");
    assert_eq!(summary["python_subprocesses"], 0);
    assert_eq!(stage(&summary, "macro_place")["status"], "completed");
    assert_eq!(stage(&summary, "import_pdk")["status"], "completed");
    assert_eq!(stage(&summary, "pdn")["status"], "completed");
    assert_eq!(summary["manufacturability"]["verdict"], "passed");

    // Verify import_pdk actually received the auto-placed floorplan and physical config.
    let imported_fp = read(out_pass.join("artifacts/import_pdk/workspace/imported-floorplan.json"));
    assert_eq!(imported_fp["macro_placements"]["u_mem"]["x"], 20000);
    let imported_phys =
        read(out_pass.join("artifacts/import_pdk/workspace/imported-physical.json"));
    assert_eq!(imported_phys["macro_place_tag"], "auto");

    // Verify pdn is surfaced in manufacturability.json & manufacturability.md and zero Python.
    let mfg = read(out_pass.join("manufacturability.json"));
    assert_eq!(mfg["ok"], true);
    assert_eq!(mfg["details"]["checks"]["pdn"]["verdict"], "passed");
    assert_eq!(
        mfg["details"]["checks"]["pdn"]["metrics"]["worst_ir_drop_percent"],
        0.42
    );
    let mfg_md = fs::read_to_string(out_pass.join("manufacturability.md")).unwrap();
    assert!(mfg_md.contains("| pdn | Passed |"));
    for entry in fs::read_dir(out_pass.join("steps")).unwrap() {
        assert_eq!(read(entry.unwrap().path())["python_subprocesses"], 0);
    }

    // Standalone report_manufacturability also picks up pdn receipt.
    let standalone =
        design_flow::report_manufacturability(&out_pass, None, VerifyMode::Native).unwrap();
    assert!(standalone.ok);
    assert_eq!(standalone.details["checks"]["pdn"]["verdict"], "passed");

    // 3. Cache invalidation when PDN spec changes.
    fs::write(
        &pdn_spec,
        json!({"schema": "rustroad.pdn.v1", "voltage_domains": [{"name": "CORE", "vdd": "VDD", "vss": "VSS"}], "pitch_um": 24.0}).to_string(),
    )
    .unwrap();
    let rerun = design_flow::run(&cfg_path, &opts).unwrap();
    assert_eq!(rerun["ok"], true);
    assert_eq!(stage(&rerun, "macro_place")["status"], "cached");
    assert_eq!(stage(&rerun, "pdn")["status"], "completed");

    // 4. Failure propagation: pdn IR violations fail pdn and manufacturability.
    fs::write(
        &pdn_spec,
        json!({"schema": "rustroad.pdn.v1", "simulate_fail": "ir"}).to_string(),
    )
    .unwrap();
    let pdn_fail = design_flow::run(&cfg_path, &opts).unwrap();
    assert_eq!(pdn_fail["ok"], false);
    assert_eq!(stage(&pdn_fail, "pdn")["status"], "failed");
    assert_eq!(
        stage(&pdn_fail, "pdn")["evidence"]["error"]["code"],
        "PDN_CHECK"
    );
    assert_eq!(pdn_fail["manufacturability"]["verdict"], "failed");
    let mfg_fail_md = fs::read_to_string(out_pass.join("manufacturability.md")).unwrap();
    assert!(mfg_fail_md.contains("| pdn | Failed | PDN_CHECK planted pdn ir violation |"));

    // 5. pdn with validate_ir = false omits --power-report and power dependency.
    fs::write(&pdn_spec, json!({"schema": "rustroad.pdn.v1"}).to_string()).unwrap();
    let mut no_ir_cfg = cfg.clone();
    no_ir_cfg["pdn"] = json!({"spec": "pdn.json", "validate_ir": false});
    let no_ir_path = write(root, "design-no-ir.json", no_ir_cfg.to_string());
    let no_ir_plan = design_flow::plan(
        &no_ir_path,
        &design_flow::Options {
            output: Some(root.join("out-no-ir")),
            ..Default::default()
        },
    )
    .unwrap();
    let no_ir_pdn = find_step(&no_ir_plan, "pdn");
    assert_eq!(
        no_ir_pdn["depends_on"],
        json!(["macro_place", "close_antenna"])
    );
    assert!(
        !no_ir_pdn["commands"][0]["args"]
            .as_array()
            .unwrap()
            .contains(&json!("--power-report"))
    );

    // 6. Failure propagation: macro_place failure blocks import_pdk and fails flow.
    let mut mp_fail_cfg = cfg.clone();
    mp_fail_cfg["macro_place"]["seed"] = json!(999);
    let mp_fail_path = write(root, "design-mp-fail.json", mp_fail_cfg.to_string());
    let mp_fail = design_flow::run(
        &mp_fail_path,
        &design_flow::Options {
            output: Some(root.join("out-mp-fail")),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(mp_fail["ok"], false);
    assert_eq!(stage(&mp_fail, "macro_place")["status"], "failed");
    assert_eq!(stage(&mp_fail, "import_pdk")["status"], "blocked");
    assert_eq!(mp_fail["manufacturability"]["verdict"], "failed");
}
