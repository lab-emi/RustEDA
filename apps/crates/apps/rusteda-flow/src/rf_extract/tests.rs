// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::*;
use rusteda_rf_contract::{ComplexOhm, EmPort, EmPortEdge, EmPortKind, EmRegionGeometry};

fn sample_port(name: &str, reg: &str) -> EmPort {
    EmPort {
        name: name.into(),
        region_id: reg.into(),
        kind: EmPortKind::Edge,
        z0_ohm: ComplexOhm::FIFTY,
        positive: EmPortEdge {
            layer: "TopMetal2".into(),
            edge_dbu: [0, 0, 8000, 0],
            dir_deg: 90.0,
            net: Some(name.into()),
        },
        negative: None,
        reference_net: Some("vss".into()),
        pair_port: None,
        schematic_pin: Some(name.into()),
    }
}

#[test]
fn parses_continued_subckt_calls_and_vf_name() {
    let sp = "* comment\nX1 a b\n+ c em_L_d w=8u s=3u\n.subckt em_L_d_core p1 p2 gnd\n.ends\n.subckt em_L_d p1 p2\n.ends\n";
    let calls = parse_subckt_calls(sp);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].instance, "X1");
    assert_eq!(calls[0].master, "em_L_d");
    assert_eq!(calls[0].pins, vec!["a", "b", "c"]);
    assert_eq!(detect_vf_subckt(sp), Some(("em_L_d".into(), 2)));
}

#[test]
fn verifies_double_count_receipt_and_catches_missing_cut_and_pin_mismatch() {
    let part = RfPartitionDoc {
        schema: RF_PARTITION_SCHEMA.into(),
        pdk: "ihp-sg13g2".into(),
        pdk_snapshot_sha256: None,
        top_cell: "PA_TOP".into(),
        mode: RfPartitionMode::PerBlock,
        em_regions: vec![RfEmRegionBinding {
            id: "ld".into(),
            cell_name: "L_D".into(),
            instance_names: vec!["XLD".into()],
            geometry: EmRegionGeometry::CellBounds,
            cut_in_rcx: true,
            tier: EmSolverTier::Peec,
            f_start_ghz: 0.1,
            f_stop_ghz: 60.0,
            points: 60,
            afs: true,
            include_dc: true,
            fill_policy: EmFillPolicy::Exclude,
            ports: vec![sample_port("P1", "ld"), sample_port("P2", "ld")],
            cdl_master: "em_L_d".into(),
        }],
        rcx_cut_cells: vec!["L_D".into()],
        fill_exclusion_layers: vec!["134/23".into()],
        double_count_receipt: None,
        extract_receipt: None,
    };
    let rcx_ok = json!({"cut_report": {"overlapping_shapes": 0, "excluded_shapes": 19, "cut_cells": ["L_D"]}});
    let rcx_calls = vec![ParsedSubcktCall {
        instance: "XL_D_1".into(),
        master: "L_D".into(),
        pins: vec!["vdd".into(), "nd".into()],
    }];
    let cdl_calls = vec![ParsedSubcktCall {
        instance: "XL_d".into(),
        master: "em_L_d".into(),
        pins: vec!["vdd".into(), "nd".into()],
    }];
    let good = build_double_count_receipt(&part, &rcx_ok, &rcx_calls, &cdl_calls);
    assert!(good.is_clean(), "{good:?}");
    assert_eq!(good.bijections.len(), 2);

    let rcx_missing_cut =
        json!({"cut_report": {"overlapping_shapes": 0, "excluded_shapes": 0, "cut_cells": []}});
    let bad_cut = build_double_count_receipt(&part, &rcx_missing_cut, &rcx_calls, &cdl_calls);
    assert!(!bad_cut.is_clean());

    let bad_rcx_calls = vec![ParsedSubcktCall {
        instance: "XL_D_1".into(),
        master: "L_D".into(),
        pins: vec!["vdd".into()],
    }];
    let bad_pins = build_double_count_receipt(&part, &rcx_ok, &bad_rcx_calls, &cdl_calls);
    assert!(!bad_pins.is_clean());

    let rcx_swapped = json!({
        "cut_report": {
            "overlapping_shapes": 0,
            "excluded_shapes": 19,
            "cut_cells": ["L_D"],
            "instances": [{
                "instance": "XL_D_1",
                "cell": "L_D",
                "excluded_shapes": 19,
                "pins": [
                    {"pin": "P2", "net": "nd", "layer": "TopMetal2"},
                    {"pin": "P1", "net": "vdd", "layer": "TopMetal2"}
                ]
            }]
        }
    });
    let bad_swap = build_double_count_receipt(&part, &rcx_swapped, &rcx_calls, &cdl_calls);
    assert!(
        !bad_swap.is_clean(),
        "swapped pin order must fail bijection"
    );
    assert!(
        bad_swap
            .warnings
            .iter()
            .any(|w| w.contains("pin order mismatch"))
    );
}

