// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Parsers, EM-to-circuit real-coordinate gradient contractors, and built-in `RustSpice`
//! `--sp-adjoint` / `--hb-adjoint-json` oracle for `rusteda flow rf-opt`.
#![forbid(unsafe_code)]

use crate::{
    design_flow::native_process,
    process::ProcessLimits,
    rf_opt::{OptEval, OptVariable, contract_real_gradient, ds_to_dy},
};
use rusteda_rf_contract::ComplexGrad;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Schema tag emitted by `rustspice run --hb-adjoint-json`.
pub const RUSTSPICE_HB_ADJOINT_SCHEMA: &str = "rustspice.hb-adjoint.v1";

/// One harmonic block entry inside `rustspice.hb-adjoint.v1`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HbAdjointHarmonic {
    pub index: usize,
    #[serde(default)]
    pub orders: Vec<i32>,
    pub freq_hz: f64,
    /// Row-major `n x n` real-coordinate partial derivatives `[∂Φ/∂Re(Y_ab), ∂Φ/∂Im(Y_ab)]`.
    pub d_phi_dy: Vec<[f64; 2]>,
}

/// Per-EM-block sensitivities for one HB metric.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HbAdjointEmBlock {
    pub name: String,
    pub block_ports: usize,
    #[serde(default)]
    pub harmonics: Vec<HbAdjointHarmonic>,
}

/// Optional peak metadata for `vce_pk` / `vds_pk` / `max_dt_k`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HbPeakInfo {
    #[serde(default)]
    pub device: Option<String>,
    #[serde(default)]
    pub sample_index: Option<usize>,
    #[serde(default)]
    pub tied_peak: bool,
}

/// One metric entry inside `rustspice.hb-adjoint.v1`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HbAdjointMetric {
    pub value: f64,
    #[serde(default)]
    pub d_params: BTreeMap<String, f64>,
    #[serde(default)]
    pub d_em_y: Vec<HbAdjointEmBlock>,
    #[serde(default)]
    pub peak_info: Option<HbPeakInfo>,
}

/// Parsed `rustspice.hb-adjoint.v1` document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HbAdjointDoc {
    pub schema: String,
    #[serde(default)]
    pub tones_hz: Vec<f64>,
    #[serde(default)]
    pub solver_mode: String,
    #[serde(default)]
    pub factorizations: usize,
    #[serde(default)]
    pub adjoint_solves: usize,
    #[serde(default)]
    pub metrics: BTreeMap<String, HbAdjointMetric>,
}

/// Per-EM-block sensitivity entry inside `RustSpice` `--sp-adjoint` `metric_adjoints`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpAdjointEmBlock {
    pub name: String,
    pub block_ports: usize,
    pub d_phi_dy: Vec<[f64; 2]>,
}

/// One scalar metric inside `metric_adjoints.frequencies[i].metrics`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpAdjointMetric {
    pub value: f64,
    #[serde(default)]
    pub d_phi_dp: BTreeMap<String, f64>,
    #[serde(default)]
    pub d_phi_dy: Vec<SpAdjointEmBlock>,
}

/// One frequency row inside `metric_adjoints.frequencies`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpMetricAdjointFreq {
    pub freq_hz: f64,
    #[serde(default)]
    pub metrics: BTreeMap<String, SpAdjointMetric>,
}

/// Parsed `metric_adjoints` section from `rustspice run --sp-adjoint --sp-json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpMetricAdjointsDoc {
    #[serde(default)]
    pub frequencies: Vec<SpMetricAdjointFreq>,
}

/// One frequency sample of an EM block's `S` matrix and `dS/dp` sensitivity (row-major `n x n`).
#[derive(Clone, Debug, PartialEq)]
pub struct EmBlockSample {
    pub freq_hz: f64,
    pub s: Vec<ComplexGrad>,
    pub ds_dp: Vec<ComplexGrad>,
}

/// Parses a `rustspice.hb-adjoint.v1` JSON document and validates its schema tag.
pub fn parse_hb_adjoint_json(raw: &str) -> Result<HbAdjointDoc, String> {
    let doc: HbAdjointDoc =
        serde_json::from_str(raw).map_err(|e| format!("invalid hb-adjoint JSON: {e}"))?;
    if doc.schema != RUSTSPICE_HB_ADJOINT_SCHEMA {
        return Err(format!(
            "expected `{RUSTSPICE_HB_ADJOINT_SCHEMA}`, got `{}`",
            doc.schema
        ));
    }
    Ok(doc)
}

