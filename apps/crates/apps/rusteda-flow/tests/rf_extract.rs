// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Integration tests for `rusteda_flow::rf_extract` using lightweight mock tool binaries.
//! Verifies cold vs warm EM cache hits, zero-double-counting receipt checks, pin-bijection
//! rejection, and stitched frequency/time-domain netlist emission without external engines.
#![forbid(unsafe_code)]

use rusteda_flow::rf_extract::{RfExtractOptions, RfToolOverrides, run_rf_extract};
use serde_json::json;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

fn write_exec(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, body).expect("write mock script");
    let mut perms = fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).unwrap();
    path
}

fn make_partition(mode: &str) -> serde_json::Value {
    json!({
        "schema": "rusteda.rf-partition.v1",
        "pdk": "ihp-sg13g2",
        "pdk_snapshot_sha256": "sha256:0000000000000000",
        "top_cell": "PA_TOP",
        "mode": mode,
        "em_regions": [
            {
                "id": "ld",
                "cell_name": "L_D",
                "instance_names": ["XLD"],
                "geometry": {"kind": "cell_bounds"},
                "cut_in_rcx": true,
                "tier": "peec",
                "f_start_ghz": 0.1,
                "f_stop_ghz": 60.0,
                "points": 60,
                "afs": true,
                "include_dc": true,
                "fill_policy": "exclude",
                "cdl_master": "em_L_d",
                "ports": [
                    {
                        "name": "P1", "region_id": "ld", "kind": "edge", "z0_ohm": [50.0, 0.0],
                        "positive": {"layer": "TopMetal2", "edge_dbu": [0, 0, 8000, 0], "dir_deg": 270.0, "net": "vdd"},
                        "reference_net": "vss", "schematic_pin": "P1"
                    },
                    {
                        "name": "P2", "region_id": "ld", "kind": "edge", "z0_ohm": [50.0, 0.0],
                        "positive": {"layer": "TopMetal2", "edge_dbu": [16000, 0, 24000, 0], "dir_deg": 270.0, "net": "nd"},
                        "reference_net": "vss", "schematic_pin": "P2"
                    }
                ]
            }
        ],
        "rcx_cut_cells": ["L_D"],
        "fill_exclusion_layers": ["134/23", "126/23"]
    })
}

fn setup_mocks(bin: &Path, rcx_stub_line: &str, lvs_exit: i32) -> RfToolOverrides {
    let rustlayout = write_exec(
        bin,
        "mock-rustlayout",
        "#!/bin/sh\nset -eu\nout=\"\"\nwhile [ $# -gt 0 ]; do\n  case \"$1\" in --out) out=\"$2\"; shift 2 ;; *) shift ;; esac\ndone\nprintf 'MOCK_GDS_BYTES' > \"$out\"\n",
    );
    let rustschem = write_exec(
        bin,
        "mock-rustschem",
        &format!(
            "#!/bin/sh\nset -eu\ncmd=\"$1\"; shift\nif [ \"$cmd\" = \"netlist\" ]; then\n  out=\"\"\n  while [ $# -gt 0 ]; do case \"$1\" in --out) out=\"$2\"; shift 2 ;; *) shift ;; esac; done\n  printf '* mock cdl\\n.SUBCKT PA_TOP vdd vss\\nXLD vdd nd em_L_d\\n.ENDS PA_TOP\\n' > \"$out\"\n  exit 0\nfi\nif [ \"$cmd\" = \"lvs\" ]; then\n  exit {lvs_exit}\nfi\nexit 2\n"
        ),
    );
    let count_file = bin.join("ems_calls.txt");
    let rustems = write_exec(
        bin,
        "mock-rustems",
        &format!(
            "#!/bin/sh\nset -eu\nif [ \"$1\" = --version ]; then echo 'rustems 0.1.0'; exit 0; fi\necho call >> \"{}\"\nout=\"\"; sp=\"\"; ov=\"\"\nwhile [ $# -gt 0 ]; do\n  case \"$1\" in\n    --out) out=\"$2\"; shift 2 ;;\n    --out-spice) sp=\"$2\"; shift 2 ;;\n    --out-overlay) ov=\"$2\"; shift 2 ;;\n    *) shift ;;\n  esac\ndone\nprintf '! mock s2p\\n# GHZ S RI R 50\\n1 0 0 1 0 1 0 0 0\\n' > \"$out\"\nprintf '* mock vf\\n.subckt L_D_vf p1 p2 gnd\\nR1 p1 p2 1\\n.ends L_D_vf\\n' > \"$sp\"\nprintf '{{\"schema\":\"rustlayout.overlay.v1\"}}' > \"$ov\"\nprintf '{{\"ok\":true,\"status\":\"pass\"}}'\n",
            count_file.display()
        ),
    );
    let rustrcx = write_exec(
        bin,
        "mock-rustrcx",
        &format!(
            "#!/bin/sh\nset -eu\nsp=\"\"\nwhile [ $# -gt 0 ]; do\n  case \"$1\" in --out-spice) sp=\"$2\"; shift 2 ;; *) shift ;; esac\ndone\nprintf '* mock pex\\n.subckt PA_TOP vdd vss\\n{rcx_stub_line}\\n.ends PA_TOP\\n' > \"$sp\"\nprintf '{{\"status\":\"ok\",\"cut_report\":{{\"overlapping_shapes\":0,\"excluded_shapes\":19,\"cut_cells\":[\"L_D\"]}}}}'\n"
        ),
    );
    RfToolOverrides {
        rustschem: Some(rustschem),
        rustlayout: Some(rustlayout),
        rustems: Some(rustems),
        rustrcx: Some(rustrcx),
        rustlvs: None,
    }
}

