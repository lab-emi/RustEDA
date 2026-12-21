// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Schema identifier bridging `.rlayout` PCell parameters to `RustEMS` `AdjointParamKind`.
pub const PCELL_JACOBIAN_SCHEMA: &str = "rusteda.pcell-jacobian.v1";

/// Schema identifier consumed by `rustems adjoint --params`.
pub const RUSTEMS_PARAMS_SCHEMA: &str = "rustems.params.v1";

const NM_TO_M: f64 = 1.0e-9;

fn schema<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    super::deserialize_schema(de, PCELL_JACOBIAN_SCHEMA)
}

/// Maps high-level PCell parameters (`w`, `s`, `d_out`, `gap`, `len`, ...) onto weighted
/// `RustEMS` adjoint geometric/material sensitivities (`dS/dp = sum w_j * dS/dq_j`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PcellJacobianDoc {
    #[serde(deserialize_with = "schema")]
    pub schema: String,
    pub cell_name: String,
    pub pcell_kind: String,
    pub dbu_per_micron: i64,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    #[serde(default)]
    pub mappings: Vec<PcellParamMapping>,
}

impl PcellJacobianDoc {
    pub fn canonical_sha256(&self) -> serde_json::Result<String> {
        super::canonical_sha256(self)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.cell_name.trim().is_empty() || self.pcell_kind.trim().is_empty() {
            return Err("pcell-jacobian cell_name and pcell_kind must be non-empty".into());
        }
        if self.dbu_per_micron <= 0 {
            return Err(format!(
                "dbu_per_micron must be positive, got {}",
                self.dbu_per_micron
            ));
        }
        let mut seen = BTreeSet::new();
        for m in &self.mappings {
            if m.pcell_param.trim().is_empty() {
                return Err("pcell_param must be non-empty".into());
            }
            if !seen.insert(m.pcell_param.as_str()) {
                return Err(format!("duplicate pcell_param `{}`", m.pcell_param));
            }
            let [lo, hi] = m.bounds;
            if !lo.is_finite() || !hi.is_finite() || hi < lo {
                return Err(format!(
                    "pcell_param `{}` has invalid bounds [{lo}, {hi}]",
                    m.pcell_param
                ));
            }
            if m.grid_snap_dbu <= 0 {
                return Err(format!(
                    "pcell_param `{}` grid_snap_dbu must be positive",
                    m.pcell_param
                ));
            }
            if m.discrete_only && !m.terms.is_empty() {
                return Err(format!(
                    "discrete_only pcell_param `{}` must not declare continuous adjoint terms",
                    m.pcell_param
                ));
            }
            for term in &m.terms {
                if !term.weight.is_finite() {
                    return Err(format!(
                        "pcell_param `{}` has non-finite adjoint weight",
                        m.pcell_param
                    ));
                }
            }
        }
        Ok(())
    }

    /// Compiles all continuous analytic adjoint terms into a `rustems.params.v1` JSON payload
    /// ready for `rustems adjoint --params`, plus a deterministic map recording which raw
    /// `RustEMS` parameter names and weights sum into each PCell parameter.
    ///
    /// Discrete-only parameters and `SemiAnalyticPerturb` terms are skipped here (the caller
    /// handles `SemiAnalyticPerturb` via finite-difference vertex velocity or outer sweep).
    /// Returns an error if a numeric `shape_id`/`via_id`/`bondwire_id` cannot be parsed as `u32`
    /// or `axis` is invalid.
    pub fn to_rustems_params_json(&self) -> Result<CompiledRustEmsParams, String> {
        self.validate()?;
        let mut parameters = Vec::new();
        let mut chains = BTreeMap::new();
        let mut semi_analytic_params = Vec::new();

        for m in &self.mappings {
            if m.discrete_only {
                continue;
            }
            let mut entries = Vec::new();
            for (ti, term) in m.terms.iter().enumerate() {
                if let AdjointKindSpec::SemiAnalyticPerturb { delta_dbu } = term.adjoint_param_kind
                {
                    semi_analytic_params.push(SemiAnalyticSpec {
                        pcell_param: m.pcell_param.clone(),
                        delta_dbu,
                        weight: term.weight,
                    });
                    continue;
                }
                let raw_name = format!("{}__{}__t{ti}", self.cell_name, m.pcell_param);
                let mut obj = term
                    .adjoint_param_kind
                    .to_rustems_kind_map(&m.pcell_param)?;
                obj.insert("name".into(), raw_name.clone().into());
                parameters.push(serde_json::Value::Object(obj));
                entries.push((raw_name, term.weight));
            }
            if !entries.is_empty() {
                chains.insert(m.pcell_param.clone(), entries);
            }
        }

        Ok(CompiledRustEmsParams {
            params_json: serde_json::json!({
                "schema": RUSTEMS_PARAMS_SCHEMA,
                "parameters": parameters,
            }),
            chains,
            semi_analytic_params,
        })
    }
}

