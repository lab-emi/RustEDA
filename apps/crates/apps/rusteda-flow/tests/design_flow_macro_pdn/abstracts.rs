// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{build_mock_native_tool, config, create_mock_ihp_pdk, stage, write};
use rusteda_ams_contract::{ArtifactRef, MacroAbstractDoc};
use rusteda_flow::{
    design::Design,
    design_flow::{self, Options},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;

fn view(root: &Path, name: &str, data: &str) -> ArtifactRef {
    write(root, name, data);
    ArtifactRef {
        path: name.to_owned(),
        sha256: format!("{:x}", Sha256::digest(data)),
    }
}

fn manifest(root: &Path) -> MacroAbstractDoc {
    let lef = view(
        root,
        "sram.lef",
        "VERSION 5.8 ;\nMACRO SRAM_MACRO\n  CLASS BLOCK ;\n  SIZE 12 BY 10 ;\n  PIN A DIRECTION INPUT ; END A\n  PIN Y DIRECTION OUTPUT ; END Y\nEND SRAM_MACRO\nEND LIBRARY\n",
    );
    let lib = view(root, "sram.lib", "library(sram) {}\n");
    let real = view(root, "sram.gds", "MOCK-MACRO-GDS");
    let preview = view(root, "preview.gds", "MOCK-PREVIEW");
    let pin = |name, direction| {
        json!({"name": name, "direction": direction, "use": "SIGNAL",
        "rects_dbu": [], "layer":"", "edge":"", "locked":true, "net_class":""})
    };
    let mut doc: MacroAbstractDoc = serde_json::from_value(json!({
        "schema":"rusteda.macro-abstract.v1", "master":"SRAM_MACRO", "pdk":"ihp-sg13g2",
        "source":{"schem":"sram.rschem", "layout":"sram.rlayout", "elec_rev":"el", "layout_rev":"ly"},
        "interface":{"size_dbu":[12000,10000], "orientations":["N","FS"], "halo_dbu":[0,0,0,0],
            "pins":[pin("A","INPUT"),pin("Y","OUTPUT")], "obs":[], "route_through":[]},
        "timing":{"model":"liberty","pins":{}},
        "views":{"lef":lef, "lib":{"tt":lib}, "gds_real":real, "gds_preview":preview},
        "evidence":{"contract":{"status":"conforming"}, "drc":{"status":"clean","layout_rev":"ly"},
            "lvs":{"status":"pass","layout_rev":"ly","elec_rev":"el"}, "pex":{"status":"verified","layout_rev":"ly"}},
        "revs":{"interface_rev":"","body_rev":""}
    })).unwrap();
    doc.refresh_revs();
    doc
}

fn step<'a>(plan: &'a Value, id: &str) -> &'a Value {
    plan["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["id"] == id)
        .unwrap()
}

fn setup(root: &Path) -> Value {
    let tool = build_mock_native_tool(root);
    let mut cfg = config("demo", "ihp");
    cfg["tools"] = json!({"rustsys":tool,"rustroad":tool,"ruststa":tool,"rustrcx":tool,
        "rustlayout":tool,"rustdrc":tool,"rustlvs":tool,"rusteda":tool});
    cfg["pdk_root"] = json!(create_mock_ihp_pdk(root));
    write(
        root,
        "demo.v",
        "module demo(input clk, input a, output q); assign q = a; endmodule\n",
    );
    write(root, "pdn.json", "{}");
    cfg["macro_place"] = json!({"enabled":true, "halo_um":8.0, "channel_um":12.0, "seed":7});
    cfg["pdn"] = json!({"spec":"pdn.json"});
    cfg
}

fn save(root: &Path, doc: &MacroAbstractDoc) {
    write(root, "abstract.json", serde_json::to_vec(doc).unwrap());
}