#[test]
fn rf_extract_cold_then_warm_cache_and_stitched_netlists() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let schem = tmp.path().join("pa.rschem");
    let layout = tmp.path().join("pa.rlayout");
    let part = tmp.path().join("part.json");
    let cache = tmp.path().join("cache");
    let out1 = tmp.path().join("out1");
    let out2 = tmp.path().join("out2");
    fs::write(&schem, "{}").unwrap();
    fs::write(&layout, "{}").unwrap();
    fs::write(
        &part,
        serde_json::to_string_pretty(&make_partition("per_block")).unwrap(),
    )
    .unwrap();

    let tools = setup_mocks(&bin, "XL_D_1 vdd nd L_D", 0);
    let opts1 = RfExtractOptions {
        schematic: schem.clone(),
        layout: layout.clone(),
        partition: part.clone(),
        output: out1.clone(),
        cache_dir: Some(cache.clone()),
        dbu_per_micron: 1000,
        include_dummy_fill: false,
        skip_lvs: false,
        device: Some("cpu".into()),
        threads: Some(1),
        dry_run: false,
        tools: tools.clone(),
    };
    let res1 = run_rf_extract(&opts1).expect("cold run");
    assert_eq!(res1["ok"], true, "{res1}");
    assert_eq!(res1["partition"]["extract_receipt"]["em_cache_misses"], 1);
    assert_eq!(res1["partition"]["extract_receipt"]["em_cache_hits"], 0);
    assert_eq!(res1["partition"]["extract_receipt"]["lvs_clean"], true);
    assert_eq!(
        res1["partition"]["double_count_receipt"]["overlapping_shapes"],
        0
    );
    assert_eq!(
        res1["partition"]["double_count_receipt"]["pin_bijection_ok"],
        true
    );

    let freq = fs::read_to_string(out1.join("rf_extracted_freq.sp")).unwrap();
    let tran = fs::read_to_string(out1.join("rf_extracted_tran.sp")).unwrap();
    assert!(freq.contains("Yld P1 P2 vss file="), "{freq}");
    assert!(tran.contains("Xld P1 P2 vss L_D_vf"), "{tran}");

    // Second run into fresh output dir must be 100% cache hit without re-invoking rustems.
    let opts2 = RfExtractOptions {
        output: out2,
        ..opts1
    };
    let res2 = run_rf_extract(&opts2).expect("warm run");
    assert_eq!(res2["ok"], true, "{res2}");
    assert_eq!(res2["partition"]["extract_receipt"]["em_cache_misses"], 0);
    assert_eq!(res2["partition"]["extract_receipt"]["em_cache_hits"], 1);
    let calls = fs::read_to_string(bin.join("ems_calls.txt")).unwrap();
    assert_eq!(calls.lines().count(), 1, "rustems must only run once");

    let entry = cache.join(res2["artifacts"][0]["cache_key"].as_str().unwrap());
    for (name, broken) in [
        // Same length and valid Touchstone syntax, different contents.
        (
            "model.s2p",
            "! mock s2p\n# GHZ S RI R 50\n1 0 0 0 0 1 0 0 0\n",
        ),
        ("model.s2p", ""),
        ("macro.sp", ".subckt truncated"),
        ("overlay.json", "{}"),
        ("manifest.json", "bad"),
    ] {
        fs::write(entry.join(name), broken).unwrap();
        let recovered = run_rf_extract(&opts2).unwrap();
        assert_eq!(recovered["artifacts"][0]["cache_hit"], false, "{name}");
        assert_ne!(fs::read_to_string(entry.join(name)).unwrap(), broken);
        assert!(!entry.join(".pending").exists());
    }
    let solver = tools.rustems.as_ref().unwrap();
    let contents = fs::read_to_string(solver).unwrap();
    fs::write(solver, format!("{contents}\n# rebuilt\n")).unwrap();
    let rebuilt = run_rf_extract(&opts2).unwrap();
    assert_eq!(rebuilt["artifacts"][0]["cache_hit"], false);
    assert_ne!(
        rebuilt["artifacts"][0]["cache_key"],
        res2["artifacts"][0]["cache_key"]
    );

    let skipped = run_rf_extract(&RfExtractOptions {
        skip_lvs: true,
        ..opts2.clone()
    })
    .unwrap();
    assert_eq!(skipped["status"], "unchecked");
    assert_eq!(skipped["lvs_status"], "skipped");
    assert_eq!(skipped["partition"]["extract_receipt"]["lvs_clean"], false);

    let rcx = tools.rustrcx.as_ref().unwrap();
    let original = fs::read_to_string(rcx).unwrap();
    for failure in ["exit 2", "echo invalid; exit 0", "exit 0"] {
        fs::write(
            rcx,
            original.replace(
                "set -eu",
                &format!("set -eu\ncase \"$*\" in *'--mode devices'*) {failure} ;; esac"),
            ),
        )
        .unwrap();
        let err = run_rf_extract(&opts2).unwrap_err();
        assert!(
            matches!(err.code, "RF_RCX_LVS_FAILED" | "RF_RCX_PROTOCOL"),
            "{err}"
        );
    }
    fs::write(rcx, "#!/bin/sh\necho invalid\n").unwrap();
    assert_eq!(run_rf_extract(&opts2).unwrap_err().code, "RF_RCX_PROTOCOL");
}