/// Parses the `metric_adjoints` block from a `rustspice run --sp-adjoint --sp-json` file.
pub fn parse_sp_metric_adjoints_json(raw: &str) -> Result<SpMetricAdjointsDoc, String> {
    let val: Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid sp-json document: {e}"))?;
    let node = val
        .get("metric_adjoints")
        .ok_or_else(|| "sp-json is missing `metric_adjoints` (pass `--sp-adjoint`)".to_owned())?;
    serde_json::from_value(node.clone())
        .map_err(|e| format!("invalid `metric_adjoints` payload: {e}"))
}

fn pairs_to_complex(pairs: &[[f64; 2]]) -> Vec<ComplexGrad> {
    pairs
        .iter()
        .map(|p| ComplexGrad { re: p[0], im: p[1] })
        .collect()
}

/// Computes `dY/dp` interpolated linearly in frequency (with endpoint clamping) from sorted EM
/// samples `samples`, matching `RustSpice`'s Touchstone linear-Y interpolation contract.
pub fn interpolated_dy_dp(
    num_ports: usize,
    z0_ohm: f64,
    samples: &[EmBlockSample],
    freq_hz: f64,
) -> Result<Vec<ComplexGrad>, String> {
    if samples.is_empty() {
        return Err("EM block sample list is empty".into());
    }
    let dy_at = |idx: usize| -> Result<Vec<ComplexGrad>, String> {
        let s = &samples[idx];
        ds_to_dy(num_ports, &s.s, &s.ds_dp, z0_ohm)
    };
    if freq_hz <= samples[0].freq_hz || samples.len() == 1 {
        return dy_at(0);
    }
    let last = samples.len() - 1;
    if freq_hz >= samples[last].freq_hz {
        return dy_at(last);
    }
    let mut lo = 0usize;
    let mut hi = last;
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if samples[mid].freq_hz <= freq_hz {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let f0 = samples[lo].freq_hz;
    let f1 = samples[hi].freq_hz;
    let alpha = if (f1 - f0).abs() > 0.0 {
        (freq_hz - f0) / (f1 - f0)
    } else {
        0.0
    };
    let dy0 = dy_at(lo)?;
    let dy1 = dy_at(hi)?;
    Ok(dy0
        .into_iter()
        .zip(dy1)
        .map(|(a, b)| ComplexGrad {
            re: a.re + alpha * (b.re - a.re),
            im: a.im + alpha * (b.im - a.im),
        })
        .collect())
}

/// Contracts one HB metric's `d_em_y` sensitivities for `block` across all harmonics against
/// sorted `(freq_hz, S, dS/dp)` samples of that EM block.
pub fn contract_hb_em_gradient(
    block: &HbAdjointEmBlock,
    z0_ohm: f64,
    samples: &[EmBlockSample],
) -> Result<f64, String> {
    let n = block.block_ports;
    let mut total = 0.0_f64;
    for h in &block.harmonics {
        let mut dy = interpolated_dy_dp(n, z0_ohm, samples, h.freq_hz)?;
        if h.freq_hz == 0.0 {
            // HB DC bin uses the symmetric real part of the DC conductance.
            let mut sym = vec![ComplexGrad::default(); n * n];
            for r in 0..n {
                for c in 0..n {
                    sym[r * n + c] = ComplexGrad {
                        re: 0.5 * (dy[r * n + c].re + dy[c * n + r].re),
                        im: 0.0,
                    };
                }
            }
            dy = sym;
        }
        let g = pairs_to_complex(&h.d_phi_dy);
        total += contract_real_gradient(&g, &dy)?;
    }
    Ok(total)
}

/// Contracts one SP metric's `d_phi_dy` block sensitivity at `freq_hz` against sorted EM samples.
pub fn contract_sp_em_gradient(
    block: &SpAdjointEmBlock,
    z0_ohm: f64,
    samples: &[EmBlockSample],
    freq_hz: f64,
) -> Result<f64, String> {
    let dy = interpolated_dy_dp(block.block_ports, z0_ohm, samples, freq_hz)?;
    let g = pairs_to_complex(&block.d_phi_dy);
    contract_real_gradient(&g, &dy)
}

/// Analysis source feeding a built-in [`NativeSpiceOracleSpec`] term.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricSource {
    Hb,
    Sp,
}