#[test]
fn phase_zero_explicit_and_abstract_macros_share_planning_and_body_changes_reuse_routes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut cfg = setup(root);
    let mut doc = manifest(root);
    save(root, &doc);
    let opts = Options {
        output: Some(root.join("out")),
        ..Default::default()
    };
    cfg["macros"] =
        json!([{"master":"SRAM_MACRO","lef":"sram.lef","gds":"sram.gds","liberty":"sram.lib"}]);
    let legacy = write(root, "explicit.json", cfg.to_string());
    let original = design_flow::plan(&legacy, &opts).unwrap();
    let initial = design_flow::run(&legacy, &opts).unwrap();
    assert_eq!(initial["ok"], true, "{initial}");
    cfg["macros"] = json!([{"abstract":"abstract.json"}]);
    let path = write(root, "design.json", cfg.to_string());
    let resolved = design_flow::plan(&path, &opts).unwrap();
    assert_eq!(
        original["macro_interface_revs"],
        resolved["macro_interface_revs"]
    );
    let planning = [
        "prepare_inputs",
        "synth",
        "floorplan",
        "macro_place",
        "import_pdk",
        "place",
        "cts",
        "route",
        "close_antenna",
        "extract",
        "sta",
        "power",
        "pdn",
        "drc",
    ];
    for id in planning {
        assert_eq!(
            serde_json::to_vec(step(&original, id)).unwrap(),
            serde_json::to_vec(step(&resolved, id)).unwrap(),
            "{id}"
        );
    }
    let old_revs = doc.revs.clone();
    // Only the two digest fields in abstract.json change during graph comparison.
    // The corresponding GDS arrives later, before any streamout is attempted.
    doc.views.gds_real.as_mut().unwrap().sha256 = format!("{:x}", Sha256::digest("REV-2-GDS"));
    doc.refresh_revs();
    assert_eq!(doc.revs.interface_rev, old_revs.interface_rev);
    assert_ne!(doc.revs.body_rev, old_revs.body_rev);
    save(root, &doc);
    let updated = design_flow::plan(&path, &opts).unwrap();
    for node in resolved["steps"].as_array().unwrap() {
        let id = node["id"].as_str().unwrap();
        let other = step(&updated, id);
        if matches!(
            id,
            "gds_bundle"
                | "export_gds"
                | "drc_main"
                | "drc_antenna"
                | "lvs"
                | "check_latchup"
                | "report_manufacturability"
        ) {
            assert_ne!(node["cache_key"], other["cache_key"], "{id}");
        } else {
            assert_eq!(node, other, "{id}");
        }
    }
    write(root, "sram.gds", "REV-2-GDS");
    let rerun = design_flow::run(&path, &opts).unwrap();
    assert_eq!(rerun["ok"], true, "{rerun}");
    for id in planning {
        assert_eq!(stage(&rerun, id)["status"], "cached", "{id}");
    }
    for id in ["gds_bundle", "export_gds", "drc_main", "lvs"] {
        assert_eq!(stage(&rerun, id)["status"], "completed", "{id}");
    }
    doc.interface.halo_dbu[0] += 1;
    doc.refresh_revs();
    save(root, &doc);
    let changed = design_flow::plan(&path, &opts).unwrap();
    for id in planning {
        assert_ne!(
            step(&updated, id)["cache_key"],
            step(&changed, id)["cache_key"],
            "{id}"
        );
    }
}

