// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

use crate::*;
use std::collections::BTreeMap;

fn sample_edge(layer: &str, edge: [i64; 4], dir_deg: f64, net: &str) -> EmPortEdge {
    EmPortEdge {
        layer: layer.into(),
        edge_dbu: edge,
        dir_deg,
        net: Some(net.into()),
    }
}

#[test]
fn em_port_doc_roundtrips_and_compiles_to_rustems_ports() {
    let doc = EmPortDoc {
        schema: EM_PORT_SCHEMA.into(),
        cell: "PA_OMN".into(),
        pdk: "ihp-sg13g2".into(),
        dbu_per_micron: 1000,
        regions: vec![EmRegion {
            id: "xfmr_out".into(),
            cell_name: "XFMR_1TO1".into(),
            geometry: EmRegionGeometry::CellBounds,
            halo_nm: 20_000,
            tier: EmSolverTier::Peec,
            f_start_ghz: 0.1,
            f_stop_ghz: 60.0,
            points: 60,
            afs: true,
            include_dc: true,
            keep_layers: vec!["TopMetal2".into(), "TopMetal1".into()],
            fill_policy: EmFillPolicy::Exclude,
        }],
        ports: vec![
            EmPort {
                name: "P1".into(),
                region_id: "xfmr_out".into(),
                kind: EmPortKind::Differential,
                z0_ohm: ComplexOhm::new(50.0, 0.0),
                positive: sample_edge(
                    "TopMetal2",
                    [-13_000, -90_000, -5_000, -90_000],
                    270.0,
                    "c2p",
                ),
                negative: Some(sample_edge(
                    "Metal1",
                    [-13_000, -90_000, -5_000, -90_000],
                    270.0,
                    "gnd",
                )),
                reference_net: Some("gnd".into()),
                pair_port: Some("P2".into()),
                schematic_pin: Some("P1".into()),
            },
            EmPort {
                name: "P2".into(),
                region_id: "xfmr_out".into(),
                kind: EmPortKind::Differential,
                z0_ohm: ComplexOhm::new(20.0, 15.0),
                positive: sample_edge("TopMetal2", [5_000, -90_000, 13_000, -90_000], 270.0, "c2n"),
                negative: Some(sample_edge(
                    "Metal1",
                    [5_000, -90_000, 13_000, -90_000],
                    270.0,
                    "gnd",
                )),
                reference_net: Some("gnd".into()),
                pair_port: Some("P1".into()),
                schematic_pin: Some("P2".into()),
            },
        ],
    };

    doc.validate().expect("valid em-port doc");
    let json = serde_json::to_string(&doc).expect("serialize");
    let back: EmPortDoc = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(doc, back);
    assert_eq!(
        doc.canonical_sha256().unwrap(),
        back.canonical_sha256().unwrap()
    );

    let rustems = doc
        .to_rustems_ports_json(Some("xfmr_out"))
        .expect("compile");
    assert_eq!(rustems["schema"], RUSTEMS_PORTS_SCHEMA);
    let p1 = &rustems["ports"][0];
    assert_eq!(p1["name"], "P1");
    assert_eq!(p1["kind"], "differential");
    assert!((p1["positive"]["x_mm"].as_f64().unwrap() - (-0.009)).abs() < 1e-12);
    assert!((p1["positive"]["y_mm"].as_f64().unwrap() - (-0.090)).abs() < 1e-12);
    assert!((p1["positive"]["width_mm"].as_f64().unwrap() - 0.008).abs() < 1e-12);
    assert!(p1.get("z0_complex_ohm").is_none());
    let p2 = &rustems["ports"][1];
    assert_eq!(p2["z0_complex_ohm"], serde_json::json!([20.0, 15.0]));
}

