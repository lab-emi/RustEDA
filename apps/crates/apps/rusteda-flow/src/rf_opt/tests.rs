// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::*;

#[test]
fn minimizes_2d_rosenbrock_with_box_bounds() {
    let vars = vec![
        OptVariable {
            name: "x".into(),
            initial: -1.2,
            lower: -2.0,
            upper: 2.0,
            grid_step: None,
            scale: Some(1.0),
        },
        OptVariable {
            name: "y".into(),
            initial: 1.0,
            lower: -2.0,
            upper: 2.0,
            grid_step: None,
            scale: Some(1.0),
        },
    ];
    let cfg = OptConfig {
        max_inner_iters: 200,
        ..OptConfig::default()
    };
    let res = minimize_augmented_lagrangian(&vars, &cfg, |x| {
        let a = 1.0 - x[0];
        let b = x[1] - x[0] * x[0];
        Ok(OptEval {
            objective: a * a + 100.0 * b * b,
            grad_objective: vec![-2.0 * a - 400.0 * x[0] * b, 200.0 * b],
            constraints: vec![],
            grad_constraints: vec![],
            feasible_hard: true,
        })
    })
    .expect("rosenbrock");
    assert!(res.converged, "{res:?}");
    assert!((res.x[0] - 1.0).abs() < 1e-4, "x={:?}", res.x);
    assert!((res.x[1] - 1.0).abs() < 1e-4, "x={:?}", res.x);
}

#[test]
fn solves_constrained_quadratic_with_grid_snap() {
    // min (x-1)^2 + (y-1)^2 s.t. x + y <= 1.0 -> exact optimum (0.5, 0.5)
    let vars = vec![
        OptVariable {
            name: "w_um".into(),
            initial: 0.1,
            lower: 0.0,
            upper: 2.0,
            grid_step: Some(0.005),
            scale: Some(1.0),
        },
        OptVariable {
            name: "s_um".into(),
            initial: 0.2,
            lower: 0.0,
            upper: 2.0,
            grid_step: Some(0.005),
            scale: Some(1.0),
        },
    ];
    let cfg = OptConfig {
        max_inner_iters: 200,
        ..OptConfig::default()
    };
    let res = minimize_augmented_lagrangian(&vars, &cfg, |x| {
        Ok(OptEval {
            objective: (x[0] - 1.0).powi(2) + (x[1] - 1.0).powi(2),
            grad_objective: vec![2.0 * (x[0] - 1.0), 2.0 * (x[1] - 1.0)],
            constraints: vec![x[0] + x[1] - 1.0],
            grad_constraints: vec![vec![1.0, 1.0]],
            feasible_hard: true,
        })
    })
    .expect("constrained quad");
    assert!(res.max_violation <= 1e-4, "{res:?}");
    assert!((res.x[0] - 0.5).abs() < 0.01, "x={:?}", res.x);
    assert!((res.x[1] - 0.5).abs() < 0.01, "x={:?}", res.x);
}

