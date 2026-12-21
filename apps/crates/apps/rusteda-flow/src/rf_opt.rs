// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Pure-Rust deterministic bounded projected L-BFGS + augmented-Lagrangian optimizer for
//! differentiable RFIC schematic/layout/EM co-optimization (`rusteda flow rf-opt`).
//!
//! Minimizes `f(x)` subject to box bounds `lo_i <= x_i <= hi_i` and smooth inequality
//! constraints `g_j(x) <= 0` (e.g. `1.1 - K(x) <= 0`, `S11_dB(x) + 10 <= 0`,
//! `Vce_pk(x) - 0.9 * BVceo <= 0`, `dt(x) - 85 <= 0`). Optional manufacturing-grid snapping
//! (`grid_snap_i > 0`) projects accepted iterates onto exact layout grid increments.
#![forbid(unsafe_code)]

use crate::{
    design_flow::native_process,
    error::{Error, Result as FlowResult},
    process::ProcessLimits,
};
use rusteda_rf_contract::{ComplexGrad, PcellFreqGradient};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub mod oracle;

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

/// Box-bound variable specification for [`minimize_augmented_lagrangian`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptVariable {
    pub name: String,
    pub initial: f64,
    pub lower: f64,
    pub upper: f64,
    /// Optional positive grid step in variable units (e.g. `5e-9` m for 5 nm DBU). `None` or `<= 0`
    /// disables snapping during inner steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid_step: Option<f64>,
    /// Positive scale factor normalizing the variable to `O(1)` inside L-BFGS (defaults to
    /// `(upper - lower).max(1.0)` when `None`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
}

impl OptVariable {
    fn eff_scale(&self) -> f64 {
        let raw = self
            .scale
            .unwrap_or_else(|| (self.upper - self.lower).abs());
        if raw.is_finite() && raw > 0.0 {
            raw
        } else {
            1.0
        }
    }

    fn clamp(&self, v: f64) -> f64 {
        v.clamp(self.lower, self.upper)
    }

    fn snap(&self, v: f64) -> f64 {
        let c = self.clamp(v);
        match self.grid_step {
            Some(step) if step.is_finite() && step > 0.0 => {
                let snapped = (c / step).round() * step;
                if snapped >= self.lower && snapped <= self.upper {
                    snapped
                } else {
                    c
                }
            }
            _ => c,
        }
    }
}

/// Evaluation returned by the objective/constraint oracle at iterate `x`.
#[derive(Clone, Debug, PartialEq)]
pub struct OptEval {
    /// Scalar objective `f(x)` to minimize.
    pub objective: f64,
    /// Gradient `df/dx` (length `n`).
    pub grad_objective: Vec<f64>,
    /// Inequality constraint values `g_j(x)` (feasible iff `g_j(x) <= 0`).
    pub constraints: Vec<f64>,
    /// Constraint gradients `dg_j/dx` (outer length `m`, each inner length `n`).
    pub grad_constraints: Vec<Vec<f64>>,
    /// Hard feasibility flag (e.g. DRC clean / solver converged). When `false`, the line search
    /// rejects the trial point and backtracks.
    pub feasible_hard: bool,
}

/// Configuration for [`minimize_augmented_lagrangian`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OptConfig {
    pub memory: usize,
    pub max_outer_iters: usize,
    pub max_inner_iters: usize,
    pub grad_tol: f64,
    pub constraint_tol: f64,
    pub initial_rho: f64,
    pub rho_growth: f64,
    pub max_rho: f64,
    pub armijo_c1: f64,
    pub max_line_search: usize,
    pub snap_final: bool,
}

impl Default for OptConfig {
    fn default() -> Self {
        Self {
            memory: 7,
            max_outer_iters: 12,
            max_inner_iters: 40,
            grad_tol: 1.0e-6,
            constraint_tol: 1.0e-4,
            initial_rho: 10.0,
            rho_growth: 4.0,
            max_rho: 1.0e8,
            armijo_c1: 1.0e-4,
            max_line_search: 20,
            snap_final: true,
        }
    }
}

/// One trace entry recorded per accepted outer iteration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptTraceEntry {
    pub outer_iter: usize,
    pub inner_iters: usize,
    pub objective: f64,
    pub max_violation: f64,
    pub projected_grad_norm: f64,
    pub rho: f64,
}

/// Result returned by [`minimize_augmented_lagrangian`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptResult {
    pub converged: bool,
    pub x: Vec<f64>,
    pub objective: f64,
    pub constraints: Vec<f64>,
    pub max_violation: f64,
    pub evaluations: usize,
    pub outer_iters: usize,
    pub trace: Vec<OptTraceEntry>,
    pub reason: String,
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn max_viol(g: &[f64]) -> f64 {
    g.iter()
        .copied()
        .fold(0.0_f64, |acc, v| acc.max(v.max(0.0)))
}