#[test]
fn em_port_rejects_bad_schema_and_non_positive_z0() {
    let bad_schema =
        r#"{"schema":"rusteda.em-port.v99","cell":"T","pdk":"ihp-sg13g2","dbu_per_micron":1000}"#;
    assert!(serde_json::from_str::<EmPortDoc>(bad_schema).is_err());

    let doc = EmPortDoc {
        schema: EM_PORT_SCHEMA.into(),
        cell: "T".into(),
        pdk: "ihp-sg13g2".into(),
        dbu_per_micron: 1000,
        regions: vec![],
        ports: vec![EmPort {
            name: "P1".into(),
            region_id: "r1".into(),
            kind: EmPortKind::Edge,
            z0_ohm: ComplexOhm::new(0.0, 10.0),
            positive: sample_edge("TopMetal2", [0, 0, 1000, 0], 90.0, "in"),
            negative: None,
            reference_net: None,
            pair_port: None,
            schematic_pin: None,
        }],
    };
    assert!(doc.validate().is_err());
}

#[test]
fn rf_partition_enforces_unique_cdl_masters_and_rcx_cut_consistency() {
    let make_region = |id: &str, cell: &str, master: &str| RfEmRegionBinding {
        id: id.into(),
        cell_name: cell.into(),
        instance_names: vec![format!("X_{id}")],
        geometry: EmRegionGeometry::CellBounds,
        cut_in_rcx: true,
        tier: EmSolverTier::Auto,
        f_start_ghz: 0.1,
        f_stop_ghz: 60.0,
        points: 60,
        afs: true,
        include_dc: true,
        fill_policy: EmFillPolicy::Exclude,
        ports: vec![],
        cdl_master: master.into(),
    };

    let mut doc = RfPartitionDoc {
        schema: RF_PARTITION_SCHEMA.into(),
        pdk: "ihp-sg13g2".into(),
        pdk_snapshot_sha256: Some("sha256:deadbeef".into()),
        top_cell: "PA_TOP".into(),
        mode: RfPartitionMode::PerBlock,
        em_regions: vec![
            make_region("ld", "L_D", "em_L_d"),
            make_region("lg", "L_G", "em_L_g"),
        ],
        rcx_cut_cells: vec!["L_D".into(), "L_G".into()],
        fill_exclusion_layers: vec!["134/23".into(), "126/23".into()],
        double_count_receipt: Some(DoubleCountReceipt {
            overlapping_shapes: 0,
            excluded_rcx_shapes: 19,
            cut_cells_verified: true,
            pin_bijection_ok: true,
            no_met_filler_ok: true,
            bijections: vec![],
            warnings: vec![],
        }),
        extract_receipt: None,
    };
    doc.validate().expect("valid partition");
    assert!(doc.double_count_receipt.as_ref().unwrap().is_clean());

    doc.em_regions[1].cdl_master = "em_L_d".into();
    assert!(doc.validate().is_err(), "duplicate CDL master must fail");

    doc.em_regions[1].cdl_master = "em_L_g".into();
    doc.rcx_cut_cells.pop();
    assert!(
        doc.validate().is_err(),
        "missing rcx_cut_cells entry must fail"
    );
}

