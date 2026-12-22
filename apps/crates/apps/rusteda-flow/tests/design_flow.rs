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
    fs,
    path::{Path, PathBuf},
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
        "lint",
        "lec",
        "lec_routed",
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
        let corner = json!({"verdict":"passed", "error":null, "metrics":{
            "drv_status":"met", "max_transition_status":"met", "max_capacitance_status":"met", "max_fanout_status":"met",
            "violating_endpoints":0, "hold_violating_endpoints":0, "max_transition_violating":0,
            "max_capacitance_violating":0, "max_fanout_violating":0
        }});
        let metrics = match step {
            "sta" => json!({"ss":corner, "tt":corner, "ff":corner}),
            "lec" | "lec_routed" => {
                json!({"status":"equivalent","proof_outputs":1,"matched_state_bits":0})
            }
            "lint" => json!({"errors":0,"warnings":0}),
            _ => json!({}),
        };
        let data = json!({
            "schema":"rusteda.v1","kind":"design-step-receipt","step":step,"status":"completed",
            "recipe_key":"seed","cache_key":"hash","elapsed_seconds":0.001,"inputs":{},
            "outputs":{path:{"sha256":digest,"bytes":3,"directory":false}},"processes":[],
            "evidence":{"verdict":"passed","metrics":metrics,"error":null},"python_subprocesses":0
        });
        write(&steps, &format!("{step}.receipt.json"), data.to_string());
    }
    let run = || design_flow::report_manufacturability(root, None, VerifyMode::Native).unwrap();
    assert!(run().ok);
    for (step, pointer, replacement) in [
        ("sta", "/ss/metrics/drv_status", json!("partial")),
        ("sta", "/tt/metrics/max_transition_violating", json!(1)),
        ("sta", "/ff", Value::Null),
        ("lec", "/status", json!("unverified")),
        ("lec_routed", "/matched_state_bits", Value::Null),
        ("lint", "/errors", json!(1)),
    ] {
        let path = steps.join(format!("{step}.receipt.json"));
        let good = read(&path);
        let mut bad = good.clone();
        *bad["evidence"]["metrics"].pointer_mut(pointer).unwrap() = replacement;
        fs::write(&path, bad.to_string()).unwrap();
        let report = run();
        assert!(!report.ok, "{step} {pointer}");
        assert_eq!(
            report.details["checks"][step]["error"]["code"],
            "DESIGN_STEP_RECEIPT"
        );
        fs::write(&path, good.to_string()).unwrap();
    }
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
    failed["evidence"]["metrics"]["ff"]["verdict"] = json!("failed");
    failed["evidence"]["metrics"]["ff"]["metrics"]["hold_violating_endpoints"] = json!(1);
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
            .contains("| sta | Failed | STA_CHECK hold violation on u1/D, tt drv_status=met, ss drv_status=met, ff drv_status=met |")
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

#[test]
fn disconnected_pins_rejects_positional_and_mixed_connections() {
    let dir = tempfile::tempdir().unwrap();
    let lef = write(dir.path(), "cells.lef", LEF);
    let mixed = write(
        dir.path(),
        "mixed.v",
        "module top(input a, output y);\n  BUF_X1 u0(.A(a), y);\nendmodule\n",
    );
    let err =
        checks::disconnected_pins(&mixed, &[lef.as_path()], &[], 0, &ResourceLimits::default())
            .unwrap_err();
    assert_eq!(err.code, "CHECK_VERILOG", "{err:?}");

    let positional = write(
        dir.path(),
        "positional.v",
        "module top(input a, output y);\n  BUF_X1 u0(a, y);\nendmodule\n",
    );
    let err = checks::disconnected_pins(
        &positional,
        &[lef.as_path()],
        &[],
        0,
        &ResourceLimits::default(),
    )
    .unwrap_err();
    assert_eq!(err.code, "CHECK_PIN_DIRECTIONS", "{err:?}");
    assert!(
        err.message.contains("named connections"),
        "unexpected error: {err:?}"
    );
}
