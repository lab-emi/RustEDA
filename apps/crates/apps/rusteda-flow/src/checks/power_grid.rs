// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{CheckReport, failed};
use crate::{
    design::{REPORT_SCHEMA, ResourceLimits, read_bytes},
    error::{Error, Result},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IrReport {
    schema: String,
    command: String,
    ok: bool,
    completeness: IrCompleteness,
    metrics: IrMetrics,
    power_grid_violations: Vec<GridViolation>,
    em_violations: Vec<Value>,
    #[serde(rename = "workspace")]
    _workspace: Option<Value>,
    #[serde(rename = "base_rev")]
    _base_rev: Option<Value>,
    #[serde(rename = "rev")]
    _rev: Option<Value>,
    #[serde(rename = "new_rev")]
    _new_rev: Option<Value>,
    #[serde(rename = "scope")]
    _scope: Option<Value>,
    #[serde(rename = "hotspot_dbu")]
    _hotspot_dbu: Option<[i64; 2]>,
    #[serde(rename = "hotspot_layer")]
    _hotspot_layer: Option<String>,
    #[serde(rename = "solver")]
    _solver: Option<Value>,
    #[serde(rename = "linear_backend")]
    _linear_backend: Option<String>,
    #[serde(rename = "device")]
    _device: Option<Value>,
    #[serde(rename = "node_count")]
    _node_count: Option<usize>,
    #[serde(rename = "branch_count")]
    _branch_count: Option<usize>,
    #[serde(rename = "solve_ms")]
    _solve_ms: Option<f64>,
    #[serde(rename = "transient")]
    _transient: Option<Value>,
    #[serde(rename = "diagnostics")]
    _diagnostics: Option<Vec<Value>>,
    error: Option<Value>,
    #[serde(rename = "next_actions")]
    _next_actions: Option<Vec<Value>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IrCompleteness {
    connected: Option<bool>,
    solved: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IrMetrics {
    #[serde(rename = "ir__drop__worst_v")]
    worst_v: Option<f64>,
    #[serde(rename = "ir__drop__worst_pct")]
    worst_percent: Option<f64>,
    #[serde(rename = "ir__drop__avg_v")]
    _avg_v: Option<f64>,
    #[serde(rename = "total_power_w")]
    _total_power_w: Option<f64>,
    #[serde(rename = "relative_residual")]
    _relative_residual: Option<f64>,
    #[serde(rename = "pcg_iterations")]
    _pcg_iterations: Option<usize>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct GridViolation {
    code: String,
    at_dbu: [i64; 2],
    bbox_dbu: [i64; 4],
    layer: Option<String>,
    instance: Option<String>,
    pin: Option<String>,
    node_count: Option<usize>,
    message: String,
}

#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum Items {
    Count(usize),
    Findings(Vec<Value>),
}

impl Items {
    fn count(&self) -> usize {
        match self {
            Self::Count(count) => *count,
            Self::Findings(rows) => rows.len(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PdnReport {
    schema: String,
    ok: Option<bool>,
    open_nodes: Items,
    floating_islands: Items,
    unconnected_instances: Items,
    worst_ir_drop_v: Option<f64>,
    worst_ir_drop_percent: Option<f64>,
    em_violations: Option<Items>,
}

pub fn power_grid(report: &Path, limits: &ResourceLimits) -> Result<CheckReport> {
    let bytes = read_bytes(report, limits.max_text_bytes)?;
    let value: Value = serde_json::from_slice(&bytes)?;
    let schema = |e: serde_json::Error| Error::new("CHECK_PDN_SCHEMA", e.to_string());
    let (connected, open, floating, unconnected, worst, percent, em, details) =
        match value["schema"].as_str() {
            Some(REPORT_SCHEMA) => {
                let report: IrReport = serde_json::from_slice(&bytes).map_err(schema)?;
                if report.schema != REPORT_SCHEMA || report.command != "rustroad ir-drop" {
                    return Err(Error::new(
                        "CHECK_PDN_SCHEMA",
                        "expected rustroad ir-drop report",
                    ));
                }
                let mut open = 0;
                let mut floating = 0;
                let mut unconnected = BTreeSet::new();
                for issue in &report.power_grid_violations {
                    match issue.code.as_str() {
                        "FLOATING_PDN_COMPONENT" => floating += 1,
                        "UNREACHABLE_SUPPLY_PIN" => {
                            let instance = issue
                                .instance
                                .as_ref()
                                .filter(|s| !s.is_empty())
                                .ok_or_else(|| {
                                    Error::new(
                                        "CHECK_PDN_SCHEMA",
                                        "unreachable supply pin lacks instance",
                                    )
                                })?;
                            unconnected.insert(instance);
                        }
                        _ => open += 1,
                    }
                }
                let solved = report.ok
                    && report.completeness.connected == Some(true)
                    && report.completeness.solved
                    && report.metrics.worst_v.is_some()
                    && report.metrics.worst_percent.is_some();
                limits.records(report.power_grid_violations.len(), "PDN violations")?;
                (
                    solved,
                    open,
                    floating,
                    unconnected.len(),
                    report.metrics.worst_v,
                    report.metrics.worst_percent,
                    report.em_violations.len(),
                    json!({"power_grid_violations": report.power_grid_violations,
                    "em_violations": report.em_violations, "upstream_error": report.error}),
                )
            }
            Some("rusteda.pdn-connectivity.v1" | "rustroad.pdn-connectivity.v1") => {
                let report: PdnReport = serde_json::from_slice(&bytes).map_err(schema)?;
                (
                    report.ok.unwrap_or(true),
                    report.open_nodes.count(),
                    report.floating_islands.count(),
                    report.unconnected_instances.count(),
                    report.worst_ir_drop_v,
                    report.worst_ir_drop_percent,
                    report.em_violations.as_ref().map_or(0, Items::count),
                    json!({"source_schema": report.schema, "open_nodes": report.open_nodes, "floating_islands": report.floating_islands,
                    "unconnected_instances": report.unconnected_instances, "em_violations": report.em_violations}),
                )
            }
            _ => {
                return Err(Error::new(
                    "CHECK_PDN_SCHEMA",
                    "expected a native IR drop or PDN connectivity report",
                ));
            }
        };
    for n in [open, floating, unconnected, em] {
        limits.records(n, "power grid metrics")?;
    }
    if [worst, percent]
        .into_iter()
        .flatten()
        .any(|metric| !metric.is_finite() || metric < 0.0)
    {
        return Err(Error::new("CHECK_PDN_SCHEMA", "invalid IR drop metric"));
    }
    let error = if !connected || open > 0 || floating > 0 || unconnected > 0 {
        Some(failed(
            "POWER_GRID_CONNECTIVITY",
            format!(
                "{open} open nodes, {floating} floating islands, {unconnected} unconnected instances or incomplete IR analysis"
            ),
        ))
    } else if em > 0 {
        Some(failed(
            "POWER_GRID_EM",
            format!("{em} electromigration violation(s)"),
        ))
    } else {
        None
    };
    Ok(CheckReport::new(
        "check-power-grid",
        json!({"open_nodes": open, "floating_islands": floating,
        "unconnected_instances": unconnected, "worst_ir_drop_v": worst, "worst_ir_drop_percent": percent,
        "em_violations": em}),
        details,
        error,
    ))
}