/// Output of [`PcellJacobianDoc::to_rustems_params_json`].
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledRustEmsParams {
    /// `rustems.params.v1` JSON object consumable by `rustems adjoint --params`.
    pub params_json: serde_json::Value,
    /// Maps each `pcell_param` to `[(rustems_param_name, weight), ...]`.
    pub chains: BTreeMap<String, Vec<(String, f64)>>,
    /// Any `SemiAnalyticPerturb` terms requiring topology-preserving finite-difference evaluation.
    pub semi_analytic_params: Vec<SemiAnalyticSpec>,
}

/// Record of one semi-analytic finite-difference term inside a [`PcellJacobianDoc`].
#[derive(Clone, Debug, PartialEq)]
pub struct SemiAnalyticSpec {
    pub pcell_param: String,
    pub delta_dbu: i64,
    pub weight: f64,
}

/// One complex-valued scalar `[re, im]` (or `{ "re", "im" }` as emitted by `RustEMS`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ComplexGrad {
    pub re: f64,
    pub im: f64,
}

/// Per-frequency `dS/dp` tensor slice chained from `RustEMS` `ParamGradientReport.per_freq`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PcellFreqGradient {
    pub freq_hz: f64,
    pub ds_dp: Vec<ComplexGrad>,
}

impl CompiledRustEmsParams {
    /// Contracts raw `RustEMS` per-parameter `dS/dq_j` gradient slices into `dS/dp_pcell` via
    /// `dS/dp = sum_j weight_j * dS/dq_j`.
    pub fn chain_ds_dp(
        &self,
        raw_gradients: &BTreeMap<String, Vec<PcellFreqGradient>>,
    ) -> Result<BTreeMap<String, Vec<PcellFreqGradient>>, String> {
        let mut out = BTreeMap::new();
        for (pcell_param, terms) in &self.chains {
            let mut acc: Option<Vec<PcellFreqGradient>> = None;
            for (raw_name, weight) in terms {
                let series = raw_gradients.get(raw_name).ok_or_else(|| {
                    format!("missing RustEMS gradient for raw term `{raw_name}` of `{pcell_param}`")
                })?;
                match &mut acc {
                    None => {
                        acc = Some(
                            series
                                .iter()
                                .map(|fp| PcellFreqGradient {
                                    freq_hz: fp.freq_hz,
                                    ds_dp: fp
                                        .ds_dp
                                        .iter()
                                        .map(|c| ComplexGrad {
                                            re: c.re * weight,
                                            im: c.im * weight,
                                        })
                                        .collect(),
                                })
                                .collect(),
                        );
                    }
                    Some(dst) => {
                        if dst.len() != series.len() {
                            return Err(format!(
                                "frequency count mismatch for `{pcell_param}` term `{raw_name}`: {} vs {}",
                                series.len(),
                                dst.len()
                            ));
                        }
                        for (d, s) in dst.iter_mut().zip(series.iter()) {
                            if (d.freq_hz - s.freq_hz).abs() > 1.0e-3 * d.freq_hz.abs().max(1.0) {
                                return Err(format!(
                                    "frequency mismatch for `{pcell_param}` term `{raw_name}`: {} vs {}",
                                    s.freq_hz, d.freq_hz
                                ));
                            }
                            if d.ds_dp.len() != s.ds_dp.len() {
                                return Err(format!(
                                    "dS/dp entry count mismatch for `{pcell_param}` term `{raw_name}`"
                                ));
                            }
                            for (dc, sc) in d.ds_dp.iter_mut().zip(s.ds_dp.iter()) {
                                dc.re += sc.re * weight;
                                dc.im += sc.im * weight;
                            }
                        }
                    }
                }
            }
            if let Some(series) = acc {
                out.insert(pcell_param.clone(), series);
            }
        }
        Ok(out)
    }
}