#[test]
fn minimizes_28ghz_l_match_reflection() {
    // Match RL = 12.5 ohm (PA optimum load) to Z0 = 50 ohm at 28 GHz via shunt C + series L
    // wait: RL < Z0 -> series L near RL, shunt C near Z0.
    // Zin = 1 / (j*w*C + 1/(RL + j*w*L)). Exact analytic:
    // Q = sqrt(50/12.5 - 1) = sqrt(3)
    // L = Q * RL / w, C = Q / (w * 50)
    let w = 2.0 * std::f64::consts::PI * 28.0e9;
    let rl = 12.5_f64;
    let z0 = 50.0_f64;
    let q = (z0 / rl - 1.0).sqrt();
    let l_exact = q * rl / w;
    let c_exact = q / (w * z0);

    let eval_s11_sq = |l: f64, c: f64| -> f64 {
        let xr = rl;
        let xi = w * l;
        let denom = xr * xr + xi * xi;
        let gr = xr / denom;
        let gi = -xi / denom + w * c;
        // S11 = (Y0 - Yin) / (Y0 + Yin), Y0 = 1/z0
        let y0 = 1.0 / z0;
        let nr = y0 - gr;
        let ni = -gi;
        let dr = y0 + gr;
        let di = gi;
        (nr * nr + ni * ni) / (dr * dr + di * di)
    };

    let vars = vec![
        OptVariable {
            name: "L".into(),
            initial: l_exact * 0.7,
            lower: l_exact * 0.2,
            upper: l_exact * 2.0,
            grid_step: None,
            scale: Some(l_exact),
        },
        OptVariable {
            name: "C".into(),
            initial: c_exact * 1.4,
            lower: c_exact * 0.2,
            upper: c_exact * 2.0,
            grid_step: None,
            scale: Some(c_exact),
        },
    ];
    let cfg = OptConfig {
        max_inner_iters: 200,
        ..OptConfig::default()
    };
    let res = minimize_augmented_lagrangian(&vars, &cfg, |x| {
        let f = eval_s11_sq(x[0], x[1]);
        let dl = l_exact * 1e-6;
        let dc = c_exact * 1e-6;
        let g0 = (eval_s11_sq(x[0] + dl, x[1]) - eval_s11_sq(x[0] - dl, x[1])) / (2.0 * dl);
        let g1 = (eval_s11_sq(x[0], x[1] + dc) - eval_s11_sq(x[0], x[1] - dc)) / (2.0 * dc);
        Ok(OptEval {
            objective: f,
            grad_objective: vec![g0, g1],
            constraints: vec![],
            grad_constraints: vec![],
            feasible_hard: true,
        })
    })
    .expect("l-match opt");
    assert!(res.objective < 1e-8, "S11^2 = {}", res.objective);
    assert!((res.x[0] - l_exact).abs() / l_exact < 1e-3);
    assert!((res.x[1] - c_exact).abs() / c_exact < 1e-3);
}

#[test]
fn builds_reviewable_rschem_and_rlayout_edit_batches() {
    assert_eq!(format_si(7.5e-6), "7.5u");
    assert_eq!(format_si(150.0e-15), "150f");
    assert_eq!(format_si(0.25e-9), "250p");

    let specs = vec![
        RfOptVarSpec {
            var: OptVariable {
                name: "ld_w".into(),
                initial: 6.0e-6,
                lower: 3.0e-6,
                upper: 15.0e-6,
                grid_step: Some(5.0e-9),
                scale: Some(1.0e-6),
            },
            bindings: vec![
                OptVarBinding::SchematicParam {
                    refdes: "L_d".into(),
                    key: "w".into(),
                    unit_scale: 1.0,
                },
                OptVarBinding::LayoutPcellParam {
                    cell: "PA_TOP".into(),
                    uid: "I_LD".into(),
                    param: "w".into(),
                    unit_scale: 1.0,
                },
            ],
        },
        RfOptVarSpec {
            var: OptVariable {
                name: "ld_s".into(),
                initial: 3.0e-6,
                lower: 2.0e-6,
                upper: 10.0e-6,
                grid_step: Some(5.0e-9),
                scale: Some(1.0e-6),
            },
            bindings: vec![OptVarBinding::LayoutPcellParam {
                cell: "PA_TOP".into(),
                uid: "I_LD".into(),
                param: "s".into(),
                unit_scale: 1.0,
            }],
        },
    ];
    let vals = [7.5e-6, 3.25e-6];
    let sb = build_rschem_param_batch(Some("sha256:aaa"), &specs, &vals);
    assert_eq!(sb["schema"], "rustschem.edit.v1");
    assert_eq!(sb["base_rev"], "sha256:aaa");
    assert_eq!(sb["ops"][0]["value"], "7.5u");

    let lb = build_rlayout_pcell_batch(Some("sha256:bbb"), &specs, &vals);
    assert_eq!(lb["schema"], "rustlayout.edit.v1");
    assert_eq!(lb["ops"].as_array().unwrap().len(), 1);
    assert_eq!(lb["ops"][0]["params"]["w"], "7.5u");
    assert_eq!(lb["ops"][0]["params"]["s"], "3.25u");
}