fn aug_lag_value_and_grad(
    eval: &OptEval,
    lambda: &[f64],
    rho: f64,
    scales: &[f64],
) -> (f64, Vec<f64>) {
    let n = scales.len();
    let mut val = eval.objective;
    let mut grad = vec![0.0_f64; n];
    for i in 0..n {
        grad[i] = eval.grad_objective[i] * scales[i];
    }
    for (j, &gj) in eval.constraints.iter().enumerate() {
        let lam = lambda[j];
        let shifted = (lam + rho * gj).max(0.0);
        // Powell-Hestenes-Rockafellar smooth inequality augmented Lagrangian:
        // (max(0, lam + rho * g)^2 - lam^2) / (2 * rho)
        val += (shifted * shifted - lam * lam) / (2.0 * rho);
        if shifted > 0.0 {
            let gg = &eval.grad_constraints[j];
            for i in 0..n {
                grad[i] += shifted * gg[i] * scales[i];
            }
        }
    }
    (val, grad)
}

fn to_physical(vars: &[OptVariable], scales: &[f64], u: &[f64]) -> Vec<f64> {
    vars.iter()
        .enumerate()
        .map(|(i, v)| v.clamp(v.lower + u[i] * scales[i]))
        .collect()
}

fn to_normalized(vars: &[OptVariable], scales: &[f64], x: &[f64]) -> Vec<f64> {
    vars.iter()
        .enumerate()
        .map(|(i, v)| (v.clamp(x[i]) - v.lower) / scales[i])
        .collect()
}

fn normalized_bounds(vars: &[OptVariable], scales: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let lo = vec![0.0; vars.len()];
    let hi = vars
        .iter()
        .enumerate()
        .map(|(i, v)| (v.upper - v.lower) / scales[i])
        .collect();
    (lo, hi)
}

fn project_box(u: &[f64], lo: &[f64], hi: &[f64]) -> Vec<f64> {
    u.iter()
        .enumerate()
        .map(|(i, &v)| v.clamp(lo[i], hi[i]))
        .collect()
}

fn projected_grad_inf(u: &[f64], g: &[f64], lo: &[f64], hi: &[f64]) -> f64 {
    let mut best = 0.0_f64;
    for i in 0..u.len() {
        let step = (u[i] - g[i]).clamp(lo[i], hi[i]) - u[i];
        best = best.max(step.abs());
    }
    best
}

fn two_loop_lbfgs(
    g: &[f64],
    hist: &VecDeque<(Vec<f64>, Vec<f64>, f64)>,
    free: &[bool],
) -> Vec<f64> {
    let n = g.len();
    let mut q = vec![0.0_f64; n];
    for i in 0..n {
        q[i] = if free[i] { g[i] } else { 0.0 };
    }
    let m = hist.len();
    let mut alphas = vec![0.0_f64; m];
    for (k, (s, y, rho_k)) in hist.iter().enumerate().rev() {
        let a = rho_k * dot(s, &q);
        alphas[k] = a;
        for i in 0..n {
            if free[i] {
                q[i] -= a * y[i];
            }
        }
    }
    let gamma = hist
        .back()
        .and_then(|(s, y, _)| {
            let yy = dot(y, y);
            let sy = dot(s, y);
            (yy > 1.0e-30 && sy > 0.0).then_some(sy / yy)
        })
        .unwrap_or(1.0);
    let mut r = vec![0.0_f64; n];
    for i in 0..n {
        r[i] = if free[i] { gamma * q[i] } else { 0.0 };
    }
    for (k, (s, y, rho_k)) in hist.iter().enumerate() {
        let beta = rho_k * dot(y, &r);
        let diff = alphas[k] - beta;
        for i in 0..n {
            if free[i] {
                r[i] += s[i] * diff;
            }
        }
    }
    for v in &mut r {
        *v = -*v;
    }
    r
}

