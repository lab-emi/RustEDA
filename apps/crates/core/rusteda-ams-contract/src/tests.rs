// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

use super::*;
use serde_json::{Value, json};
use std::fs;

fn design() -> Value {
    json!({
        "schema":AMS_DESIGN_SCHEMA, "top":"adc", "elec_rev":"sha256:el", "bindings_sha256":"sha256:bi",
        "cells":{"c0":{"id":"c0", "name":"DAC", "kind":"mixed",
            "ports":[{"port_id":"p0","name":"D","direction":"input","discipline":"logic",
                "shape":{"packed":{"left":7,"right":0}}, "signed":false,"domain_id":"d"}],
            "views":{"rtl":"dac.v", "analog":"dac.sp"}}},
        "instances":[{"uid":"u1", "refdes":"X1", "hier_path":"/X1", "cell_id":"c0",
            "view_selected":"analog", "domain_id":"d", "params":{"z":"0","a":"1"}, "testbench_only":false}],
        "nets":[{"name":"D[0]", "bus_name":"D", "bit_index":0, "discipline":"logic",
            "domain_id":"d","endpoints":[{"uid":"u1","port_id":"p0","bit_index":0}]}],
        "power_domains":{"d":{"supply_net":"VDD","ground_net":"VSS","nominal_v":1.8}},
        "bridges":[{"bridge_id":"b","kind":"d2a","analog_net":"vout","digital_signal":"D[0]",
            "domain_id":"d","params":{"delay_ps":"20"}}]
    })
}

fn physical() -> MacroAbstractDoc {
    let mut doc: MacroAbstractDoc = serde_json::from_value(json!({
        "schema":MACRO_ABSTRACT_SCHEMA, "master":"sar_cmp","pdk":"ihp-sg13g2",
        "source":{"schem":"analog/sar_cmp.rschem","elec_rev":"sha256:el"},
        "interface":{"size_dbu":[60000,40000],"orientations":["N","FS"],"halo_dbu":[5000,5000,5000,5000],
            "pins":[{"name":"OUT", "direction":"OUTPUT", "use":"SIGNAL", "layer":"Metal3",
                "rects_dbu":[[59500,20000,60000,20400]], "edge":"E","locked":true,"net_class":"digital_signal"}],
            "obs":[{"layer":"Metal1","policy":"blanket"}],"route_through":["TopMetal1"],
            "estimator":{"kind":"pcell_bbox","k_route":2.4,"confidence_pct":30}},
        "timing":{"model":"stub","pins":{"CLK":{"cap_ff":8.0}},"sdc":"views/sar_cmp.sdc"},
        "views":{"lef":{"path":"views/sar_cmp.lef","sha256":"lef"},
            "lib":{"tt":{"path":"views/sar_cmp_tt.lib","sha256":"lib"}},
            "gds_preview":{"path":"views/sar_cmp_preview.gds","sha256":"preview"}},
        "evidence":{"contract":{"status":"unlocked"},"drc":{"status":"unverified"},
            "lvs":{"status":"unverified"},"pex":{"status":"absent"}},
        "revs":{"interface_rev":"","body_rev":""}
    })).unwrap();
    doc.refresh_revs();
    doc
}

fn ledger() -> SyncLockDoc {
    serde_json::from_value(json!({"schema":SYNC_SCHEMA, "sync_rev":14, "parent_sync_rev":13,
        "blocks":{"sar_cmp":{
            "schem":{"path":"a.rschem","elec_rev":"el"},
            "rtl":null,
            "layout":{"path":"a.rlayout","layout_rev":"ly","synced_elec_rev":"el"},
            "abstract":{"path":"abstract.json","interface_rev":"i","body_rev":"b","tier":2},
            "pnr":{"workspace":"pnr/adc","consumed_interface_rev":"i","consumed_body_rev":"b0","pnr_rev":"rev17"}
        }}
    })).unwrap()
}