fn parse_u32_ids(ids: &[String], pcell_param: &str, field: &str) -> Result<Vec<u32>, String> {
    if ids.is_empty() {
        return Err(format!(
            "pcell_param `{pcell_param}` has empty `{field}` list"
        ));
    }
    ids.iter()
        .map(|s| {
            let trimmed = s
                .strip_prefix("seg_")
                .or_else(|| s.strip_prefix("id_"))
                .unwrap_or(s);
            trimmed.parse::<u32>().map_err(|_| {
                format!(
                    "pcell_param `{pcell_param}` {field} entry `{s}` is not a valid u32 identifier"
                )
            })
        })
        .collect()
}

/// Sensitivity mapping for one PCell parameter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PcellParamMapping {
    pub pcell_param: String,
    /// Physical unit of `bounds` and `d/dp` (e.g. `"m"`, `"um"`, `"count"`).
    pub unit: String,
    /// Inclusive `[min, max]` parameter bounds in `unit`.
    pub bounds: [f64; 2],
    /// Manufacturing-grid snap increment in DBU (e.g. `5` for 5 nm on IHP SG13G2).
    pub grid_snap_dbu: i64,
    /// When true (e.g. `turns`, `nx`), excluded from continuous gradient optimization.
    #[serde(default)]
    pub discrete_only: bool,
    #[serde(default)]
    pub terms: Vec<AdjointTerm>,
}

/// Weighted contribution `weight * dS / d(adjoint_param_kind)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdjointTerm {
    pub adjoint_param_kind: AdjointKindSpec,
    pub weight: f64,
}

/// Serializable mirror of `RustEMS`'s geometric/material `AdjointParamKind` variants.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AdjointKindSpec {
    ShapeShift {
        shape_ids: Vec<String>,
        dir_xy: [f64; 2],
    },
    ShapeWidth {
        shape_ids: Vec<String>,
        axis: String,
    },
    RadialScale {
        shape_ids: Vec<String>,
        center_nm: [i64; 2],
    },
    AntipadRadius {
        shape_ids: Vec<String>,
        center_nm: [i64; 2],
        max_radius_nm: i64,
    },
    ViaShift {
        via_ids: Vec<String>,
        dir_xy: [f64; 2],
    },
    ViaRadius {
        via_ids: Vec<String>,
    },
    BondwireLoopHeight {
        bondwire_id: String,
    },
    /// Semi-analytic mesh-vertex-velocity fallback when an analytic term is unavailable.
    SemiAnalyticPerturb {
        delta_dbu: i64,
    },
    /// Exact paired `rustems.scene.v1` perturbation (`p + delta` and `p - delta`) consumed directly
    /// by `rustems adjoint --tier peec` (`kind: "scene_pair"`) with zero extra LU factorizations.
    ScenePair {
        plus_scene: String,
        minus_scene: String,
        delta: f64,
    },
}