#[test]
fn rewrites_coupled_active_pex_stubs_into_single_passive_block() {
    let mut r1 = RfEmRegionBinding {
        id: "ld".into(),
        cell_name: "L_D".into(),
        instance_names: vec!["XLD".into()],
        geometry: EmRegionGeometry::CellBounds,
        cut_in_rcx: true,
        tier: EmSolverTier::Peec,
        f_start_ghz: 0.1,
        f_stop_ghz: 60.0,
        points: 60,
        afs: true,
        include_dc: true,
        fill_policy: EmFillPolicy::Exclude,
        ports: vec![sample_port("P1", "ld"), sample_port("P2", "ld")],
        cdl_master: "em_L_d".into(),
    };
    let mut r2 = r1.clone();
    r2.id = "lg".into();
    r2.cell_name = "L_G".into();
    r2.cdl_master = "em_L_g".into();
    r2.ports = vec![sample_port("P1", "lg"), sample_port("P2", "lg")];
    r1.instance_names = vec!["X1".into()];
    let pex =
        ".subckt PA in out vdd vss\nR1 in g 10\nX_L1 vdd nd L_D\nX_L2 g\n+ g2 L_G\n.ends PA\n";
    let (rewritten, nets) = rewrite_coupled_active_pex(pex, &[r1, r2], "PA_PASSIVE").unwrap();
    assert_eq!(nets, vec!["vdd", "nd", "g", "g2"]);
    assert!(rewritten.contains("X_PASSIVE vdd nd g g2 PA_PASSIVE\n.ends PA"));
    assert!(rewritten.contains("* [coupled-passive replaced] X_L1 vdd nd L_D"));
}

#[test]
fn renders_stitched_netlists_and_blackbox_cdl() {
    let art = EmRegionArtifact {
        region_id: "ld".into(),
        cell_name: "L_D".into(),
        cdl_master: "em_L_d".into(),
        cache_key: "abc".into(),
        cache_hit: false,
        touchstone_path: "model.s2p".into(),
        vf_spice_path: "macro.sp".into(),
        overlay_path: "overlay.json".into(),
        vf_subckt_name: "L_D_vf".into(),
        vf_has_ref_pin: true,
        port_names: vec!["P1".into(), "P2".into()],
        reference_net: "vss".into(),
    };
    let (freq, tran) = render_stitched_netlists("PA_TOP", "active_pex.sp", &[art]);
    assert!(freq.contains("Yld P1 P2 vss file=\"model.s2p\""));
    assert!(tran.contains("Xld P1 P2 vss L_D_vf"));
    assert!(tran.contains(".include \"macro.sp\""));

    let renamed = rename_vf_subckt(
        ".subckt EM_IND p1 p2 gnd\nR1 p1 p2 1\n.ends EM_IND\n",
        "EM_IND",
        "EM_IND_vf_core",
    );
    assert!(renamed.contains(".subckt EM_IND_vf_core p1 p2 gnd\n"));
    assert!(renamed.contains(".ends EM_IND_vf_core\n"));
}