#[test]
fn rf_extract_fails_closed_on_pin_mismatch_or_lvs_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let schem = tmp.path().join("pa.rschem");
    let layout = tmp.path().join("pa.rlayout");
    let part = tmp.path().join("part.json");
    let cache = tmp.path().join("cache");
    fs::write(&schem, "{}").unwrap();
    fs::write(&layout, "{}").unwrap();
    fs::write(
        &part,
        serde_json::to_string_pretty(&make_partition("per_block")).unwrap(),
    )
    .unwrap();

    // Missing pin on RCX stub (1 pin instead of 2)
    let bad_tools = setup_mocks(&bin, "XL_D_1 vdd L_D", 0);
    let res_bad = run_rf_extract(&RfExtractOptions {
        schematic: schem.clone(),
        layout: layout.clone(),
        partition: part.clone(),
        output: tmp.path().join("out_bad_pin"),
        cache_dir: Some(cache.clone()),
        dbu_per_micron: 1000,
        include_dummy_fill: false,
        skip_lvs: false,
        device: None,
        threads: None,
        dry_run: false,
        tools: bad_tools,
    })
    .expect("runs and reports failure");
    assert_eq!(res_bad["ok"], false);
    assert_eq!(
        res_bad["partition"]["double_count_receipt"]["pin_bijection_ok"],
        false
    );

    // LVS mismatch (exit 1)
    let lvs_fail_tools = setup_mocks(&bin, "XL_D_1 vdd nd L_D", 1);
    let res_lvs = run_rf_extract(&RfExtractOptions {
        schematic: schem,
        layout,
        partition: part,
        output: tmp.path().join("out_bad_lvs"),
        cache_dir: Some(cache),
        dbu_per_micron: 1000,
        include_dummy_fill: false,
        skip_lvs: false,
        device: None,
        threads: None,
        dry_run: false,
        tools: lvs_fail_tools,
    })
    .expect("runs and reports lvs fail");
    assert_eq!(res_lvs["ok"], false);
    assert_eq!(res_lvs["partition"]["extract_receipt"]["lvs_clean"], false);
}

#[test]
fn em_key_separates_cell_top_and_solver_version() {
    use rusteda_flow::rf_extract::compute_em_cache_key;
    use rusteda_rf_contract::RfPartitionDoc;
    let mut doc: RfPartitionDoc = serde_json::from_value(make_partition("per_block")).unwrap();
    let key = |p: &RfPartitionDoc, version| {
        compute_em_cache_key(
            "gds",
            "ports",
            p,
            &p.em_regions[0],
            false,
            "binary",
            version,
        )
    };
    let initial = key(&doc, "v1");
    assert_ne!(initial, key(&doc, "v2"));
    doc.top_cell = "OTHER".into();
    assert_ne!(initial, key(&doc, "v1"));
    doc.em_regions[0].cell_name = "OTHER".into();
    assert_ne!(initial, key(&doc, "v1"));
}