/// Runs deterministic bounded projected L-BFGS wrapped in a PHR augmented-Lagrangian loop.
pub fn minimize_augmented_lagrangian<F>(
    vars: &[OptVariable],
    config: &OptConfig,
    mut oracle: F,
) -> Result<OptResult, String>
where
    F: FnMut(&[f64]) -> Result<OptEval, String>,
{
    if vars.is_empty() {
        return Err("optimizer requires at least one variable".into());
    }
    for v in vars {
        if !v.lower.is_finite()
            || !v.upper.is_finite()
            || !v.initial.is_finite()
            || v.upper < v.lower
        {
            return Err(format!("invalid bounds/initial for variable `{}`", v.name));
        }
    }

    let n = vars.len();
    let scales: Vec<f64> = vars.iter().map(OptVariable::eff_scale).collect();
    let (u_lo, u_hi) = normalized_bounds(vars, &scales);
    let mut x: Vec<f64> = vars.iter().map(|v| v.clamp(v.initial)).collect();
    let mut u = to_normalized(vars, &scales, &x);

    let mut eval = oracle(&x)?;
    let mut evaluations = 1usize;
    if !eval.feasible_hard || !eval.objective.is_finite() {
        return Err("initial optimization point is infeasible or non-finite".into());
    }
    if eval.grad_objective.len() != n {
        return Err("objective gradient dimension mismatch".into());
    }
    let m = eval.constraints.len();
    if eval.grad_constraints.len() != m || eval.grad_constraints.iter().any(|g| g.len() != n) {
        return Err("constraint gradient dimension mismatch".into());
    }

    let mut lambda = vec![0.0_f64; m];
    let mut rho = config.initial_rho.max(1.0e-3);
    let mut trace = Vec::new();
    let max_outer = if m == 0 {
        1
    } else {
        config.max_outer_iters.max(1)
    };
    let mut prev_viol = max_viol(&eval.constraints);
    let mut converged = false;
    let mut reason = String::from("max_outer_iters reached");

    for outer in 0..max_outer {
        let mut hist: VecDeque<(Vec<f64>, Vec<f64>, f64)> =
            VecDeque::with_capacity(config.memory + 1);
        let (mut l_val, mut l_grad) = aug_lag_value_and_grad(&eval, &lambda, rho, &scales);
        let mut inner_used = 0usize;

        for inner in 0..config.max_inner_iters {
            let pgn = projected_grad_inf(&u, &l_grad, &u_lo, &u_hi);
            let inner_tol = if m == 0 || prev_viol <= config.constraint_tol {
                config.grad_tol
            } else {
                (config.grad_tol * 10.0 / ((rho / config.initial_rho).sqrt() * (outer + 1) as f64))
                    .max(config.grad_tol)
            };
            if pgn <= inner_tol {
                inner_used = inner;
                break;
            }
            inner_used = inner + 1;

            let eps_act = 1.0e-12;
            let free: Vec<bool> = (0..n)
                .map(|i| {
                    !((u[i] <= u_lo[i] + eps_act && l_grad[i] >= 0.0)
                        || (u[i] >= u_hi[i] - eps_act && l_grad[i] <= 0.0))
                })
                .collect();

            let mut dir = two_loop_lbfgs(&l_grad, &hist, &free);
            if dot(&dir, &l_grad) >= 0.0 {
                hist.clear();
                dir = (0..n)
                    .map(|i| if free[i] { -l_grad[i] } else { 0.0 })
                    .collect();
            }

            // Projected Armijo backtracking line search.
            let mut alpha = if hist.is_empty() {
                let dnorm = dot(&dir, &dir).sqrt();
                if dnorm > 1.0 { 1.0 / dnorm } else { 1.0 }
            } else {
                1.0_f64
            };
            let mut accepted = None;
            for _ in 0..config.max_line_search {
                let u_trial_raw: Vec<f64> = (0..n).map(|i| u[i] + alpha * dir[i]).collect();
                let u_trial = project_box(&u_trial_raw, &u_lo, &u_hi);
                let step_vec: Vec<f64> = (0..n).map(|i| u_trial[i] - u[i]).collect();
                let slope = dot(&l_grad, &step_vec);
                if slope >= 0.0 {
                    alpha *= 0.5;
                    continue;
                }
                let x_trial = to_physical(vars, &scales, &u_trial);
                let e_trial = oracle(&x_trial)?;
                evaluations += 1;
                if e_trial.feasible_hard && e_trial.objective.is_finite() {
                    let (lt_val, lt_grad) = aug_lag_value_and_grad(&e_trial, &lambda, rho, &scales);
                    if lt_val.is_finite() && lt_val <= l_val + config.armijo_c1 * slope {
                        accepted = Some((u_trial, x_trial, e_trial, lt_val, lt_grad, step_vec));
                        break;
                    }
                }
                alpha *= 0.5;
            }

            let Some((u_new, x_new, e_new, lt_val, lt_grad, s_vec)) = accepted else {
                if !hist.is_empty() {
                    hist.clear();
                    continue;
                }
                break;
            };

            let y_vec: Vec<f64> = (0..n).map(|i| lt_grad[i] - l_grad[i]).collect();
            let sy = dot(&s_vec, &y_vec);
            if config.memory > 0
                && sy > 1.0e-14 * dot(&s_vec, &s_vec).sqrt() * dot(&y_vec, &y_vec).sqrt()
            {
                if hist.len() == config.memory {
                    hist.pop_front();
                }
                hist.push_back((s_vec, y_vec, 1.0 / sy));
            }
            u = u_new;
            x = x_new;
            eval = e_new;
            l_val = lt_val;
            l_grad = lt_grad;
        }

        let viol = max_viol(&eval.constraints);
        let pgn = projected_grad_inf(&u, &l_grad, &u_lo, &u_hi);
        trace.push(OptTraceEntry {
            outer_iter: outer,
            inner_iters: inner_used,
            objective: eval.objective,
            max_violation: viol,
            projected_grad_norm: pgn,
            rho,
        });

        if viol <= config.constraint_tol && pgn <= config.grad_tol {
            converged = true;
            reason = String::from("converged");
            break;
        }

        for j in 0..m {
            lambda[j] = (lambda[j] + rho * eval.constraints[j]).max(0.0);
        }
        if m > 0 && viol > 0.25 * prev_viol.max(config.constraint_tol) {
            rho = (rho * config.rho_growth).min(config.max_rho);
        }
        prev_viol = viol;
    }

    if config.snap_final && vars.iter().any(|v| v.grid_step.is_some_and(|s| s > 0.0)) {
        let x_snap: Vec<f64> = vars.iter().enumerate().map(|(i, v)| v.snap(x[i])).collect();
        if x_snap != x {
            let e_snap = oracle(&x_snap)?;
            evaluations += 1;
            if e_snap.feasible_hard
                && e_snap.objective.is_finite()
                && max_viol(&e_snap.constraints)
                    <= config.constraint_tol.max(max_viol(&eval.constraints))
            {
                x = x_snap;
                eval = e_snap;
            }
        }
    }

    let final_viol = max_viol(&eval.constraints);
    if !converged && final_viol <= config.constraint_tol && m == 0 {
        // Also report stall-converged if step collapsed cleanly? Keep honest `converged = false`.
        reason = String::from("inner_iterations_or_line_search_exhausted");
    }

    Ok(OptResult {
        converged,
        x,
        objective: eval.objective,
        constraints: eval.constraints,
        max_violation: final_viol,
        evaluations,
        outer_iters: trace.len(),
        trace,
        reason,
    })
}