#[test]
fn rf_sweep_and_pcell_jacobian_roundtrip_and_validate() {
    let sweep = RfSweepDoc {
        schema: RF_SWEEP_SCHEMA.into(),
        kind: RfSweepKind::LoadPull,
        design: "pa_cascode".into(),
        pdk: Some("ihp-sg13g2".into()),
        corner: Some("tt".into()),
        axes: RfSweepAxes {
            freq_hz: vec![28.0e9],
            gamma_load: vec![ComplexGamma::new(0.4, 0.3)],
            ..Default::default()
        },
        points: vec![RfSweepPoint {
            freq_hz: 28.0e9,
            pin_dbm: Some(5.0),
            gamma_load: Some(ComplexGamma::new(0.4, 0.3)),
            gamma_source: None,
            gamma_harmonics: BTreeMap::new(),
            params: BTreeMap::new(),
            temp_c: Some(27.0),
            corner: Some("tt".into()),
            converged: true,
            pout_dbm: Some(16.2),
            pin_delivered_dbm: Some(4.8),
            gain_db: Some(11.4),
            gt_db: Some(11.2),
            gp_db: Some(11.4),
            pdc_w: Some(0.11),
            de_pct: Some(37.9),
            pae_pct: Some(35.0),
            am_pm_deg: Some(-2.1),
            harmonics: vec![HarmonicEntry {
                order: 1,
                pout_dbm: 16.2,
                phase_deg: -14.0,
            }],
            imd3_dbc: None,
            max_dt_k: Some(18.5),
            soa_violations: vec![],
        }],
        optimum: Some(RfSweepOptimum {
            max_pae_pct: Some(35.0),
            gamma_opt_pae: Some(ComplexGamma::new(0.4, 0.3)),
            max_pout_dbm: Some(16.2),
            gamma_opt_pout: Some(ComplexGamma::new(0.4, 0.3)),
            max_gain_db: None,
            gamma_opt_gain: None,
        }),
        artifact_digests: BTreeMap::new(),
    };
    sweep.validate().expect("valid sweep");
    let raw = serde_json::to_string(&sweep).unwrap();
    assert_eq!(sweep, serde_json::from_str::<RfSweepDoc>(&raw).unwrap());

    let mut bad_sweep = sweep.clone();
    bad_sweep.points[0].gamma_load = Some(ComplexGamma::new(0.9, 0.9));
    assert!(bad_sweep.validate().is_err(), "|gamma| > 1 must fail");

    let jac = PcellJacobianDoc {
        schema: PCELL_JACOBIAN_SCHEMA.into(),
        cell_name: "L_D".into(),
        pcell_kind: "inductor2".into(),
        dbu_per_micron: 1000,
        params: BTreeMap::from([("w".into(), "6u".into()), ("turns".into(), "2".into())]),
        mappings: vec![
            PcellParamMapping {
                pcell_param: "w".into(),
                unit: "m".into(),
                bounds: [2.0e-6, 25.0e-6],
                grid_snap_dbu: 5,
                discrete_only: false,
                terms: vec![AdjointTerm {
                    adjoint_param_kind: AdjointKindSpec::ShapeWidth {
                        shape_ids: vec!["seg_0".into()],
                        axis: "normal".into(),
                    },
                    weight: 1.0,
                }],
            },
            PcellParamMapping {
                pcell_param: "turns".into(),
                unit: "count".into(),
                bounds: [1.0, 6.0],
                grid_snap_dbu: 1,
                discrete_only: true,
                terms: vec![],
            },
        ],
    };
    jac.validate().expect("valid jacobian");
    let jraw = serde_json::to_string(&jac).unwrap();
    assert_eq!(
        jac,
        serde_json::from_str::<PcellJacobianDoc>(&jraw).unwrap()
    );
}