#[test]
fn electrical_round_trip_and_canonical_digest() {
    let mut doc: AmsDesignDoc = serde_json::from_value(design()).unwrap();
    let bytes = doc.canonical_json();
    assert_eq!(doc, serde_json::from_slice(&bytes).unwrap());
    assert_eq!(
        doc.compute_sha256(),
        format!("sha256:{:x}", Sha256::digest(&bytes))
    );
    assert_eq!(
        canonical_json(&json!({"z":{"b":1,"a":2},"a":3})).unwrap(),
        br#"{"a":3,"z":{"a":2,"b":1}}"#
    );
    let digest = doc.compute_sha256();
    doc.instances[0].params.clear();
    doc.instances[0].params.insert("a".into(), "1".into());
    doc.instances[0].params.insert("z".into(), "0".into());
    assert_eq!(doc.compute_sha256(), digest);
    doc.nets[0].endpoints[0].bit_index = Some(1);
    assert_ne!(doc.compute_sha256(), digest);
}

#[test]
fn strict_schema_and_nested_fields() {
    fn reject<T: serde::de::DeserializeOwned>(mut value: Value, pointer: &str) {
        let mut bad = value.clone();
        bad["schema"] = json!("unknown.v2");
        assert!(serde_json::from_value::<T>(bad).is_err());
        let mut bad = value.clone();
        bad["tier"] = json!(3);
        assert!(serde_json::from_value::<T>(bad).is_err());
        value.pointer_mut(pointer).unwrap()["unknown"] = json!(true);
        assert!(serde_json::from_value::<T>(value).is_err());
    }
    reject::<AmsDesignDoc>(design(), "/cells/c0/ports/0/shape/packed");
    reject::<MacroAbstractDoc>(serde_json::to_value(physical()).unwrap(), "/evidence/lvs");
    reject::<SyncLockDoc>(
        serde_json::to_value(ledger()).unwrap(),
        "/blocks/sar_cmp/pnr",
    );
}

#[test]
fn physical_revisions_are_disjoint_and_ignore_preview_and_receipts() {
    let mut doc = physical();
    assert_eq!(doc.dbu_per_um, 1000);
    assert_eq!(
        doc,
        serde_json::from_slice(&canonical_json(&doc).unwrap()).unwrap()
    );
    let original = doc.clone();
    doc.views.gds_preview = None;
    doc.source.elec_rev = "edited".into();
    doc.evidence.drc.status = CheckStatus::Clean;
    doc.refresh_revs();
    assert_eq!(doc.revs, original.revs);
    let body = ArtifactRef {
        path: "body".into(),
        sha256: "hash".into(),
    };
    for field in ["gds_real", "cdl", "pex_spice", "spef"] {
        let mut value = serde_json::to_value(&doc).unwrap();
        value["views"][field] = json!(body);
        let mut changed: MacroAbstractDoc = serde_json::from_value(value).unwrap();
        changed.refresh_revs();
        assert_eq!(original.revs.interface_rev, changed.revs.interface_rev);
        assert_ne!(original.revs.body_rev, changed.revs.body_rev);
        assert!(original.interface_diff(&changed).conforming());
    }
    doc.interface.size_dbu[1] += 1;
    doc.interface.halo_dbu[0] += 1;
    doc.interface.pins[0].layer = "Metal4".into();
    doc.interface.obs.clear();
    doc.timing.pins.get_mut("CLK").unwrap().cap_ff += 0.1;
    doc.refresh_revs();
    assert_ne!(original.revs.interface_rev, doc.revs.interface_rev);
    assert_eq!(original.revs.body_rev, doc.revs.body_rev);
    let diff = original.interface_diff(&doc);
    assert!(!diff.conforming());
    assert!(
        diff.outline_changed
            && diff.halo_changed
            && diff.pins_changed
            && diff.obs_changed
            && diff.timing_changed
    );
    assert_eq!(diff.changed_pin_names, ["OUT"]);
}