/// Formats a physical SI value concisely with deterministic SPICE/PCell suffixes (`f`, `p`, `n`,
/// `u`, `m`, or plain decimal), suitable for `set_param` and `set_pcell_params`.
pub fn format_si(value: f64) -> String {
    let abs = value.abs();
    if abs == 0.0 || !abs.is_finite() {
        return format!("{value}");
    }
    let (scale, suffix) = if abs >= 1.0e9 {
        (1.0e-9, "G")
    } else if abs >= 1.0e6 {
        (1.0e-6, "Meg")
    } else if abs >= 1.0e3 {
        (1.0e-3, "k")
    } else if abs >= 1.0 {
        (1.0, "")
    } else if abs >= 1.0e-3 {
        (1.0e3, "m")
    } else if abs >= 1.0e-6 {
        (1.0e6, "u")
    } else if abs >= 1.0e-9 {
        (1.0e9, "n")
    } else if abs >= 1.0e-12 {
        (1.0e12, "p")
    } else if abs >= 1.0e-15 {
        (1.0e15, "f")
    } else {
        return format!("{value:.9e}");
    };
    let scaled = value * scale;
    let formatted = format!("{scaled:.6}");
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    format!("{trimmed}{suffix}")
}

/// Maps an optimizer variable index to a schematic parameter and/or layout PCell parameter so
/// `rf-opt` can emit reviewable, `base_rev`-guarded edit batches without mutating source files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum OptVarBinding {
    SchematicParam {
        refdes: String,
        key: String,
        /// Optional unit multiplier applied before `format_si` (default `1.0`).
        #[serde(default = "default_one")]
        unit_scale: f64,
    },
    LayoutPcellParam {
        cell: String,
        uid: String,
        param: String,
        /// Optional unit multiplier applied before `format_si` (default `1.0`).
        #[serde(default = "default_one")]
        unit_scale: f64,
    },
}

const fn default_one() -> f64 {
    1.0
}

/// Optional `rustlayout check --drc` feasibility guard invoked on a scratch copy of the layout
/// before accepting a trial iterate inside [`run_rf_opt`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrcGuardSpec {
    /// Source `.rlayout` file (copied to a scratch file per trial; never mutated in place).
    pub layout_path: PathBuf,
    /// Optional `--pdk` override passed to `rustlayout check --drc`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdk: Option<String>,
    /// Optional explicit path to `rustlayout` binary (defaults to `.work/target/RustLayout/release/rustlayout` or `PATH`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rustlayout_bin: Option<PathBuf>,
}

/// Declarative input specification for `rusteda flow rf-opt`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RfOptSpec {
    pub schema: String,
    pub design: String,
    #[serde(default)]
    pub config: OptConfig,
    pub variables: Vec<RfOptVarSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schematic_base_rev: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout_base_rev: Option<String>,
    /// Optional DRC feasibility guard run on a scratch copy of `.rlayout` per trial step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drc_guard: Option<DrcGuardSpec>,
    /// External executable `[program, arg0, ...]` invoked with `--input <eval_req.json> --output
    /// <eval_resp.json>` returning `{objective, grad_objective, constraints, grad_constraints,
    /// feasible_hard}`. Optional when `native_spice` is provided.
    #[serde(default)]
    pub oracle_cmd: Vec<String>,
    /// Built-in `RustSpice` `--hb-adjoint-json` / `--sp-adjoint` oracle (used when `oracle_cmd` is
    /// empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_spice: Option<oracle::NativeSpiceOracleSpec>,
}

/// Variable entry inside [`RfOptSpec`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RfOptVarSpec {
    #[serde(flatten)]
    pub var: OptVariable,
    #[serde(default)]
    pub bindings: Vec<OptVarBinding>,
}