#[test]
fn virtual_macro_routes_but_cannot_reuse_signoff_or_claim_preview_pass() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut cfg = setup(root);
    let mut doc = manifest(root);
    doc.views.cdl = Some(view(root, "sram.cdl", ".SUBCKT SRAM_MACRO A Y\n.ENDS\n"));
    doc.views.verilog = Some(view(
        root,
        "sram.v",
        "module SRAM_MACRO(input A, output Y); endmodule\n",
    ));
    doc.refresh_revs();
    save(root, &doc);
    cfg["macros"] = json!([{"master":"SRAM_MACRO","abstract":"abstract.json"}]);
    let path = write(root, "design.json", cfg.to_string());
    let opts = Options::default();
    let plan = design_flow::plan(&path, &opts).unwrap();
    let args = step(&plan, "lvs")["commands"][1]["args"]
        .as_array()
        .unwrap();
    assert!(
        args.windows(2)
            .any(|w| w[0] == "--cell-cdl" && w[1].as_str().unwrap().ends_with("sram.cdl"))
    );
    let signed = design_flow::run(&path, &opts).unwrap();
    assert_eq!(signed["ok"], true, "{signed}");

    doc.source.elec_rev = "edited".into();
    save(root, &doc);
    let draft = design_flow::run(
        &path,
        &Options {
            only: vec!["lvs".into()],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(draft["unresolved_macros"]["SRAM_MACRO"], "Tier2Draft");
    assert_eq!(stage(&draft, "lvs")["status"], "blocked");

    doc.views.gds_real = None;
    doc.refresh_revs();
    save(root, &doc);
    let plan = design_flow::plan(&path, &opts).unwrap();
    assert_eq!(plan["unresolved_macros"]["SRAM_MACRO"], "Tier0Virtual");
    let planning = design_flow::run(
        &path,
        &Options {
            output: Some(root.join("cold-virtual")),
            to: Some("pdn".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(planning["ok"], true, "{planning}");
    for id in ["route", "sta", "pdn"] {
        assert_eq!(stage(&planning, id)["status"], "completed", "{id}");
    }
    let blocked = design_flow::run(&path, &opts).unwrap();
    assert_eq!(stage(&blocked, "route")["status"], "cached");
    assert_eq!(blocked["ok"], false);
    let code = "RSCHEM_VIRTUAL_MACRO_UNRESOLVED";
    assert_eq!(blocked["error"]["code"], code);
    for id in [
        "gds_bundle",
        "export_gds",
        "drc_main",
        "drc_antenna",
        "lvs",
        "check_latchup",
    ] {
        assert_eq!(step(&plan, id)["blocker"]["code"], code);
        assert_eq!(stage(&blocked, id)["status"], "blocked");
        let evidence = &stage(&blocked, id)["evidence"];
        assert_eq!(evidence["error"]["code"], code);
        assert_eq!(
            evidence["metrics"]["unresolved_macros"]["SRAM_MACRO"],
            "Tier0Virtual"
        );
    }

    cfg["provisional"] = json!(true);
    write(root, "design.json", cfg.to_string());
    let preview = design_flow::run(&path, &opts).unwrap();
    assert_eq!(
        preview["provisional_virtual_macros"]["SRAM_MACRO"],
        "Tier0Virtual"
    );
    assert_eq!(stage(&preview, "export_gds")["status"], "completed");
    assert_eq!(stage(&preview, "drc_main")["status"], "partial");
    assert_eq!(preview["manufacturability"]["ok"], false);
    let export = root.join("demo-flow/artifacts/export_gds");
    assert!(export.join("provisional.gds").is_file());
    assert!(!export.join("design.gds").exists());
    doc.views.gds_preview = None;
    doc.refresh_revs();
    save(root, &doc);
    assert_eq!(
        design_flow::run(&path, &opts).unwrap()["error"]["code"],
        code
    );
}

#[test]
fn reject_ambiguous_stale_or_corrupted_views_and_bound_master_count() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut cfg = setup(root);
    let mut doc = manifest(root);
    cfg["macros"] = json!([{"master":"SRAM_MACRO","abstract":"abstract.json","gds":"bad.gds"}]);
    assert!(Design::load(&write(root, "ambiguous.json", cfg.to_string())).is_err());
    cfg["macros"] = json!([{"abstract":"abstract.json"}]);
    let path = write(root, "design.json", cfg.to_string());
    doc.interface.size_dbu[0] += 10;
    save(root, &doc);
    let opts = Options::default();
    assert_eq!(
        design_flow::plan(&path, &opts).unwrap_err().code,
        "DESIGN_MACRO_ABSTRACT"
    );
    doc.refresh_revs();
    save(root, &doc);
    write(root, "sram.gds", "unbound bytes");
    let result = design_flow::run(
        &path,
        &Options {
            only: vec!["gds_bundle".into()],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        stage(&result, "gds_bundle")["evidence"]["error"]["code"],
        "DESIGN_MACRO_ABSTRACT"
    );
    cfg["macros"] = json!(
        (0..256)
            .map(|i| {
                let master = format!("M{i}");
                let lef = format!("{master}.lef");
                write(
                    root,
                    &lef,
                    format!("MACRO {master} CLASS BLOCK ; SIZE 12 BY 10 ; END {master}\n"),
                );
                json!({"master":master,"lef":lef,"gds":"sram.gds","liberty":"sram.lib"})
            })
            .collect::<Vec<_>>()
    );
    let many = write(root, "many.json", cfg.to_string());
    let plan = design_flow::plan(&many, &opts).unwrap();
    assert_eq!(plan["macro_interface_revs"].as_object().unwrap().len(), 256);
    assert!(
        step(&plan, "sta")["commands"][1]["args"]
            .as_array()
            .unwrap()
            .len()
            > 3000
    );
    cfg["macros"]
        .as_array_mut()
        .unwrap()
        .push(json!({"abstract":"extra.json"}));
    assert!(Design::load(&write(root, "overflow.json", cfg.to_string())).is_err());
}
