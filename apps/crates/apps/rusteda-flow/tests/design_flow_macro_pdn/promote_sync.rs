// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{build_mock_native_tool, config, create_mock_ihp_pdk, write};
use rusteda_ams_contract::SyncLockDoc;
use rusteda_flow::design_flow::{run_abstract_value, run_sync_value};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{ffi::OsString, fs, path::Path};

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

fn sha(path: &Path) -> String {
    format!("{:x}", Sha256::digest(fs::read(path).unwrap()))
}

#[test]
fn phase7_promote_tier0_to_tier3_and_sync_zero_config_edits_zero_pnr_reruns() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // 1. Setup design with a Tier 0 virtual analog macro via `rusteda abstract estimate`.
    let spec_path = write(
        root,
        "sar_cmp.spec.json",
        json!({
            "elec_rev": "sha256:elec_rev_v1",
            "size_um": [24.0, 20.0],
            "pins": [
                {"name": "vinp", "direction": "input", "use": "ANALOG", "cap_ff": 4.0},
                {"name": "vinn", "direction": "input", "use": "ANALOG", "cap_ff": 4.0},
                {"name": "clk", "direction": "input", "use": "SIGNAL", "cap_ff": 2.0},
                {"name": "dout", "direction": "output", "use": "SIGNAL", "cap_ff": 2.0}
            ]
        })
        .to_string(),
    );
    let abs_dir = root.join("abstracts/SRAM_MACRO");
    let manifest = abs_dir.join("abstract.json");
    let est = run_abstract_value(os(&[
        "rusteda abstract",
        "estimate",
        "--master",
        "SRAM_MACRO",
        "--pdk",
        "ihp-sg13g2",
        "--spec",
        spec_path.to_str().unwrap(),
        "--out-dir",
        abs_dir.to_str().unwrap(),
    ]))
    .unwrap();
    assert_eq!(est["tier"], "Tier0Virtual", "{est}");
    assert_eq!(est["signoff_eligible"], false);

    // 2. Wire `design.json` referencing ONLY `abstract.json` (never edited again!).
    let tool = build_mock_native_tool(root);
    let mut cfg = config("demo", "ihp");
    cfg["tools"] = json!({
        "rustsys": tool, "rustroad": tool, "ruststa": tool, "rustrcx": tool,
        "rustlayout": tool, "rustdrc": tool, "rustlvs": tool, "rusteda": tool
    });
    cfg["pdk_root"] = json!(create_mock_ihp_pdk(root));
    write(
        root,
        "demo.v",
        "module demo(input clk, input a, output q); assign q = a; endmodule\n",
    );
    write(root, "pdn.json", "{}");
    cfg["macro_place"] = json!({"enabled": true, "halo_um": 8.0, "channel_um": 12.0, "seed": 7});
    cfg["pdn"] = json!({"spec": "pdn.json"});
    cfg["macros"] = json!([{"abstract": "abstracts/SRAM_MACRO/abstract.json"}]);
    let design_path = write(root, "design.json", cfg.to_string());
    let design_sha_initial = sha(&design_path);
    let flow_out = root.join("flow-out");
    let ledger = root.join(".rusteda/sync-lock.json");

    // 3. Initial sync with Tier 0 virtual macro: non-provisional signoff is blocked,
    //    provisional planning succeeds and writes `.rusteda/sync-lock.json`.
    let blocked = run_sync_value(os(&[
        "rusteda sync",
        "--target",
        "road",
        "--design",
        design_path.to_str().unwrap(),
        "--output",
        flow_out.to_str().unwrap(),
        "--ledger",
        ledger.to_str().unwrap(),
        "--apply",
    ]))
    .unwrap();
    assert_eq!(
        blocked["ok"], false,
        "Tier 0 must block non-provisional signoff"
    );
    assert_eq!(
        blocked["road"]["flow"]["error"]["code"],
        "RSCHEM_VIRTUAL_MACRO_UNRESOLVED"
    );
    assert!(blocked["pnr_steps_executed"].as_u64().unwrap() >= 5);

    let prov = run_sync_value(os(&[
        "rusteda sync",
        "--target",
        "road",
        "--design",
        design_path.to_str().unwrap(),
        "--output",
        flow_out.to_str().unwrap(),
        "--ledger",
        ledger.to_str().unwrap(),
        "--provisional",
        "--apply",
    ]))
    .unwrap();
    assert_eq!(prov["ok"], true, "{prov}");
    assert_eq!(prov["design_json_edits"], 0);
    assert_eq!(prov["pnr_steps_executed"], 0);
    assert!(prov["pnr_steps_cached"].as_u64().unwrap() >= 5);
    assert_eq!(sha(&design_path), design_sha_initial);
    let lock1 = SyncLockDoc::load(&ledger).unwrap();
    assert_eq!(lock1.sync_rev, 1);
    assert_eq!(
        lock1.blocks["SRAM_MACRO"]
            .abstract_ref
            .as_ref()
            .unwrap()
            .tier,
        0
    );

    // 4. Promote to Tier 2 Draft (real GDS + CDL + DRC clean, but PEX absent) -> STILL blocks signoff!
    let gds_v1 = write(root, "SRAM_MACRO_v1.gds", "REAL-GDS-V1");
    let cdl_v1 = write(
        root,
        "SRAM_MACRO.cdl",
        ".SUBCKT SRAM_MACRO vinp vinn clk dout VDD VSS\n.ENDS\n",
    );
    let p2 = run_abstract_value(os(&[
        "rusteda abstract",
        "promote",
        manifest.to_str().unwrap(),
        "--gds",
        gds_v1.to_str().unwrap(),
        "--cdl",
        cdl_v1.to_str().unwrap(),
        "--drc-status",
        "clean",
        "--lvs-status",
        "pass",
    ]))
    .unwrap();
    assert_eq!(p2["tier"], "Tier2Draft", "{p2}");
    assert_eq!(p2["signoff_eligible"], false);
    assert_eq!(p2["promotion"]["interface_unchanged"], true);
    assert_eq!(p2["promotion"]["body_changed"], true);

    // 5. Promote to Tier 3 Signoff with conforming LEF + real PEX SPICE/SPEF!
    let lef_conforming = abs_dir.join("views/SRAM_MACRO.lef");
    let pex_v1 = write(
        root,
        "SRAM_MACRO_pex.sp",
        ".SUBCKT SRAM_MACRO vinp vinn clk dout VDD VSS\nC1 dout VSS 5f\n.ENDS\n",
    );
    let spef_v1 = write(
        root,
        "SRAM_MACRO.spef",
        "*SPEF \"IEEE 1481-1998\"\n*DESIGN \"SRAM_MACRO\"\n",
    );
    let p3 = run_abstract_value(os(&[
        "rusteda abstract",
        "promote",
        manifest.to_str().unwrap(),
        "--gds",
        gds_v1.to_str().unwrap(),
        "--cdl",
        cdl_v1.to_str().unwrap(),
        "--lef",
        lef_conforming.to_str().unwrap(),
        "--pex-spice",
        pex_v1.to_str().unwrap(),
        "--spef",
        spef_v1.to_str().unwrap(),
        "--drc-status",
        "clean",
        "--lvs-status",
        "pass",
        "--pex-status",
        "verified",
    ]))
    .unwrap();
    assert_eq!(p3["tier"], "Tier3Signoff", "{p3}");
    assert_eq!(p3["signoff_eligible"], true);
    assert_eq!(p3["promotion"]["interface_unchanged"], true);
    assert_eq!(p3["promotion"]["contract"]["conforming"], true);
    assert_eq!(p3["promotion"]["extracted_view_ready"], true);

    // 6. Dry-run sync classifies Case C as body-only swap (0 expected P&R re-runs) and Case B extracted unlock!
    let plan = run_sync_value(os(&[
        "rusteda sync",
        "--target",
        "road",
        "--design",
        design_path.to_str().unwrap(),
        "--output",
        flow_out.to_str().unwrap(),
        "--ledger",
        ledger.to_str().unwrap(),
        "--dry-run",
    ]))
    .unwrap();
    assert_eq!(plan["blocks"]["SRAM_MACRO"]["interface_to_pnr"], "in_sync");
    assert_eq!(plan["blocks"]["SRAM_MACRO"]["body_to_pnr"], "absent");
    let actions = plan["actions"].as_array().unwrap();
    assert!(
        actions
            .iter()
            .any(|a| a["case"] == "B_layout_to_schem" && a["action"] == "unlock_extracted_view"),
        "{actions:?}"
    );

    // 7. Apply Tier 3 sync -> 0 edits to design.json, 0 P&R re-runs, signoff GDS/DRC/LVS complete!
    let sync3 = run_sync_value(os(&[
        "rusteda sync",
        "--target",
        "road",
        "--design",
        design_path.to_str().unwrap(),
        "--output",
        flow_out.to_str().unwrap(),
        "--ledger",
        ledger.to_str().unwrap(),
        "--apply",
    ]))
    .unwrap();
    assert_eq!(sync3["ok"], true, "{sync3}");
    assert_eq!(sync3["design_json_edits"], 0);
    assert_eq!(sha(&design_path), design_sha_initial);
    assert_eq!(
        sync3["pnr_steps_executed"], 0,
        "0 P&R re-runs on body-only Tier 3 swap"
    );
    assert!(sync3["pnr_steps_cached"].as_u64().unwrap() >= 5);
    assert!(sync3["body_steps_executed"].as_u64().unwrap() >= 4);

    // 8. Second conforming body-only layout update -> plan classifies C_body_only_swap & STILL 0 P&R re-runs!
    let gds_v2 = write(root, "SRAM_MACRO_v2.gds", "REAL-GDS-V2-CONFORMING-BODY");
    let p4 = run_abstract_value(os(&[
        "rusteda abstract",
        "promote",
        manifest.to_str().unwrap(),
        "--gds",
        gds_v2.to_str().unwrap(),
        "--drc-status",
        "clean",
        "--lvs-status",
        "pass",
        "--pex-status",
        "verified",
    ]))
    .unwrap();
    assert_eq!(p4["tier"], "Tier3Signoff");
    assert_eq!(p4["promotion"]["interface_unchanged"], true);
    assert_eq!(p4["promotion"]["body_changed"], true);

    let plan_body_swap = run_sync_value(os(&[
        "rusteda sync",
        "--target",
        "road",
        "--design",
        design_path.to_str().unwrap(),
        "--output",
        flow_out.to_str().unwrap(),
        "--ledger",
        ledger.to_str().unwrap(),
        "--dry-run",
    ]))
    .unwrap();
    assert_eq!(
        plan_body_swap["blocks"]["SRAM_MACRO"]["interface_to_pnr"],
        "in_sync"
    );
    assert_eq!(
        plan_body_swap["blocks"]["SRAM_MACRO"]["body_to_pnr"],
        "behind"
    );
    assert!(
        plan_body_swap["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["case"] == "C_body_only_swap" && a["expected_pnr_reruns"] == 0),
        "{plan_body_swap}"
    );

    let sync4 = run_sync_value(os(&[
        "rusteda sync",
        "--target",
        "road",
        "--design",
        design_path.to_str().unwrap(),
        "--output",
        flow_out.to_str().unwrap(),
        "--ledger",
        ledger.to_str().unwrap(),
        "--apply",
    ]))
    .unwrap();
    assert_eq!(sync4["ok"], true, "{sync4}");
    assert_eq!(sync4["design_json_edits"], 0);
    assert_eq!(sync4["pnr_steps_executed"], 0);
    assert!(sync4["body_steps_executed"].as_u64().unwrap() >= 4);

    // 9. Case A (`Schem -> Layout`) detection when schematic elec_rev advances.
    let schem_v2 = write(
        root,
        "SRAM_MACRO.rschem",
        json!({"schema": "rustschem.sheet.v1", "name": "SRAM_MACRO", "elec_rev": "sha256:elec_rev_v2"})
            .to_string(),
    );
    let case_a = run_sync_value(os(&[
        "rusteda sync",
        "--block",
        "SRAM_MACRO",
        "--schem",
        schem_v2.to_str().unwrap(),
        "--abstract",
        manifest.to_str().unwrap(),
        "--ledger",
        ledger.to_str().unwrap(),
        "--dry-run",
    ]))
    .unwrap();
    assert_eq!(case_a["blocks"]["SRAM_MACRO"]["schem_to_layout"], "behind");
    assert!(
        case_a["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["case"] == "A_schem_to_layout"),
        "{case_a}"
    );

    // 10. Deviating LEF is flagged as `deviation` and revokes Tier 3 signoff eligibility!
    let bad_lef = write(
        root,
        "bad.lef",
        "VERSION 5.8 ;\nMACRO SRAM_MACRO\n  CLASS BLOCK ;\n  SIZE 40 BY 40 ;\n  PIN vinp DIRECTION INPUT ; END vinp\nEND SRAM_MACRO\nEND LIBRARY\n",
    );
    let dev: Value = run_abstract_value(os(&[
        "rusteda abstract",
        "promote",
        manifest.to_str().unwrap(),
        "--lef",
        bad_lef.to_str().unwrap(),
        "--drc-status",
        "clean",
        "--lvs-status",
        "pass",
        "--pex-status",
        "verified",
    ]))
    .unwrap();
    assert_eq!(dev["promotion"]["contract"]["conforming"], false);
    assert_eq!(dev["tier"], "Tier2Draft");
    assert_eq!(dev["signoff_eligible"], false);
}