/// Options for [`run_rf_opt`].
#[derive(Clone, Debug)]
pub struct RfOptOptions {
    pub spec: PathBuf,
    pub output: PathBuf,
    pub dry_run: bool,
}

/// Builds a reviewable `rustschem.edit.v1` `base_rev`-guarded batch for all schematic bindings.
pub fn build_rschem_param_batch(
    base_rev: Option<&str>,
    specs: &[RfOptVarSpec],
    values: &[f64],
) -> Value {
    let mut ops = Vec::new();
    for (spec, &val) in specs.iter().zip(values.iter()) {
        for b in &spec.bindings {
            if let OptVarBinding::SchematicParam {
                refdes,
                key,
                unit_scale,
            } = b
            {
                ops.push(json!({
                    "op": "set_param",
                    "refdes": refdes,
                    "key": key,
                    "value": format_si(val * unit_scale),
                }));
            }
        }
    }
    let mut obj = serde_json::Map::new();
    obj.insert("schema".into(), json!("rustschem.edit.v1"));
    if let Some(rev) = base_rev {
        obj.insert("base_rev".into(), json!(rev));
    }
    obj.insert("ops".into(), Value::Array(ops));
    Value::Object(obj)
}

/// Builds a reviewable `rustlayout.edit.v1` `base_rev`-guarded batch grouped by `(cell, uid)`.
pub fn build_rlayout_pcell_batch(
    base_rev: Option<&str>,
    specs: &[RfOptVarSpec],
    values: &[f64],
) -> Value {
    let mut grouped: BTreeMap<(String, String), BTreeMap<String, Option<String>>> = BTreeMap::new();
    for (spec, &val) in specs.iter().zip(values.iter()) {
        for b in &spec.bindings {
            if let OptVarBinding::LayoutPcellParam {
                cell,
                uid,
                param,
                unit_scale,
            } = b
            {
                grouped
                    .entry((cell.clone(), uid.clone()))
                    .or_default()
                    .insert(param.clone(), Some(format_si(val * unit_scale)));
            }
        }
    }
    let ops: Vec<Value> = grouped
        .into_iter()
        .map(|((cell, uid), params)| {
            json!({
                "op": "set_pcell_params",
                "cell": cell,
                "uid": uid,
                "params": params,
            })
        })
        .collect();
    let mut obj = serde_json::Map::new();
    obj.insert("schema".into(), json!("rustlayout.edit.v1"));
    if let Some(rev) = base_rev {
        obj.insert("base_rev".into(), json!(rev));
    }
    obj.insert("ops".into(), Value::Array(ops));
    Value::Object(obj)
}

/// Parses either a `rustems adjoint --out` JSON array or a `rustems adjoint --format json`
/// `rusteda.v1` envelope into per-parameter `dS/dp` series indexed by raw `RustEMS` param name.
pub fn parse_rustems_adjoint_output(
    value: &Value,
) -> std::result::Result<BTreeMap<String, Vec<PcellFreqGradient>>, String> {
    #[derive(Deserialize)]
    struct RawReport {
        name: String,
        per_freq: Vec<RawFreq>,
    }
    #[derive(Deserialize)]
    struct RawFreq {
        freq_hz: f64,
        ds_dp: Vec<ComplexGrad>,
    }
    let arr = if value.is_array() {
        value
    } else if let Some(g) = value.get("payload").and_then(|p| p.get("gradients")) {
        g
    } else if let Some(g) = value.get("gradients") {
        g
    } else {
        return Err("expected JSON array or envelope with `payload.gradients`".into());
    };
    let reports: Vec<RawReport> =
        serde_json::from_value(arr.clone()).map_err(|e| format!("invalid adjoint JSON: {e}"))?;
    let mut out = BTreeMap::new();
    for r in reports {
        let series = r
            .per_freq
            .into_iter()
            .map(|f| PcellFreqGradient {
                freq_hz: f.freq_hz,
                ds_dp: f.ds_dp,
            })
            .collect();
        out.insert(r.name, series);
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, Default)]
struct C64(f64, f64);

impl C64 {
    const ZERO: Self = Self(0.0, 0.0);
    const ONE: Self = Self(1.0, 0.0);
    fn add(self, o: Self) -> Self {
        Self(self.0 + o.0, self.1 + o.1)
    }
    fn sub(self, o: Self) -> Self {
        Self(self.0 - o.0, self.1 - o.1)
    }
    fn mul(self, o: Self) -> Self {
        Self(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0)
    }
    fn scale(self, s: f64) -> Self {
        Self(self.0 * s, self.1 * s)
    }
    fn norm_sq(self) -> f64 {
        self.0 * self.0 + self.1 * self.1
    }
    fn div(self, o: Self) -> Option<Self> {
        let d = o.norm_sq();
        if !d.is_finite() || d <= 1.0e-300 {
            return None;
        }
        Some(Self(
            (self.0 * o.0 + self.1 * o.1) / d,
            (self.1 * o.0 - self.0 * o.1) / d,
        ))
    }
}