#[test]
fn ds_to_dy_matches_central_fd_on_2port_and_4port() {
    for n in [2usize, 4usize] {
        let mut s = Vec::with_capacity(n * n);
        let mut ds = Vec::with_capacity(n * n);
        for i in 0..n {
            for j in 0..n {
                let k = (i * n + j + 1) as f64;
                s.push(ComplexGrad {
                    re: 0.11 * (k * 0.7).sin() + if i == j { 0.18 } else { 0.0 },
                    im: 0.14 * (k * 1.1).cos(),
                });
                ds.push(ComplexGrad {
                    re: -0.35 * (k * 0.9).cos(),
                    im: 0.27 * (k * 0.5).sin(),
                });
            }
        }
        let z0 = 50.0;
        let h = 1.0e-6;
        let sp: Vec<ComplexGrad> = s
            .iter()
            .zip(ds.iter())
            .map(|(a, b)| ComplexGrad {
                re: a.re + h * b.re,
                im: a.im + h * b.im,
            })
            .collect();
        let sm: Vec<ComplexGrad> = s
            .iter()
            .zip(ds.iter())
            .map(|(a, b)| ComplexGrad {
                re: a.re - h * b.re,
                im: a.im - h * b.im,
            })
            .collect();
        let yp = s_to_y(n, &sp, z0).unwrap();
        let ym = s_to_y(n, &sm, z0).unwrap();
        let dy_analytic = ds_to_dy(n, &s, &ds, z0).unwrap();
        let mut max_err = 0.0_f64;
        for ((a, p), m) in dy_analytic.iter().zip(yp.iter()).zip(ym.iter()) {
            let fd_re = (p.re - m.re) / (2.0 * h);
            let fd_im = (p.im - m.im) / (2.0 * h);
            max_err = max_err.max((a.re - fd_re).hypot(a.im - fd_im));
        }
        assert!(max_err < 1.0e-10, "n={n} max_err={max_err}");
    }
}

#[test]
fn parses_rustems_adjoint_output_and_contracts_gradient() {
    let envelope = json!({
        "schema": "rusteda.v1",
        "ok": true,
        "payload": {
            "gradients": [
                {
                    "name": "IND__w__t0",
                    "per_freq": [
                        { "freq_hz": 28.0e9, "ds_dp": [{ "re": 1.5, "im": -0.5 }] }
                    ]
                }
            ]
        }
    });
    let parsed = parse_rustems_adjoint_output(&envelope).expect("parse envelope");
    assert_eq!(parsed["IND__w__t0"].len(), 1);
    assert!((parsed["IND__w__t0"][0].ds_dp[0].re - 1.5).abs() < 1e-15);

    let raw_arr = envelope["payload"]["gradients"].clone();
    assert_eq!(
        parsed,
        parse_rustems_adjoint_output(&raw_arr).expect("parse array")
    );

    let g = contract_real_gradient(
        &[ComplexGrad { re: 2.0, im: 3.0 }],
        &[ComplexGrad { re: 4.0, im: -1.0 }],
    )
    .unwrap();
    assert!((g - 5.0).abs() < 1e-15);
}