/// Optimization sense of one weighted objective term.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptSense {
    Minimize,
    Maximize,
}

/// Inequality operator (`metric <= limit` or `metric >= limit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConstraintOp {
    Le,
    Ge,
}

/// Weighted objective contribution evaluated from `RustSpice` adjoint outputs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricTerm {
    pub source: MetricSource,
    pub metric: String,
    #[serde(default = "default_minimize")]
    pub sense: OptSense,
    #[serde(default = "default_one")]
    pub weight: f64,
}

/// Smooth inequality constraint evaluated from `RustSpice` adjoint outputs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricConstraint {
    pub source: MetricSource,
    pub metric: String,
    pub op: ConstraintOp,
    pub limit: f64,
    #[serde(default = "default_one")]
    pub scale: f64,
}

/// Mapping from an optimizer variable `x_i` to a `RustSpice` `--adjoint-params` `DEV.PARAM`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScaledSpiceParam {
    pub param: String,
    #[serde(default = "default_one")]
    pub scale: f64,
}

const fn default_minimize() -> OptSense {
    OptSense::Minimize
}
const fn default_one() -> f64 {
    1.0
}
const fn default_threads() -> usize {
    4
}

/// Built-in `RustSpice` `--hb-adjoint-json` / `--sp-adjoint` oracle so `rusteda flow rf-opt` can
/// run pure-Rust gradient-based RF/PA circuit co-optimization without an external wrapper script.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeSpiceOracleSpec {
    /// SPICE deck template containing `{{var_name}}` placeholders for `.hb` evaluation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hb_deck_template: Option<PathBuf>,
    /// Optional SPICE deck template containing `{{var_name}}` placeholders for `.sp` evaluation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sp_deck_template: Option<PathBuf>,
    /// Target `.sp` frequency in Hz (selects nearest `.sp` sample; defaults to index 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sp_freq_hz: Option<f64>,
    pub objectives: Vec<MetricTerm>,
    #[serde(default)]
    pub constraints: Vec<MetricConstraint>,
    /// Maps each optimizer variable name to one or more `(DEV.PARAM, scale)` entries.
    pub param_map: BTreeMap<String, Vec<ScaledSpiceParam>>,
    #[serde(default = "default_threads")]
    pub threads: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hb_gmres_threshold: Option<usize>,
    #[serde(default)]
    pub hb_peaks: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soa_pdk: Option<String>,
    #[serde(default)]
    pub strict_soa: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_pairs: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rustspice_bin: Option<PathBuf>,
}

fn resolve_rustspice(spec: &NativeSpiceOracleSpec) -> PathBuf {
    if let Some(p) = &spec.rustspice_bin {
        return p.clone();
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|d| d.join("apps/Cargo.toml").is_file())
        .map(|r| r.join(".work/target/RustSpice/release/rustspice"))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("rustspice"))
}

fn render_template(template: &str, vars: &[OptVariable], x: &[f64]) -> String {
    let mut out = template.to_owned();
    for (v, &val) in vars.iter().zip(x.iter()) {
        out = out.replace(&format!("{{{{{}}}}}", v.name), &format!("{val:.15e}"));
    }
    out
}

fn lookup_case_insensitive(map: &BTreeMap<String, f64>, key: &str) -> Result<f64, String> {
    if let Some(&v) = map.get(key) {
        return Ok(v);
    }
    map.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, &v)| v)
        .ok_or_else(|| format!("missing adjoint derivative for parameter `{key}`"))
}