fn cmat_mul(n: usize, a: &[C64], b: &[C64]) -> Vec<C64> {
    let mut out = vec![C64::ZERO; n * n];
    for i in 0..n {
        for k in 0..n {
            let aik = a[i * n + k];
            for j in 0..n {
                out[i * n + j] = out[i * n + j].add(aik.mul(b[k * n + j]));
            }
        }
    }
    out
}

fn cmat_inv(n: usize, a: &[C64]) -> std::result::Result<Vec<C64>, String> {
    let mut aug = vec![C64::ZERO; n * 2 * n];
    for i in 0..n {
        for j in 0..n {
            aug[i * 2 * n + j] = a[i * n + j];
        }
        aug[i * 2 * n + n + i] = C64::ONE;
    }
    for col in 0..n {
        let mut piv = col;
        let mut best = aug[col * 2 * n + col].norm_sq();
        for row in (col + 1)..n {
            let v = aug[row * 2 * n + col].norm_sq();
            if v > best {
                best = v;
                piv = row;
            }
        }
        if !best.is_finite() || best <= 1.0e-28 {
            return Err("singular complex matrix during S->Y inversion".into());
        }
        if piv != col {
            for k in 0..(2 * n) {
                aug.swap(col * 2 * n + k, piv * 2 * n + k);
            }
        }
        let diag = aug[col * 2 * n + col];
        for k in 0..(2 * n) {
            aug[col * 2 * n + k] = aug[col * 2 * n + k]
                .div(diag)
                .ok_or_else(|| "singular pivot during S->Y inversion".to_owned())?;
        }
        for row in 0..n {
            if row == col {
                continue;
            }
            let f = aug[row * 2 * n + col];
            if f.0 == 0.0 && f.1 == 0.0 {
                continue;
            }
            for k in 0..(2 * n) {
                let sub = f.mul(aug[col * 2 * n + k]);
                aug[row * 2 * n + k] = aug[row * 2 * n + k].sub(sub);
            }
        }
    }
    let mut inv = vec![C64::ZERO; n * n];
    for i in 0..n {
        for j in 0..n {
            inv[i * n + j] = aug[i * 2 * n + n + j];
        }
    }
    Ok(inv)
}

/// Converts a row-major `n x n` scattering matrix `S` at real positive `z0_ohm` to admittance
/// `Y = (I - S) (I + S)^{-1} / z0_ohm`.
pub fn s_to_y(
    n: usize,
    s: &[ComplexGrad],
    z0_ohm: f64,
) -> std::result::Result<Vec<ComplexGrad>, String> {
    if n == 0 || s.len() != n * n || !z0_ohm.is_finite() || z0_ohm <= 0.0 {
        return Err("invalid matrix dimensions or z0_ohm in s_to_y".into());
    }
    let mut ip = vec![C64::ZERO; n * n];
    let mut im = vec![C64::ZERO; n * n];
    for i in 0..n {
        for j in 0..n {
            let sij = C64(s[i * n + j].re, s[i * n + j].im);
            let delta = if i == j { C64::ONE } else { C64::ZERO };
            ip[i * n + j] = delta.add(sij);
            im[i * n + j] = delta.sub(sij);
        }
    }
    let inv = cmat_inv(n, &ip)?;
    let prod = cmat_mul(n, &im, &inv);
    let y0 = 1.0 / z0_ohm;
    Ok(prod
        .into_iter()
        .map(|c| ComplexGrad {
            re: c.0 * y0,
            im: c.1 * y0,
        })
        .collect())
}

/// Converts a row-major `n x n` scattering sensitivity `dS/dp` at `S` and real `z0_ohm` into
/// the exact admittance sensitivity `dY/dp = -2 (I + S)^{-1} (dS/dp) (I + S)^{-1} / z0_ohm`.
pub fn ds_to_dy(
    n: usize,
    s: &[ComplexGrad],
    ds_dp: &[ComplexGrad],
    z0_ohm: f64,
) -> std::result::Result<Vec<ComplexGrad>, String> {
    if n == 0 || s.len() != n * n || ds_dp.len() != n * n || !z0_ohm.is_finite() || z0_ohm <= 0.0 {
        return Err("invalid matrix dimensions or z0_ohm in ds_to_dy".into());
    }
    let mut ip = vec![C64::ZERO; n * n];
    let mut ds = vec![C64::ZERO; n * n];
    for i in 0..n {
        for j in 0..n {
            let sij = C64(s[i * n + j].re, s[i * n + j].im);
            let delta = if i == j { C64::ONE } else { C64::ZERO };
            ip[i * n + j] = delta.add(sij);
            ds[i * n + j] = C64(ds_dp[i * n + j].re, ds_dp[i * n + j].im);
        }
    }
    let inv = cmat_inv(n, &ip)?;
    let tmp = cmat_mul(n, &inv, &ds);
    let res = cmat_mul(n, &tmp, &inv);
    let factor = -2.0 / z0_ohm;
    Ok(res
        .into_iter()
        .map(|c| {
            let scaled = c.scale(factor);
            ComplexGrad {
                re: scaled.0,
                im: scaled.1,
            }
        })
        .collect())
}

