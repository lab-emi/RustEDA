// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Real tool gate. Build headless rusteda and companion engines first, then
//! run cargo test -p rusteda-flow --test virtual_analog -- --ignored --nocapture.
#![deny(unsafe_code)]
mod fixtures;

use rusteda_ams_contract::{AbstractTier, MacroAbstractDoc};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const MANIFEST: &str = "sar_analog/abstract.json";
const UNRESOLVED: &str = "RSCHEM_VIRTUAL_MACRO_UNRESOLVED";
const RTL: &str = r#"module sar(input clk, input vin, input start, output reg [1:0] code);
 wire cmp;
 reg msb;
 sar_analog u_adc(.vin(vin),.trial(code),.cmp(cmp));
 always @(posedge clk) begin
   msb <= start;
   if(start) code <= 2'b10;
   else if(msb) code <= {cmp,1'b1};
   else code <= {code[1],cmp};
 end
endmodule
"#;

fn binary() -> PathBuf {
    std::env::var_os("RUSTEDA_TEST_CLI")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::current_exe()
                .unwrap()
                .ancestors()
                .map(|dir| dir.join("rusteda"))
                .find(|p| p.is_file())
                .expect("build the rusteda CLI first or set RUSTEDA_TEST_CLI")
        })
}
fn cli(dir: &Path, args: &[&str], exit: i32) -> Value {
    let output = Command::new(binary())
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let value: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{args:?}: {}", String::from_utf8_lossy(&output.stderr)));
    if output.status.code() != Some(exit) {
        let failed = value["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|s| s["status"] == "failed");
        panic!(
            "{args:?}: {:?} {} {failed:?}",
            output.status, value["error"]
        );
    }
    value
}
fn read(root: &Path, path: &str) -> Value {
    serde_json::from_slice(&fs::read(root.join(path)).unwrap()).unwrap()
}
fn fixture(root: &Path, pdk: &str) {
    let (dbu, metal, v) = match pdk {
        "sky130A" => (1000, "met", 1.8),
        "gf180mcuD" => (2000, "Metal", 5.0),
        _ => (1000, "Metal", 1.2),
    };
    fs::write(root.join("sar.v"), RTL).unwrap();
    fs::write(
        root.join("sar.rschem"),
        json!({
            "schema":"rustschem.sheet.v2","name":"sar_analog","pdk":pdk,
            "ports":[{"name":"vin","direction":"input","use":"ANALOG","cap_ff":8.0},
                {"name":"trial","direction":"input","bus_width":2,"use":"SIGNAL"},
                {"name":"cmp","direction":"output","use":"SIGNAL"}],
            "instances":[{"refdes":"C1","symbol":"analog_basic:cap"}]
        })
        .to_string(),
    )
    .unwrap();
    // Supply digital limits so only the untimed analog boundary limits coverage.
    let sdc = format!(
        "{}set_max_transition 1.0 [current_design]\nset_max_capacitance 0.1 [current_design]\n",
        fixtures::CLOCKED_SDC
    );
    fs::write(root.join("design.sdc"), sdc).unwrap();
    fs::write(
        root.join("design.json"),
        json!({
            "schema":"rusteda.design.v1","design_name":"sar","rtl_files":["sar.v"],"pdk":pdk,
            "clock_port":"clk","clock_period_ns":100.0,"sdc":"design.sdc","threads":2,
            "macros":[{"abstract":MANIFEST}],
            "macro_place":{"enabled":true,"halo_um":8.0,"channel_um":10.0,"seed":7},
            "pdn":{"spec":"pdn.json","validate_ir":false}
        })
        .to_string(),
    )
    .unwrap();
    let m1 = format!("{metal}1");
    let m4 = format!("{metal}4");
    let m5 = format!("{metal}5");
    fs::write(root.join("pdn.json"),json!({
        "schema":"rustroad.pdn.v1",
        "domains":[{"name":"CORE","vdd_net":"VDD","vss_net":"VSS","nominal_voltage_v":v,"uniform_power_w":0.0001}],
        "row_rails":{"layer":m1,"width_dbu":if dbu==1000{400}else{560},"alternating":true,"connect_to":[m4]},
        "rings":[{"domain":"CORE","horizontal_layer":m5,"vertical_layer":m4,"width_dbu":2*dbu,"spacing_dbu":2*dbu,"offset_dbu":dbu,"connect_vias":true}],
        "straps":[{"domain":"CORE","layer":m4,"direction":"vertical","width_dbu":dbu,"pitch_dbu":12*dbu,"offset_dbu":2*dbu,"spacing_dbu":2*dbu,"connect_to":[m1,m5],"extend_to_ring":true,"drop_vias":true}],
        "macro_rings":[{"domain":"CORE","macro_pattern":"*","horizontal_layer":m5,"vertical_layer":m4,"width_dbu":2*dbu,"spacing_dbu":2*dbu,"halo_offset_dbu":dbu,"connect_pins":true,"connect_to":[m4,m5],"connect_vias":true}]
    }).to_string()).unwrap();
}

fn check_tracks(doc: &MacroAbstractDoc, placed: Option<&str>) {
    let (origin, flip) = if let Some(def) = placed {
        let line = def
            .lines()
            .find(|line| line.starts_with("- u_adc sar_analog "))
            .unwrap();
        let loc: Vec<_> = line.split_whitespace().collect();
        (
            [loc[6].parse::<i64>().unwrap(), loc[7].parse().unwrap()],
            loc[9] == "FS",
        )
    } else {
        ([0, 0], false)
    };
    for pin in &doc.interface.pins {
        assert_eq!(pin.locked, placed.is_some());
        let axis = usize::from(matches!(pin.edge.as_str(), "W" | "E"));
        let (pitch, offset) = match (doc.pdk.as_str(), pin.layer.as_str()) {
            ("sky130A", "met3") => (680, 340),
            ("sky130A", "met4") => (920, 460),
            ("ihp-sg13g2", "Metal3" | "Metal4") => ([480, 420][axis], 0),
            ("gf180mcuD", "Metal3") => (1120, 0),
            _ => panic!("unexpected pin layer {}", pin.layer),
        };
        let r = pin.rects_dbu[0];
        let grid = i64::from(doc.dbu_per_um) / 200;
        assert!(r.iter().all(|v| v % grid == 0));
        let local = r[axis].midpoint(r[axis + 2]);
        let global = origin[axis]
            + if flip && axis == 1 {
                doc.interface.size_dbu[1] - local
            } else {
                local
            };
        assert_eq!((global - offset).rem_euclid(pitch), 0, "{pin:?}");
    }
}

fn check_planning_sta(run: &Value) {
    assert_eq!(run["ok"], false);
    assert_eq!(run["error"]["code"], "DESIGN_FLOW_FAILED");
    let steps = run["steps"].as_array().unwrap();
    for step in steps.iter().filter(|s| s["step"] != "sta") {
        assert!(
            matches!(
                step["status"].as_str(),
                Some("completed" | "cached" | "skipped")
            ),
            "{step}"
        );
    }
    let sta = steps.iter().find(|s| s["step"] == "sta").unwrap();
    assert_eq!(sta["status"], "partial", "{sta}");
    let evidence = &sta["evidence"];
    assert_eq!(evidence["error"]["code"], "STA_PARTIAL");
    assert_eq!(evidence["metrics"]["scope"], "planning");
    for corner in ["tt", "ss", "ff"] {
        let report = &evidence["metrics"][corner];
        assert_eq!(report["verdict"], "partial", "{report}");
        let metrics = &report["metrics"];
        assert_eq!(metrics["drv_status"], "partial");
        assert!(metrics["drv_untimed_pins"].as_u64().unwrap() > 0);
        assert!(metrics["unevaluated_limit_checks"].as_u64().unwrap() > 0);
        for rule in ["max_capacitance", "max_fanout", "max_transition"] {
            assert_eq!(metrics["drv_unlimited"][rule], 0);
            assert_eq!(metrics[format!("{rule}_violating")], 0);
        }
        assert_eq!(metrics["violating_endpoints"], 0);
        assert_eq!(metrics["hold_violating_endpoints"], 0);
    }
}

fn gate(pdk: &str, size: &str) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fixture(root, pdk);
    let tier0 = cli(
        root,
        &[
            "abstract",
            "estimate",
            "--master",
            "sar_analog",
            "--out-dir",
            "sar_analog",
            "--schem",
            "sar.rschem",
            "--pdk",
            pdk,
            "--size-um",
            size,
        ],
        0,
    );
    assert_eq!(tier0["tier"], "Tier0Virtual");
    let doc: MacroAbstractDoc = serde_json::from_value(read(root, MANIFEST)).unwrap();
    assert!(doc.views.gds_real.is_none() && doc.views.gds_preview.is_some());
    assert_eq!(doc.derived_tier(), AbstractTier::Tier0Virtual);
    check_tracks(&doc, None);
    assert_eq!(doc.compute_interface_rev(), doc.revs.interface_rev);
    let view = |ext: &str| {
        fs::read_to_string(root.join(format!("sar_analog/views/sar_analog{ext}"))).unwrap()
    };
    let lib = view("_tt.lib");
    assert!(lib.contains("is_macro_cell : true") && !lib.contains("timing ("));
    assert!(view(".lef").contains("USE ANALOG"));
    assert!(view(".v").contains("input [1:0] trial"));
    assert!(view(".sdc").contains("unconstrained (analog boundary)"));
    let flow = |extra: &[&str], exit| {
        cli(
            root,
            &[
                &["flow", "run", "--config", "design.json", "--output", "out"][..],
                extra,
            ]
            .concat(),
            exit,
        )
    };
    let plan = flow(&["--to", "pdn"], 1);
    check_planning_sta(&plan);
    for id in [
        "synth",
        "floorplan",
        "macro_place",
        "place",
        "cts",
        "route",
        "pdn",
    ] {
        let step = plan["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["step"] == id)
            .unwrap();
        assert_eq!(step["status"], "completed", "{id}: {step}");
    }
    let def = "out/artifacts/close_antenna/routed.def";
    let routed = fs::read_to_string(root.join(def)).unwrap();
    let vin = routed
        .lines()
        .find(|l| l.starts_with("- vin ("))
        .expect("routed analog net");
    assert!(
        vin.contains("( u_adc vin )") && vin.contains("+ USE ANALOG"),
        "{vin}"
    );
    // An antenna diode is legal on this net. No digital driver or buffer is.
    for terminal in vin.split(" + USE").next().unwrap().split("( ").skip(1) {
        assert!(
            terminal.starts_with("PIN vin )")
                || terminal.starts_with("u_adc vin )")
                || terminal.starts_with("rr_antenna_diode_"),
            "{vin}"
        );
    }
    assert_eq!(read(root, "out/artifacts/pdn/report.json")["ok"], true);
    let before = fs::read(root.join("sar_analog/views/sar_analog_preview.gds")).unwrap();
    let receipt = read(root, "out/steps/macro_place.receipt.json");
    let args = receipt["processes"][0]["arguments"].as_array().unwrap();
    let arg = |flag: &str| {
        args[args.iter().position(|v| v == flag).unwrap() + 1]
            .as_str()
            .unwrap()
    };
    let negotiated = cli(
        root,
        &[
            "abstract",
            "negotiate",
            "--abstract",
            MANIFEST,
            "--def",
            def,
            "--lef",
            arg("--tech-lef"),
            "--lef",
            arg("--cell-lef"),
        ],
        0,
    );
    assert_eq!(negotiated["pin_plan"]["connected_pins"], 4);
    let locked: MacroAbstractDoc = serde_json::from_value(read(root, MANIFEST)).unwrap();
    check_tracks(&locked, Some(&routed));
    let report = &negotiated["pin_plan"];
    assert!(
        report["hpwl_after_dbu"].as_i64().unwrap() < report["hpwl_before_dbu"].as_i64().unwrap()
    );
    assert_eq!(locked.derived_tier(), AbstractTier::Tier1Contract);
    assert_ne!(locked.revs.interface_rev, doc.revs.interface_rev);
    assert_eq!(locked.revs.body_rev, doc.revs.body_rev);
    assert_ne!(
        before,
        fs::read(root.join("sar_analog/views/sar_analog_preview.gds")).unwrap()
    );
    let status = cli(root, &["abstract", "status", MANIFEST], 0);
    assert_eq!(status["tier"], "Tier1Contract");
    assert_eq!(
        status["untimed_pins"]["vin"],
        "unconstrained (analog boundary)"
    );
    assert_eq!(status["signoff_eligible"], false);
    assert_eq!(status["verified_views"].as_array().unwrap().len(), 4);
    for step in ["export-gds", "drc_main", "lvs", "pex"] {
        assert_eq!(flow(&["--only", step], 2)["error"]["code"], UNRESOLVED);
    }
    let preview = flow(&["--provisional", "--to", "export_gds"], 1);
    check_planning_sta(&preview);
    assert_eq!(
        preview["provisional_virtual_macros"]["sar_analog"],
        "Tier1Contract"
    );
    assert!(
        root.join("out/artifacts/export_gds/provisional.gds")
            .is_file()
    );
    assert!(!root.join("out/artifacts/export_gds/design.gds").exists());
    let receipt = read(root, "out/steps/export_gds.receipt.json");
    assert_eq!(
        receipt["evidence"]["metrics"]["provisional_virtual_macros"],
        preview["provisional_virtual_macros"]
    );
    eprintln!(
        "{pdk}: planning {}s, preview {}s, {}",
        plan["elapsed_seconds"], preview["elapsed_seconds"], negotiated["pin_plan"]
    );
    fs::write(root.join("sar_analog/views/sar_analog.lef"), "corrupt").unwrap();
    let bad = cli(root, &["abstract", "status", MANIFEST], 2);
    assert!(
        bad["integrity_errors"][0]
            .as_str()
            .unwrap()
            .contains("SHA-256")
    );
}

#[test]
#[ignore = "requires native engines and all three PDK installations"]
fn sar_virtual_planning_gate() {
    for (pdk, size) in [
        ("ihp-sg13g2", "32x32"),
        ("sky130A", "40x40"),
        ("gf180mcuD", "32x32"),
    ] {
        gate(pdk, size);
    }
}