impl AdjointKindSpec {
    fn to_rustems_kind_map(
        &self,
        pcell_param: &str,
    ) -> Result<serde_json::Map<String, serde_json::Value>, String> {
        let mut map = serde_json::Map::new();
        match self {
            Self::ShapeShift { shape_ids, dir_xy } => {
                if !dir_xy[0].is_finite() || !dir_xy[1].is_finite() {
                    return Err(format!("pcell_param `{pcell_param}` has non-finite dir_xy"));
                }
                map.insert("kind".into(), "shape_shift".into());
                map.insert(
                    "shape_ids".into(),
                    serde_json::json!(parse_u32_ids(shape_ids, pcell_param, "shape_ids")?),
                );
                map.insert("dir_xy".into(), serde_json::json!(dir_xy));
            }
            Self::ShapeWidth { shape_ids, axis } => {
                let norm_axis = match axis.to_ascii_lowercase().as_str() {
                    "x" => "x",
                    "y" => "y",
                    "transverse" | "normal" => "transverse",
                    other => {
                        return Err(format!(
                            "pcell_param `{pcell_param}` has invalid ShapeWidth axis `{other}`"
                        ));
                    }
                };
                map.insert("kind".into(), "shape_width".into());
                map.insert(
                    "shape_ids".into(),
                    serde_json::json!(parse_u32_ids(shape_ids, pcell_param, "shape_ids")?),
                );
                map.insert("axis".into(), norm_axis.into());
            }
            Self::RadialScale {
                shape_ids,
                center_nm,
            } => {
                map.insert("kind".into(), "radial_scale".into());
                map.insert(
                    "shape_ids".into(),
                    serde_json::json!(parse_u32_ids(shape_ids, pcell_param, "shape_ids")?),
                );
                map.insert(
                    "center_xy_m".into(),
                    serde_json::json!([
                        (center_nm[0] as f64) * NM_TO_M,
                        (center_nm[1] as f64) * NM_TO_M,
                    ]),
                );
            }
            Self::AntipadRadius {
                shape_ids,
                center_nm,
                max_radius_nm,
            } => {
                if *max_radius_nm <= 0 {
                    return Err(format!(
                        "pcell_param `{pcell_param}` AntipadRadius max_radius_nm must be positive"
                    ));
                }
                map.insert("kind".into(), "antipad_radius".into());
                map.insert(
                    "shape_ids".into(),
                    serde_json::json!(parse_u32_ids(shape_ids, pcell_param, "shape_ids")?),
                );
                map.insert(
                    "center_xy_m".into(),
                    serde_json::json!([
                        (center_nm[0] as f64) * NM_TO_M,
                        (center_nm[1] as f64) * NM_TO_M,
                    ]),
                );
                map.insert(
                    "max_radius_m".into(),
                    serde_json::json!((*max_radius_nm as f64) * NM_TO_M),
                );
            }
            Self::ViaShift { via_ids, dir_xy } => {
                if !dir_xy[0].is_finite() || !dir_xy[1].is_finite() {
                    return Err(format!("pcell_param `{pcell_param}` has non-finite dir_xy"));
                }
                map.insert("kind".into(), "via_shift".into());
                map.insert(
                    "via_ids".into(),
                    serde_json::json!(parse_u32_ids(via_ids, pcell_param, "via_ids")?),
                );
                map.insert("dir_xy".into(), serde_json::json!(dir_xy));
            }
            Self::ViaRadius { via_ids } => {
                map.insert("kind".into(), "via_radius".into());
                map.insert(
                    "via_ids".into(),
                    serde_json::json!(parse_u32_ids(via_ids, pcell_param, "via_ids")?),
                );
            }
            Self::BondwireLoopHeight { bondwire_id } => {
                let ids = parse_u32_ids(
                    std::slice::from_ref(bondwire_id),
                    pcell_param,
                    "bondwire_id",
                )?;
                map.insert("kind".into(), "bondwire_loop_height".into());
                map.insert("bondwire_id".into(), serde_json::json!(ids[0]));
            }
            Self::ScenePair {
                plus_scene,
                minus_scene,
                delta,
            } => {
                if plus_scene.trim().is_empty() || minus_scene.trim().is_empty() {
                    return Err(format!(
                        "pcell_param `{pcell_param}` ScenePair requires non-empty plus_scene and minus_scene"
                    ));
                }
                if !delta.is_finite() || *delta <= 0.0 {
                    return Err(format!(
                        "pcell_param `{pcell_param}` ScenePair delta must be finite and positive"
                    ));
                }
                map.insert("kind".into(), "scene_pair".into());
                map.insert("plus_scene".into(), serde_json::json!(plus_scene));
                map.insert("minus_scene".into(), serde_json::json!(minus_scene));
                map.insert("delta".into(), serde_json::json!(delta));
            }
            Self::SemiAnalyticPerturb { .. } => {
                return Err("SemiAnalyticPerturb cannot compile to rustems.params.v1".into());
            }
        }
        Ok(map)
    }
}