/// Contracts real-valued scalar metric partial derivatives `(∂Φ/∂Re Y, ∂Φ/∂Im Y)` against
/// `dY/dp` to return `dΦ/dp`.
pub fn contract_real_gradient(
    dphi_dy: &[ComplexGrad],
    dy_dp: &[ComplexGrad],
) -> std::result::Result<f64, String> {
    if dphi_dy.len() != dy_dp.len() {
        return Err("dphi_dy and dy_dp length mismatch".into());
    }
    Ok(dphi_dy
        .iter()
        .zip(dy_dp.iter())
        .map(|(a, b)| a.re * b.re + a.im * b.im)
        .sum())
}

fn check_drc_guard(
    guard: &DrcGuardSpec,
    spec: &RfOptSpec,
    x: &[f64],
    scratch_dir: &Path,
    seq: usize,
) -> std::result::Result<bool, String> {
    let snapped: Vec<f64> = spec
        .variables
        .iter()
        .zip(x.iter())
        .map(|(v, &val)| v.var.snap(val))
        .collect();
    let batch =
        build_rlayout_pcell_batch(spec.layout_base_rev.as_deref(), &spec.variables, &snapped);
    if batch["ops"].as_array().is_none_or(Vec::is_empty) {
        return Ok(true);
    }
    let rl_bin = guard.rustlayout_bin.clone().unwrap_or_else(|| {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .find(|d| d.join("apps/Cargo.toml").is_file())
            .map(|r| r.join(".work/target/RustLayout/release/rustlayout"))
            .filter(|p| p.is_file())
            .unwrap_or_else(|| PathBuf::from("rustlayout"))
    });
    let trial_rl = scratch_dir.join(format!("eval_{seq:04}_drc.rlayout"));
    let trial_ops = scratch_dir.join(format!("eval_{seq:04}_drc_ops.json"));
    fs::copy(&guard.layout_path, &trial_rl).map_err(|e| format!("copy layout for DRC: {e}"))?;
    fs::write(&trial_ops, serde_json::to_vec_pretty(&batch).unwrap())
        .map_err(|e| format!("write DRC ops: {e}"))?;
    let limits = ProcessLimits {
        timeout_secs: 600,
        memory_mib: 16_384,
        max_log_bytes: 8 * 1024 * 1024,
    };
    let edit_log = scratch_dir.join(format!("eval_{seq:04}_drc_edit_log"));
    let _ = fs::remove_dir_all(&edit_log);
    let edit_rc = native_process::run(
        &rl_bin,
        &[
            "edit".into(),
            trial_rl.display().to_string(),
            "--ops".into(),
            trial_ops.display().to_string(),
            "--format".into(),
            "json".into(),
        ],
        scratch_dir,
        &edit_log,
        &limits,
        true,
    )
    .map_err(|e| format!("rustlayout edit failed: {}", e.message))?;
    if !edit_rc.success() {
        return Ok(false);
    }
    let mut check_args = vec![
        "check".into(),
        trial_rl.display().to_string(),
        "--drc".into(),
        "--format".into(),
        "json".into(),
    ];
    if let Some(pdk) = &guard.pdk {
        check_args.extend(["--pdk".into(), pdk.clone()]);
    }
    let check_log = scratch_dir.join(format!("eval_{seq:04}_drc_check_log"));
    let _ = fs::remove_dir_all(&check_log);
    let check_rc =
        native_process::run(&rl_bin, &check_args, scratch_dir, &check_log, &limits, true)
            .map_err(|e| format!("rustlayout check failed: {}", e.message))?;
    Ok(check_rc.success())
}

#[derive(Deserialize)]
struct OracleResp {
    objective: f64,
    grad_objective: Vec<f64>,
    #[serde(default)]
    constraints: Vec<f64>,
    #[serde(default)]
    grad_constraints: Vec<Vec<f64>>,
    #[serde(default = "default_true")]
    feasible_hard: bool,
}

const fn default_true() -> bool {
    true
}