#[test]
fn parses_rustspice_adjoint_docs_and_contracts_interpolated_hb_em() {
    use super::oracle::{
        EmBlockSample, contract_hb_em_gradient, contract_sp_em_gradient, parse_hb_adjoint_json,
        parse_sp_metric_adjoints_json,
    };
    let hb_raw = json!({
        "schema": "rustspice.hb-adjoint.v1",
        "tones_hz": [28.0e9],
        "solver_mode": "direct",
        "factorizations": 1,
        "adjoint_solves": 2,
        "metrics": {
            "pae_pct": {
                "value": 31.2,
                "d_params": { "Vb1.dc": 120.5 },
                "d_em_y": [{
                    "name": "Yld",
                    "block_ports": 1,
                    "harmonics": [
                        { "index": 0, "orders": [0], "freq_hz": 0.0, "d_phi_dy": [[4.0, 99.0]] },
                        { "index": 1, "orders": [1], "freq_hz": 28.0e9, "d_phi_dy": [[10.0, -5.0]] }
                    ]
                }]
            }
        }
    })
    .to_string();
    let hb = parse_hb_adjoint_json(&hb_raw).expect("parse hb");
    assert_eq!(hb.factorizations, 1);
    let pae = &hb.metrics["pae_pct"];
    let samples = vec![
        EmBlockSample {
            freq_hz: 10.0e9,
            s: vec![ComplexGrad { re: 0.2, im: 0.1 }],
            ds_dp: vec![ComplexGrad { re: 0.3, im: -0.2 }],
        },
        EmBlockSample {
            freq_hz: 40.0e9,
            s: vec![ComplexGrad { re: 0.4, im: -0.1 }],
            ds_dp: vec![ComplexGrad { re: -0.1, im: 0.5 }],
        },
    ];
    let g_hb = contract_hb_em_gradient(&pae.d_em_y[0], 50.0, &samples).expect("contract hb");
    let h = 1e-6;
    let eval_phi = |delta: f64| -> f64 {
        let shift = |idx: usize| -> ComplexGrad {
            let s = ComplexGrad {
                re: samples[idx].s[0].re + delta * samples[idx].ds_dp[0].re,
                im: samples[idx].s[0].im + delta * samples[idx].ds_dp[0].im,
            };
            s_to_y(1, &[s], 50.0).unwrap()[0]
        };
        let y0 = shift(0);
        let y1 = shift(1);
        let alpha = (28.0e9 - 10.0e9) / (40.0e9 - 10.0e9);
        let y28 = ComplexGrad {
            re: y0.re + alpha * (y1.re - y0.re),
            im: y0.im + alpha * (y1.im - y0.im),
        };
        // DC clamps to y0 and uses symmetric real part only (ignores imaginary 99.0 weight).
        4.0 * y0.re + 10.0 * y28.re - 5.0 * y28.im
    };
    let fd = (eval_phi(h) - eval_phi(-h)) / (2.0 * h);
    assert!((g_hb - fd).abs() <= 1e-10, "g_hb={g_hb} fd={fd}");

    let sp_raw = json!({
        "metric_adjoints": {
            "frequencies": [{
                "freq_hz": 28.0e9,
                "metrics": {
                    "nf_db": {
                        "value": 2.4,
                        "d_phi_dp": { "Vb1.dc": -1.5 },
                        "d_phi_dy": [{ "name": "Yld", "block_ports": 1, "d_phi_dy": [[10.0, -5.0]] }]
                    }
                }
            }]
        }
    })
    .to_string();
    let sp = parse_sp_metric_adjoints_json(&sp_raw).expect("parse sp");
    let g_sp = contract_sp_em_gradient(
        &sp.frequencies[0].metrics["nf_db"].d_phi_dy[0],
        50.0,
        &samples,
        28.0e9,
    )
    .expect("contract sp");
    let dy0 = ds_to_dy(1, &samples[0].s, &samples[0].ds_dp, 50.0).unwrap()[0];
    assert!(((g_hb - 4.0 * dy0.re) - g_sp).abs() <= 1e-14);
}

#[test]
fn inner_tol_does_not_stall_when_initial_point_is_feasible() {
    let vars = vec![OptVariable {
        name: "x".into(),
        initial: 0.15,
        lower: -1.0,
        upper: 1.0,
        scale: Some(1.0),
        grid_step: None,
    }];
    let cfg = OptConfig {
        max_outer_iters: 3,
        max_inner_iters: 12,
        grad_tol: 2.0e-2,
        constraint_tol: 2.0e-2,
        ..OptConfig::default()
    };
    let res = minimize_augmented_lagrangian(&vars, &cfg, |x| {
        Ok(OptEval {
            objective: 0.5 * x[0] * x[0],
            grad_objective: vec![x[0]],
            constraints: vec![x[0] - 0.5], // strictly feasible at x = 0.15
            grad_constraints: vec![vec![1.0]],
            feasible_hard: true,
        })
    })
    .expect("opt");
    assert!(res.converged, "expected convergence, got {res:?}");
    assert!(res.x[0].abs() <= 2.0e-2, "x={}", res.x[0]);
    assert!(res.evaluations > 1);
}
