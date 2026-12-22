// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

#![deny(unsafe_code)]

use rusteda_flow::{
    design::{Design, VerifyMode},
    design_flow,
};
use serde_json::{Value, json};
use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn stage<'a>(receipt: &'a Value, name: &str) -> &'a Value {
    receipt["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["step"] == name)
        .unwrap_or_else(|| panic!("missing step {name}: {receipt}"))
}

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
        "pdk":pdk,"clock_port":"clk","clock_period_ns":100.0,"threads":2,"macros":[],"lint":true,"lec":true
    })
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
        "lint", "lec", "synth", "gds-layer-map", "rc-profile", "bundle-cell-gds", "macro-place", "pdn",
        "import-pdk", "place", "clock-tree", "route", "close-antenna", "export-def",
        "export-verilog", "export-gds", "info", "extract", "init", "import", "run",
        "report", "power", "ir-drop", "verify-workspace", "check-density", "check", "compare",
    ];
    let sub = args.iter().find(|a| known.contains(&a.as_str())).map(String::as_str).unwrap_or("");
    let ws = flag(&args, "--workspace").or_else(|| flag(&args, "-w")).map(PathBuf::from);
    match sub {
        "lint" => println!("{{\"schema\":\"rusteda.v1\",\"ok\":true,\"summary\":{{\"errors\":0,\"warnings\":0}},\"diagnostics\":[]}}"),
        "lec" => println!("{{\"schema\":\"rusteda.v1\",\"ok\":true,\"status\":\"equivalent\",\"proof_outputs\":1,\"matched_state_bits\":0}}"),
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
            if let Some(def_out) = flag(&args, "--out-def") {
                fs::write(def_out, "VERSION 5.8 ;\nDESIGN demo ;\nUNITS DISTANCE MICRONS 1000 ;\nCOMPONENTS 1 ;\n- u0 sg13g2_buf_1 + PLACED ( 10000 10000 ) N ;\nEND COMPONENTS\nPINS 1 ;\n- q + NET q + FIXED ( 20000 10000 ) N ;\nEND PINS\nNETS 1 ;\n- q ( u0 X ) ( PIN q ) + ROUTED Metal1 ( 10000 10000 ) ( 20000 * ) ;\nEND NETS\nEND DESIGN\n").unwrap();
            }
            if let Some(v_out) = flag(&args, "--out-verilog") {
                fs::write(v_out, "module demo(input clk, input a, output q); sg13g2_buf_1 u0 (.A(a), .X(q)); endmodule\n").unwrap();
            }
            println!("{{}}");
        }
        "close-antenna" => {
            fs::write(ws.unwrap().join("HEAD"), "rev5\n").unwrap();
            if let Some(def_out) = flag(&args, "--out-def") {
                fs::write(def_out, "VERSION 5.8 ;\nDESIGN demo ;\nUNITS DISTANCE MICRONS 1000 ;\nCOMPONENTS 1 ;\n- u0 sg13g2_buf_1 + PLACED ( 10000 10000 ) N ;\nEND COMPONENTS\nPINS 1 ;\n- q + NET q + FIXED ( 20000 10000 ) N ;\nEND PINS\nNETS 1 ;\n- q ( u0 X ) ( PIN q ) + ROUTED Metal1 ( 10000 10000 ) ( 20000 * ) ;\nEND NETS\nEND DESIGN\n").unwrap();
            }
            if let Some(v_out) = flag(&args, "--out-verilog") {
                fs::write(v_out, "module demo(input clk, input a, output q); sg13g2_buf_1 u0 (.A(a), .X(q)); endmodule\n").unwrap();
            }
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
            let drv = if corner == "ss" && env::current_exe().unwrap().with_file_name("partial-drv").exists() {
                "partial"
            } else {
                "met"
            };
            println!("{{\"schema\":\"rusteda.v1\",\"ok\":true,\"scope\":{{\"corner\":\"{corner}\",\"wire_model\":\"spef_rc\"}},\"metrics\":{{\"wns_ns\":0.0,\"whs_ns\":0.0,\"violating_endpoints\":0,\"hold_violating_endpoints\":0,\"worst_setup_slack_ns\":5.0,\"worst_hold_slack_ns\":0.5,\"max_transition_violating\":0,\"max_capacitance_violating\":0,\"max_fanout_violating\":0,\"drv_status\":\"{drv}\",\"max_transition_status\":\"{drv}\",\"max_capacitance_status\":\"met\",\"max_fanout_status\":\"met\"}}}}");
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
            let report = |suite: &str| format!("{{\"schema\":\"rusteda.v1\",\"ok\":true,\"status\":\"clean\",\"pdk\":\"ihp-sg13g2\",\"suite\":\"{suite}\",\"deck\":\"IHP\",\"top\":\"demo\",\"rules_evaluated\":10,\"total_violations\":0,\"rule_counts\":{{}},\"violations\":[],\"diagnostic\":null}}");
            if suite == "all" {
                assert_eq!(&args[..3], ["--device", "cpu", "check"]);
                for pair in args.windows(2) {
                    if matches!(pair[0].as_str(), "--suite-out" | "--suite-rdb" | "--suite-overlay") {
                        let (name, path) = pair[1].split_once('=').unwrap();
                        let content = match pair[0].as_str() {
                            "--suite-out" => report(name),
                            "--suite-rdb" => "<report-database/>".into(),
                            _ => "{}".into(),
                        };
                        fs::write(path, content).unwrap();
                    }
                }
                println!("fused cpu");
            } else {
                println!("{}", report(&suite));
            }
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

    // A real executable name enables the runner's fused suite path.
    let drc = root.join(if cfg!(windows) {
        "rustdrc.exe"
    } else {
        "rustdrc"
    });
    fs::copy(&tool, &drc).unwrap();
    let tools_cfg = json!({
        "rustsys": tool,
        "rustroad": tool,
        "ruststa": tool,
        "rustrcx": tool,
        "rustlayout": tool,
        "rustdrc": drc,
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
        device: Some(rusteda_compute::device::DeviceChoice::Cpu),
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

    let drc_receipt = read(out_pass.join("steps/drc_main.receipt.json"));
    let stdout = drc_receipt["processes"][0]["stdout"].as_str().unwrap();
    assert_eq!(fs::read_to_string(stdout).unwrap().trim(), "fused cpu");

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

    assert_eq!(mfg["metrics"]["total"], 18);
    assert_eq!(mfg["metrics"]["passed"], 18);
    assert!(mfg_md.contains("tt drv_status=met"));
    // A fatal fused exit may never be treated as a clean sibling.
    let path = out_pass.join("steps/drc_main.receipt.json");
    let mut invalid = drc_receipt.clone();
    invalid["processes"][0]["exit_code"] = json!(2);
    fs::write(&path, invalid.to_string()).unwrap();
    let invalid_report =
        design_flow::report_manufacturability(&out_pass, None, VerifyMode::Native).unwrap();
    assert!(!invalid_report.ok);
    assert_eq!(
        invalid_report.details["checks"]["drc_main"]["error"]["code"],
        "DESIGN_STEP_RECEIPT"
    );
    fs::write(&path, serde_json::to_vec_pretty(&drc_receipt).unwrap()).unwrap();
    assert_eq!(design_flow::run(&cfg_path, &opts).unwrap()["ok"], true);
    // Reusing the directory must not resurrect omitted checks, including on a warm run.
    let mut skipped_opts = opts.clone();
    skipped_opts.skip.push("lec".into());
    let skipped = design_flow::run(&cfg_path, &skipped_opts).unwrap();
    assert_eq!(skipped["ok"], false);
    assert_eq!(skipped["manufacturability"]["metrics"]["skipped"], 1);
    let mut narrow = cfg.clone();
    narrow["lec"] = json!(false);
    let no_lec = write(root, "no-lec.json", narrow.to_string());
    for warm in [false, true] {
        let run = design_flow::run(&no_lec, &opts).unwrap();
        let metrics = &run["manufacturability"]["metrics"];
        assert_eq!(run["ok"], false);
        assert_eq!(metrics["total"], 18);
        assert_eq!(metrics["passed"], 16);
        assert_eq!(metrics["skipped_checks"], json!(["lec", "lec_routed"]));
        assert_eq!(stage(&run, "report_manufacturability")["cache_hit"], warm);
    }
    let aggregate = out_pass.join("steps/report_manufacturability.receipt.json");
    let mut tampered = read(&aggregate);
    tampered["evidence"]["verdict"] = json!("passed");
    tampered["evidence"]["error"] = Value::Null;
    tampered["status"] = json!("completed");
    fs::write(&aggregate, tampered.to_string()).unwrap();
    let corrected = design_flow::run(&no_lec, &opts).unwrap();
    assert_eq!(corrected["ok"], false);
    assert_eq!(
        stage(&corrected, "report_manufacturability")["cache_hit"],
        false
    );
    narrow["lint"] = json!(false);
    let narrow_path = write(root, "narrow.json", narrow.to_string());
    for _ in 0..2 {
        let run = design_flow::run(&narrow_path, &opts).unwrap();
        assert_eq!(run["ok"], false);
        assert_eq!(run["manufacturability"]["verdict"], "partial");
        assert_eq!(run["manufacturability"]["metrics"]["skipped"], 3);
        let standalone =
            design_flow::report_manufacturability(&out_pass, None, VerifyMode::Native).unwrap();
        assert!(!standalone.ok);
        for id in ["lint", "lec", "lec_routed"] {
            assert_eq!(standalone.details["checks"][id]["verdict"], "skipped");
        }
    }
    let mut partial_opts = opts.clone();
    let partial_dir = root.join("out-partial");
    partial_opts.output = Some(partial_dir.clone());
    let marker = write(root, "partial-drv", "");
    for _ in 0..2 {
        let run = design_flow::run(&cfg_path, &partial_opts).unwrap();
        assert_eq!(run["ok"], false);
        assert_eq!(run["manufacturability"]["verdict"], "partial");
        assert_eq!(run["manufacturability"]["metrics"]["partial"], 1);
        assert_eq!(stage(&run, "sta")["evidence"]["verdict"], "partial");
        let markdown = fs::read_to_string(partial_dir.join("manufacturability.md")).unwrap();
        assert!(markdown.contains("ss drv_status=partial"));
    }
    fs::remove_file(marker).unwrap();
    assert_eq!(design_flow::run(&cfg_path, &opts).unwrap()["ok"], true);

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

#[path = "design_flow_macro_pdn/abstracts.rs"]
mod abstracts;

#[path = "design_flow_macro_pdn/promote_sync.rs"]
mod promote_sync;