/// Runs `rusteda flow rf-opt` against `spec.oracle_cmd` and writes reviewable edit batches +
/// `rf_opt_receipt.json` into `opts.output`.
pub fn run_rf_opt(opts: &RfOptOptions) -> FlowResult<Value> {
    let raw = fs::read_to_string(&opts.spec)?;
    let spec: RfOptSpec = serde_json::from_str(&raw)
        .map_err(|e| Error::new("RF_OPT_PARSE", format!("invalid rf-opt spec JSON: {e}")))?;
    if spec.schema != "rusteda.rf-opt.v1" {
        return Err(Error::new(
            "RF_OPT_SCHEMA",
            format!("expected schema `rusteda.rf-opt.v1`, got `{}`", spec.schema),
        ));
    }
    if spec.oracle_cmd.is_empty() && spec.native_spice.is_none() {
        return Err(Error::new(
            "RF_OPT_ORACLE",
            "specify either `oracle_cmd` or `native_spice`",
        ));
    }
    if opts.dry_run {
        return Ok(json!({
            "schema": "rusteda.v1",
            "ok": true,
            "status": "planned",
            "command": "rf-opt",
            "design": spec.design,
            "variables": spec.variables.len(),
            "oracle_cmd": spec.oracle_cmd,
        }));
    }

    fs::create_dir_all(&opts.output)?;
    let out_dir = opts
        .output
        .canonicalize()
        .unwrap_or_else(|_| opts.output.clone());
    let eval_dir = out_dir.join("evals");
    fs::create_dir_all(&eval_dir)?;
    let vars: Vec<OptVariable> = spec.variables.iter().map(|v| v.var.clone()).collect();
    let mut seq = 0usize;

    let result = minimize_augmented_lagrangian(&vars, &spec.config, |x| {
        seq += 1;
        if let Some(guard) = &spec.drc_guard
            && !check_drc_guard(guard, &spec, x, &eval_dir, seq)?
        {
            return Ok(OptEval {
                objective: f64::INFINITY,
                grad_objective: vec![0.0; vars.len()],
                constraints: vec![],
                grad_constraints: vec![],
                feasible_hard: false,
            });
        }
        if spec.oracle_cmd.is_empty()
            && let Some(native) = &spec.native_spice
        {
            return oracle::eval_native_spice_oracle(native, &vars, x, &eval_dir, seq);
        }
        let program = Path::new(&spec.oracle_cmd[0]);
        let base_args: Vec<String> = spec.oracle_cmd[1..].to_vec();
        let req_path = eval_dir.join(format!("eval_{seq:04}_req.json"));
        let resp_path = eval_dir.join(format!("eval_{seq:04}_resp.json"));
        let log_dir = eval_dir.join(format!("eval_{seq:04}_log"));
        if log_dir.exists() {
            let _ = fs::remove_dir_all(&log_dir);
        }
        let mut x_map = BTreeMap::new();
        for (v, &val) in vars.iter().zip(x.iter()) {
            x_map.insert(v.name.clone(), val);
        }
        let req = json!({ "seq": seq, "x": x, "values": x_map });
        fs::write(&req_path, serde_json::to_vec_pretty(&req).unwrap())
            .map_err(|e| format!("write oracle req: {e}"))?;
        let mut args = base_args.clone();
        args.extend([
            "--input".into(),
            req_path.display().to_string(),
            "--output".into(),
            resp_path.display().to_string(),
        ]);
        let limits = ProcessLimits {
            timeout_secs: 1800,
            memory_mib: 65_536,
            max_log_bytes: 16 * 1024 * 1024,
        };
        let receipt = native_process::run(program, &args, &out_dir, &log_dir, &limits, true)
            .map_err(|e| format!("oracle exec failed: {}", e.message))?;
        if !receipt.success() {
            return Ok(OptEval {
                objective: f64::INFINITY,
                grad_objective: vec![0.0; vars.len()],
                constraints: vec![],
                grad_constraints: vec![],
                feasible_hard: false,
            });
        }
        let resp_raw = fs::read_to_string(&resp_path)
            .map_err(|e| format!("read oracle resp {}: {e}", resp_path.display()))?;
        let resp: OracleResp =
            serde_json::from_str(&resp_raw).map_err(|e| format!("parse oracle resp: {e}"))?;
        Ok(OptEval {
            objective: resp.objective,
            grad_objective: resp.grad_objective,
            constraints: resp.constraints,
            grad_constraints: resp.grad_constraints,
            feasible_hard: resp.feasible_hard,
        })
    })
    .map_err(|msg| Error::new("RF_OPT_FAILED", msg))?;

    let rschem_batch = build_rschem_param_batch(
        spec.schematic_base_rev.as_deref(),
        &spec.variables,
        &result.x,
    );
    let rlayout_batch =
        build_rlayout_pcell_batch(spec.layout_base_rev.as_deref(), &spec.variables, &result.x);
    let rschem_path = opts.output.join("schematic_edit.json");
    let rlayout_path = opts.output.join("layout_edit.json");
    fs::write(
        &rschem_path,
        serde_json::to_string_pretty(&rschem_batch)
            .map_err(|e| Error::new("RF_OPT_JSON", e.to_string()))?,
    )?;
    fs::write(
        &rlayout_path,
        serde_json::to_string_pretty(&rlayout_batch)
            .map_err(|e| Error::new("RF_OPT_JSON", e.to_string()))?,
    )?;

    let report = json!({
        "schema": "rusteda.v1",
        "ok": result.converged,
        "status": if result.converged { "converged" } else { "stopped" },
        "command": "rf-opt",
        "design": spec.design,
        "result": result,
        "schematic_edit_batch": rschem_path,
        "layout_edit_batch": rlayout_path,
    });
    fs::write(
        opts.output.join("rf_opt_receipt.json"),
        serde_json::to_string_pretty(&report)
            .map_err(|e| Error::new("RF_OPT_JSON", e.to_string()))?,
    )?;
    Ok(report)
}

#[cfg(test)]
mod tests;