#[test]
fn tier_ladder_and_automatic_receipt_demotion() {
    use AbstractTier::*;
    let mut doc = physical();
    assert_eq!(doc.derived_tier(), Tier0Virtual);
    doc.evidence.contract = ContractEvidence {
        status: ContractStatus::Locked,
        interface_rev: Some(doc.revs.interface_rev.clone()),
    };
    assert_eq!(doc.derived_tier(), Tier1Contract);
    doc.interface.pins[0].locked = false;
    assert_eq!(doc.derived_tier(), Tier0Virtual);
    doc.interface.pins[0].locked = true;
    doc.interface.halo_dbu[0] += 10;
    assert_eq!(doc.derived_tier(), Tier0Virtual);
    doc.refresh_revs();
    assert_eq!(doc.derived_tier(), Tier0Virtual);
    doc.interface.halo_dbu[0] -= 10;
    doc.source.layout_rev = Some("sha256:ly".into());
    doc.views.gds_real = Some(ArtifactRef {
        path: "real.gds".into(),
        sha256: "real".into(),
    });
    doc.refresh_revs();
    assert_eq!(doc.derived_tier(), Tier2Draft);
    assert!(!doc.signoff_blockers().is_empty());
    let layout = doc.source.layout_rev.clone();
    doc.evidence.drc = CheckEvidence {
        status: CheckStatus::Clean,
        layout_rev: layout.clone(),
        elec_rev: None,
    };
    doc.evidence.lvs = CheckEvidence {
        status: CheckStatus::Pass,
        layout_rev: layout.clone(),
        elec_rev: Some(doc.source.elec_rev.clone()),
    };
    doc.evidence.pex = PexEvidence {
        status: PexStatus::Verified,
        layout_rev: layout,
    };
    assert_eq!(doc.derived_tier(), Tier3Signoff);
    assert!(doc.signoff_blockers().is_empty());
    for (pointer, value) in [
        ("/source/elec_rev", json!("changed")),
        ("/source/layout_rev", json!("changed")),
        ("/evidence/contract/status", json!("deviation")),
        ("/evidence/lvs/elec_rev", json!(null)),
        ("/evidence/drc/layout_rev", json!(null)),
        ("/evidence/lvs/layout_rev", json!("stale")),
        ("/evidence/pex/layout_rev", json!("stale")),
        ("/evidence/drc/status", json!("failing")),
        ("/evidence/lvs/status", json!("clean")),
        ("/evidence/pex/status", json!("absent")),
    ] {
        let mut changed = serde_json::to_value(&doc).unwrap();
        *changed.pointer_mut(pointer).unwrap() = value;
        let demoted: MacroAbstractDoc = serde_json::from_value(changed).unwrap();
        assert_eq!(demoted.derived_tier(), Tier2Draft, "{pointer}");
        assert!(!demoted.signoff_blockers().is_empty(), "{pointer}");
    }
    doc.source.layout_rev = None;
    doc.evidence.drc.layout_rev = None;
    doc.evidence.lvs.layout_rev = None;
    doc.evidence.pex.layout_rev = None;
    assert_eq!(doc.derived_tier(), Tier0Virtual);
}

#[test]
fn sync_edges_compare_common_history_and_distinguish_body_updates() {
    use SyncEdgeStatus::*;
    let mut lock = ledger();
    let block = lock.blocks.get_mut("sar_cmp").unwrap();
    assert_eq!(block.schematic_to_layout(), InSync);
    assert_eq!(block.interface_to_pnr(), InSync);
    assert_eq!(block.body_to_pnr(), Behind);
    block.schem.as_mut().unwrap().elec_rev = "el2".into();
    assert_eq!(block.schematic_to_layout(), Behind);
    block.layout = None;
    assert_eq!(block.schematic_to_layout(), Absent);
    assert_eq!(
        SyncEdgeStatus::compare(Some("a"), Some("b"), Some("c")),
        Conflict
    );
    assert_eq!(
        SyncEdgeStatus::compare(Some("a"), Some("a"), Some("c")),
        InSync
    );
    assert_eq!(
        SyncEdgeStatus::compare(Some("a"), Some("b"), Some("a")),
        Behind
    );
}

#[test]
fn atomic_sync_replace_and_invalid_ledger() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(".rusteda/sync-lock.json");
    let mut lock = ledger();
    lock.write_atomic(&path).unwrap();
    assert_eq!(SyncLockDoc::load(&path).unwrap(), lock);
    let old = fs::File::open(&path).unwrap();
    lock.parent_sync_rev = Some(lock.sync_rev);
    lock.sync_rev += 1;
    lock.write_atomic(&path).unwrap();
    assert_eq!(
        serde_json::from_reader::<_, SyncLockDoc>(old).unwrap(),
        ledger()
    );
    assert_eq!(SyncLockDoc::load(&path).unwrap(), lock);
    assert_eq!(fs::read(&path).unwrap(), canonical_json(&lock).unwrap());
    fs::write(&path, "{").unwrap();
    assert!(SyncLockDoc::load(&path).is_err());
}