/// Evaluates [`NativeSpiceOracleSpec`] at iterate `x` using fresh `rustspice run` subprocesses.
pub fn eval_native_spice_oracle(
    spec: &NativeSpiceOracleSpec,
    vars: &[OptVariable],
    x: &[f64],
    eval_dir: &Path,
    seq: usize,
) -> Result<OptEval, String> {
    let mappings = vars
        .iter()
        .map(|var| {
            spec.param_map
                .get(&var.name)
                .filter(|v| !v.is_empty())
                .ok_or_else(|| {
                    format!(
                        "missing or empty param_map for optimization variable `{}`",
                        var.name
                    )
                })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let bin = resolve_rustspice(spec);
    let mut all_params: Vec<String> = Vec::new();
    for entries in spec.param_map.values() {
        for e in entries {
            if !all_params.iter().any(|p| p.eq_ignore_ascii_case(&e.param)) {
                all_params.push(e.param.clone());
            }
        }
    }
    let param_csv = all_params.join(",");
    let limits = ProcessLimits {
        timeout_secs: 600,
        memory_mib: 32_768,
        max_log_bytes: 16 * 1024 * 1024,
    };
    let infeasible = || {
        Ok(OptEval {
            objective: f64::INFINITY,
            grad_objective: vec![0.0; vars.len()],
            constraints: vec![],
            grad_constraints: vec![],
            feasible_hard: false,
        })
    };

    let hb_doc = if let Some(tpl_path) = &spec.hb_deck_template {
        let tpl = fs::read_to_string(tpl_path)
            .map_err(|e| format!("read hb_deck_template {}: {e}", tpl_path.display()))?;
        let deck = eval_dir.join(format!("eval_{seq:04}_hb.sp"));
        let hb_json = eval_dir.join(format!("eval_{seq:04}_hb.json"));
        let adj_json = eval_dir.join(format!("eval_{seq:04}_hb_adj.json"));
        let log_dir = eval_dir.join(format!("eval_{seq:04}_hb_log"));
        let _ = fs::remove_dir_all(&log_dir);
        fs::write(&deck, render_template(&tpl, vars, x))
            .map_err(|e| format!("write hb deck: {e}"))?;
        let mut args = vec![
            "run".into(),
            deck.display().to_string(),
            "--threads".into(),
            spec.threads.max(1).to_string(),
            "--hb-json".into(),
            hb_json.display().to_string(),
            "--hb-adjoint-json".into(),
            adj_json.display().to_string(),
        ];
        if !param_csv.is_empty() {
            args.extend(["--adjoint-params".into(), param_csv.clone()]);
        }
        if let Some(th) = spec.hb_gmres_threshold {
            args.extend(["--hb-gmres-threshold".into(), th.to_string()]);
        }
        if !spec.hb_peaks.is_empty() {
            args.extend(["--hb-adjoint-peak".into(), spec.hb_peaks.join(",")]);
        }
        if let Some(pdk) = &spec.soa_pdk {
            args.extend(["--soa-pdk".into(), pdk.clone()]);
        }
        if spec.strict_soa {
            args.push("--strict-soa".into());
        }
        let rc = native_process::run(&bin, &args, eval_dir, &log_dir, &limits, true)
            .map_err(|e| format!("rustspice hb failed: {}", e.message))?;
        if !rc.success() || !adj_json.is_file() {
            return infeasible();
        }
        let raw = fs::read_to_string(&adj_json).map_err(|e| format!("read hb adj: {e}"))?;
        Some(parse_hb_adjoint_json(&raw)?)
    } else {
        None
    };

    let sp_row = if let Some(tpl_path) = &spec.sp_deck_template {
        let tpl = fs::read_to_string(tpl_path)
            .map_err(|e| format!("read sp_deck_template {}: {e}", tpl_path.display()))?;
        let deck = eval_dir.join(format!("eval_{seq:04}_sp.sp"));
        let sp_json = eval_dir.join(format!("eval_{seq:04}_sp.json"));
        let log_dir = eval_dir.join(format!("eval_{seq:04}_sp_log"));
        let _ = fs::remove_dir_all(&log_dir);
        fs::write(&deck, render_template(&tpl, vars, x))
            .map_err(|e| format!("write sp deck: {e}"))?;
        let mut args = vec![
            "run".into(),
            deck.display().to_string(),
            "--threads".into(),
            spec.threads.max(1).to_string(),
            "--sp-adjoint".into(),
            "--sp-json".into(),
            sp_json.display().to_string(),
        ];
        if !param_csv.is_empty() {
            args.extend(["--adjoint-params".into(), param_csv]);
        }
        if let Some(dp) = &spec.diff_pairs {
            args.extend(["--diff-pairs".into(), dp.clone()]);
        }
        let rc = native_process::run(&bin, &args, eval_dir, &log_dir, &limits, true)
            .map_err(|e| format!("rustspice sp failed: {}", e.message))?;
        if !rc.success() || !sp_json.is_file() {
            return infeasible();
        }
        let raw = fs::read_to_string(&sp_json).map_err(|e| format!("read sp json: {e}"))?;
        let doc = parse_sp_metric_adjoints_json(&raw)?;
        let row = if let Some(target_f) = spec.sp_freq_hz {
            doc.frequencies.into_iter().min_by(|a, b| {
                (a.freq_hz - target_f)
                    .abs()
                    .total_cmp(&(b.freq_hz - target_f).abs())
            })
        } else {
            doc.frequencies.into_iter().next()
        }
        .ok_or_else(|| "sp-json contained no frequency entries".to_owned())?;
        Some(row)
    } else {
        None
    };

    let fetch = |src: MetricSource, metric: &str| -> Result<(f64, Vec<f64>), String> {
        let (val, map) = match src {
            MetricSource::Hb => {
                let doc = hb_doc
                    .as_ref()
                    .ok_or_else(|| format!("metric `{metric}` needs `hb_deck_template`"))?;
                let m = doc
                    .metrics
                    .get(metric)
                    .ok_or_else(|| format!("HB adjoint missing metric `{metric}`"))?;
                (m.value, &m.d_params)
            }
            MetricSource::Sp => {
                let row = sp_row
                    .as_ref()
                    .ok_or_else(|| format!("metric `{metric}` needs `sp_deck_template`"))?;
                let m = row
                    .metrics
                    .get(metric)
                    .ok_or_else(|| format!("SP adjoint missing metric `{metric}`"))?;
                (m.value, &m.d_phi_dp)
            }
        };
        let grad = mappings
            .iter()
            .map(|entries| {
                entries
                    .iter()
                    .map(|e| lookup_case_insensitive(map, &e.param).map(|d| e.scale * d))
                    .sum()
            })
            .collect::<Result<Vec<f64>, String>>()?;
        Ok((val, grad))
    };

    let mut objective = 0.0_f64;
    let mut grad_objective = vec![0.0_f64; vars.len()];
    for term in &spec.objectives {
        let (v, g) = fetch(term.source, &term.metric)?;
        let sign = match term.sense {
            OptSense::Minimize => 1.0,
            OptSense::Maximize => -1.0,
        };
        let factor = sign * term.weight;
        objective += factor * v;
        for i in 0..vars.len() {
            grad_objective[i] += factor * g[i];
        }
    }

    let mut constraints = Vec::with_capacity(spec.constraints.len());
    let mut grad_constraints = Vec::with_capacity(spec.constraints.len());
    for c in &spec.constraints {
        let (v, g) = fetch(c.source, &c.metric)?;
        let inv = if c.scale.is_finite() && c.scale > 0.0 {
            1.0 / c.scale
        } else {
            1.0
        };
        let (cv, sign) = match c.op {
            ConstraintOp::Le => ((v - c.limit) * inv, inv),
            ConstraintOp::Ge => ((c.limit - v) * inv, -inv),
        };
        constraints.push(cv);
        grad_constraints.push(g.into_iter().map(|d| sign * d).collect());
    }

    let feasible_hard = objective.is_finite()
        && grad_objective.iter().all(|v| v.is_finite())
        && constraints.iter().all(|v| v.is_finite())
        && grad_constraints
            .iter()
            .flatten()
            .all(|v: &f64| v.is_finite());
    Ok(OptEval {
        objective,
        grad_objective,
        constraints,
        grad_constraints,
        feasible_hard,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rejects_unmapped_optimization_variables_before_launch() {
        let var = OptVariable {
            name: "width".into(),
            initial: 1.0,
            lower: 0.0,
            upper: 2.0,
            scale: None,
            grid_step: None,
        };
        for param_map in [json!({}), json!({"width":[]})] {
            let spec =
                serde_json::from_value(json!({"param_map":param_map, "objectives":[]})).unwrap();
            let error = eval_native_spice_oracle(
                &spec,
                std::slice::from_ref(&var),
                &[1.0],
                Path::new("."),
                0,
            )
            .unwrap_err();
            assert!(error.contains("param_map") && error.contains("width"));
        }
    }
}