#[test]
fn pcell_jacobian_compiles_to_rustems_params_and_chains_ds_dp() {
    let jac = PcellJacobianDoc {
        schema: PCELL_JACOBIAN_SCHEMA.into(),
        cell_name: "CPW_50".into(),
        pcell_kind: "cpw".into(),
        dbu_per_micron: 1000,
        params: BTreeMap::from([("w".into(), "8u".into()), ("gap".into(), "4u".into())]),
        mappings: vec![
            PcellParamMapping {
                pcell_param: "gap".into(),
                unit: "m".into(),
                bounds: [1.0e-6, 20.0e-6],
                grid_snap_dbu: 5,
                discrete_only: false,
                terms: vec![
                    AdjointTerm {
                        adjoint_param_kind: AdjointKindSpec::ShapeShift {
                            shape_ids: vec!["1".into()],
                            dir_xy: [-1.0, 0.0],
                        },
                        weight: 1.0,
                    },
                    AdjointTerm {
                        adjoint_param_kind: AdjointKindSpec::ShapeShift {
                            shape_ids: vec!["2".into()],
                            dir_xy: [1.0, 0.0],
                        },
                        weight: 0.5,
                    },
                    AdjointTerm {
                        adjoint_param_kind: AdjointKindSpec::SemiAnalyticPerturb { delta_dbu: 50 },
                        weight: 1.0,
                    },
                ],
            },
            PcellParamMapping {
                pcell_param: "d_out".into(),
                unit: "m".into(),
                bounds: [50.0e-6, 300.0e-6],
                grid_snap_dbu: 5,
                discrete_only: false,
                terms: vec![AdjointTerm {
                    adjoint_param_kind: AdjointKindSpec::RadialScale {
                        shape_ids: vec!["0".into()],
                        center_nm: [10_000, -20_000],
                    },
                    weight: 2.0,
                }],
            },
            PcellParamMapping {
                pcell_param: "turns".into(),
                unit: "count".into(),
                bounds: [1.0, 4.0],
                grid_snap_dbu: 1,
                discrete_only: true,
                terms: vec![],
            },
        ],
    };
    let compiled = jac.to_rustems_params_json().expect("compile");
    assert_eq!(compiled.params_json["schema"], RUSTEMS_PARAMS_SCHEMA);
    let params = compiled.params_json["parameters"].as_array().unwrap();
    assert_eq!(params.len(), 3);
    assert_eq!(params[0]["kind"], "shape_shift");
    assert_eq!(params[0]["shape_ids"], serde_json::json!([1]));
    assert_eq!(params[2]["kind"], "radial_scale");
    assert!((params[2]["center_xy_m"][0].as_f64().unwrap() - 1.0e-5).abs() < 1e-18);
    assert!((params[2]["center_xy_m"][1].as_f64().unwrap() - (-2.0e-5)).abs() < 1e-18);
    assert_eq!(compiled.semi_analytic_params.len(), 1);
    assert!(!compiled.chains.contains_key("turns"));

    let raw = BTreeMap::from([
        (
            "CPW_50__gap__t0".to_string(),
            vec![PcellFreqGradient {
                freq_hz: 28.0e9,
                ds_dp: vec![ComplexGrad { re: 2.0, im: -4.0 }],
            }],
        ),
        (
            "CPW_50__gap__t1".to_string(),
            vec![PcellFreqGradient {
                freq_hz: 28.0e9,
                ds_dp: vec![ComplexGrad { re: 6.0, im: 2.0 }],
            }],
        ),
        (
            "CPW_50__d_out__t0".to_string(),
            vec![PcellFreqGradient {
                freq_hz: 28.0e9,
                ds_dp: vec![ComplexGrad { re: -1.5, im: 0.25 }],
            }],
        ),
    ]);
    let chained = compiled.chain_ds_dp(&raw).expect("chain");
    let g = &chained["gap"][0].ds_dp[0];
    assert!((g.re - 5.0).abs() < 1e-15 && (g.im - (-3.0)).abs() < 1e-15);
    let d = &chained["d_out"][0].ds_dp[0];
    assert!((d.re - (-3.0)).abs() < 1e-15 && (d.im - 0.5).abs() < 1e-15);
}

#[test]
fn scene_pair_jacobian_compiles_and_rejects_invalid_delta() {
    let jac = PcellJacobianDoc {
        schema: PCELL_JACOBIAN_SCHEMA.into(),
        cell_name: "IND_OCT".into(),
        pcell_kind: "inductor2".into(),
        dbu_per_micron: 1000,
        params: BTreeMap::from([("d_out".into(), "120u".into())]),
        mappings: vec![PcellParamMapping {
            pcell_param: "d_out".into(),
            unit: "m".into(),
            bounds: [60.0e-6, 300.0e-6],
            grid_snap_dbu: 5,
            discrete_only: false,
            terms: vec![AdjointTerm {
                adjoint_param_kind: AdjointKindSpec::ScenePair {
                    plus_scene: "d_out_plus.scene.json".into(),
                    minus_scene: "d_out_minus.scene.json".into(),
                    delta: 2.0e-8,
                },
                weight: 1.0,
            }],
        }],
    };
    let compiled = jac.to_rustems_params_json().expect("compile scene_pair");
    let p = &compiled.params_json["parameters"][0];
    assert_eq!(p["kind"], "scene_pair");
    assert_eq!(p["plus_scene"], "d_out_plus.scene.json");
    assert_eq!(p["minus_scene"], "d_out_minus.scene.json");
    assert_eq!(p["delta"], 2.0e-8);

    let mut bad = jac;
    bad.mappings[0].terms[0].adjoint_param_kind = AdjointKindSpec::ScenePair {
        plus_scene: "a.json".into(),
        minus_scene: "b.json".into(),
        delta: 0.0,
    };
    assert!(bad.to_rustems_params_json().is_err());
}
