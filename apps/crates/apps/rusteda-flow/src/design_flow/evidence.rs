// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{
    RECEIPT_LIMIT, Receipt,
    graph::{Graph, Step},
    signoff,
    storage::{self, Identity},
};
use crate::{
    checks::{self, CheckReport, Diagnostic, Evidence, Verdict, lef},
    design::{Pdk, REPORT_SCHEMA, ResourceLimits, VerifyMode, read_bytes, read_text},
    error::{Error, Result},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::Path,
};

pub(super) fn output_optional(step: &Step, path: &Path, evidence: &Evidence) -> bool {
    if evidence.verdict == Verdict::Failed
        && step.id == "sim"
        && path.extension().is_some_and(|ext| ext == "vcd")
    {
        return true;
    }
    if evidence.verdict == Verdict::Failed
        && step.id == "pdn"
        && path.file_name().is_some_and(|name| name != "report.json")
    {
        return true;
    }
    if evidence.verdict == Verdict::Failed
        && step.id == "macro_place"
        && path.file_name().is_some_and(|name| name != "report.json")
    {
        return true;
    }
    evidence.verdict == Verdict::Failed
        && evidence.metrics["status"] == "unverified"
        && signoff::OVERLAYS.iter().any(|&(id, overlay)| {
            step.id == id
                && (path.file_name().is_some_and(|name| name == overlay)
                    || path.extension().is_some_and(|ext| ext == "lyrdb"))
        })
}

pub(super) fn primary_sdc(port: &str, period: f64) -> String {
    format!("create_clock -name design_clock -period {period} [get_ports {{{port}}}]\n")
}

pub(super) fn generated_sdc(port: &str, period: f64, pdk: Pdk) -> String {
    let delay = period * 0.1;
    // SKY130 and GF180 Liberty libraries omit `default_max_fanout`; emit an
    // explicit design-level fanout bound so resizer and STA enforce real DRV
    // checking rather than leaving `max_fanout` unconstrained.
    let fanout = match pdk {
        Pdk::Ihp => "",
        Pdk::Sky130 | Pdk::Gf180 => "set_max_fanout 16 [current_design]\n",
    };
    format!(
        "{}set_input_delay -clock design_clock {delay} [all_inputs]\nset_output_delay -clock design_clock {delay} [all_outputs]\nset_propagated_clock [get_clocks design_clock]\n{fanout}",
        primary_sdc(port, period)
    )
}

pub(super) fn json_file(path: &Path, bounds: &ResourceLimits) -> Result<Value> {
    Ok(serde_json::from_slice(&read_bytes(
        path,
        bounds.max_text_bytes,
    )?)?)
}

pub(super) fn tool_diagnostic(path: &Path) -> String {
    let mut bytes = Vec::new();
    if fs::File::open(path)
        .and_then(|file| file.take(4096).read_to_end(&mut bytes))
        .is_err()
    {
        return "diagnostic unavailable".into();
    }
    let text = String::from_utf8_lossy(&bytes);
    text.lines()
        .find(|line| !line.trim().is_empty())
        .map_or_else(
            || "no diagnostic".into(),
            |line| line.chars().take(700).collect(),
        )
}

pub(super) fn evidence(check: &CheckReport) -> Evidence {
    Evidence {
        verdict: if check.ok {
            Verdict::Passed
        } else if check.details["verdict"] == "partial" {
            Verdict::Partial
        } else {
            Verdict::Failed
        },
        metrics: check.metrics.clone(),
        error: check.error.clone(),
    }
}

pub(super) fn passed(metrics: Value) -> Evidence {
    Evidence {
        verdict: Verdict::Passed,
        metrics,
        error: None,
    }
}

pub(super) fn findings(
    metrics: Value,
    ok: bool,
    code: &str,
    message: impl Into<String>,
) -> Evidence {
    if ok {
        passed(metrics)
    } else {
        Evidence {
            verdict: Verdict::Failed,
            metrics,
            error: Some(Diagnostic {
                code: code.into(),
                message: message.into(),
            }),
        }
    }
}

pub(super) fn combined_grid(
    power: &Path,
    ground: &Path,
    bounds: &ResourceLimits,
) -> Result<CheckReport> {
    let power = checks::power_grid(power, bounds)?;
    let ground = checks::power_grid(ground, bounds)?;
    let sum = |name: &str| {
        power.metrics[name].as_u64().unwrap_or(0) + ground.metrics[name].as_u64().unwrap_or(0)
    };
    let max = |name: &str| match (power.metrics[name].as_f64(), ground.metrics[name].as_f64()) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    let disconnected: BTreeSet<_> = [&power, &ground]
        .into_iter()
        .flat_map(|report| {
            report.details["power_grid_violations"]
                .as_array()
                .into_iter()
                .flatten()
        })
        .filter_map(|row| row["instance"].as_str())
        .collect();
    let disconnected = [&power, &ground]
        .into_iter()
        .filter_map(|report| report.metrics["unconnected_instances"].as_u64())
        .fold(disconnected.len() as u64, u64::max);
    Ok(CheckReport {
        schema: REPORT_SCHEMA.into(),
        check: "check-power-grid".into(),
        ok: power.ok && ground.ok,
        python_subprocesses: 0,
        metrics: json!({"open_nodes":sum("open_nodes"),"floating_islands":sum("floating_islands"),
            "unconnected_instances":disconnected,
            "em_violations":sum("em_violations"),
            "worst_ir_drop_v":max("worst_ir_drop_v"),"worst_ir_drop_percent":max("worst_ir_drop_percent")}),
        error: power.error.clone().or_else(|| ground.error.clone()),
        details: json!({"power":power,"ground":ground}),
    })
}

pub(super) fn native_evidence(step: &str, report: &Value) -> Result<Evidence> {
    let status = report["status"].as_str().unwrap_or("missing");
    let protocol = || {
        Error::new(
            "DESIGN_CHECK_PROTOCOL",
            format!("incomplete {step} tool report"),
        )
    };
    Ok(match step {
        "drc" => findings(
            json!({"scope":"native_route_geometry","revision": report["revision"]}),
            status == "validated" && report["revision"].is_string(),
            "ROUTE_VALIDATION",
            "native route geometry failed validation",
        ),
        "check_density" => {
            let utilization = report["final_nonfiller_utilization_percent"]
                .as_f64()
                .ok_or_else(protocol)?;
            findings(
                json!({"utilization_percent":utilization,"limit_percent":report["max_percent"],"scope":"core_utilization"}),
                status == "passed",
                "DENSITY_CHECK",
                format!("core utilization check status {status}"),
            )
        }
        "sta" => {
            let metrics = report
                .get("metrics")
                .and_then(Value::as_object)
                .ok_or_else(protocol)?;
            let drv = [
                "max_transition_violating",
                "max_capacitance_violating",
                "max_fanout_violating",
            ];
            let drv_statuses = [
                "drv_status",
                "max_transition_status",
                "max_capacitance_status",
                "max_fanout_status",
            ];
            let mut observed: BTreeMap<_, _> = [
                "wns_ns",
                "whs_ns",
                "violating_endpoints",
                "hold_violating_endpoints",
                "worst_setup_slack_ns",
                "worst_hold_slack_ns",
            ]
            .into_iter()
            .chain(drv)
            .chain(drv_statuses)
            .filter_map(|name| metrics.get(name).map(|v| (name, v)))
            .collect();
            for name in [
                "drv_unlimited",
                "drv_untimed_pins",
                "unevaluated_limit_checks",
                "constrained_endpoints",
                "unconstrained_endpoints",
            ] {
                observed.insert(name, &report["completeness"][name]);
            }
            let count = |key: &str| {
                metrics.get(key).and_then(Value::as_u64).ok_or_else(|| {
                    let status = key
                        .strip_suffix("_violating")
                        .and_then(|rule| metrics.get(&format!("{rule}_status")))
                        .and_then(Value::as_str)
                        .unwrap_or("unknown");
                    Error::new(
                        "DESIGN_CHECK_PROTOCOL",
                        format!("missing or invalid STA metric {key} (status {status})"),
                    )
                })
            };
            let setup = count("violating_endpoints")?;
            let hold = count("hold_violating_endpoints")?;
            let max_tran = count(drv[0])?;
            let max_cap = count(drv[1])?;
            let max_fanout = count(drv[2])?;
            let drv_violations = max_tran.saturating_add(max_cap).saturating_add(max_fanout);
            let drv_status = report["metrics"]["drv_status"]
                .as_str()
                .ok_or_else(protocol)?;
            let drv_status_ok = drv_statuses
                .iter()
                .all(|key| matches!(report["metrics"][key].as_str(), Some("met" | "partial")));
            let partial = drv_statuses
                .iter()
                .any(|key| report["metrics"][key] == "partial");
            if partial
                && drv_status_ok
                && setup == 0
                && hold == 0
                && drv_violations == 0
                && report["schema"] == REPORT_SCHEMA
                && report["ok"] == true
                && report["error"].is_null()
            {
                return Ok(Evidence {
                    verdict: Verdict::Partial,
                    metrics: json!(observed),
                    error: Some(Diagnostic {
                        code: "STA_PARTIAL".into(),
                        message: "Incomplete design-rule coverage".into(),
                    }),
                });
            }
            let summary = if !drv_status_ok {
                format!(
                    "{setup} setup, {hold} hold, and {drv_violations} DRV violations \
                     (drv_status={drv_status})"
                )
            } else if setup == 0 && hold == 0 && drv_violations > 0 {
                format!(
                    "setup/hold timing clean; {drv_violations} DRV violations \
                     (max_transition={max_tran}, max_capacitance={max_cap}, max_fanout={max_fanout})"
                )
            } else if drv_violations == 0 {
                format!("{setup} setup and {hold} hold timing violations (drv_status={drv_status})")
            } else {
                format!(
                    "{setup} setup, {hold} hold timing violations, and {drv_violations} DRV violations \
                     (max_transition={max_tran}, max_capacitance={max_cap}, max_fanout={max_fanout})"
                )
            };
            findings(
                json!(observed),
                report["schema"] == REPORT_SCHEMA
                    && report["ok"] == true
                    && report["error"].is_null()
                    && setup == 0
                    && hold == 0
                    && drv_violations == 0
                    && drv_status_ok,
                "STA_CHECK",
                summary,
            )
        }
        "power" => {
            let corners = report["corners"].as_array().ok_or_else(protocol)?;
            let mut values = BTreeMap::new();
            for row in corners {
                let name = row["corner"].as_str().ok_or_else(protocol)?;
                let watts = row["total_power_w"]
                    .as_f64()
                    .filter(|v| v.is_finite() && *v >= 0.0)
                    .ok_or_else(protocol)?;
                if values
                    .insert(format!("{name}_total_power_w"), json!(watts))
                    .is_some()
                {
                    return Err(protocol());
                }
            }
            if let Some(activity) = report["activity_source"].as_str() {
                values.insert("activity_source".into(), json!(activity));
            }
            if let Some(annotated) = report["annotated_nets"].as_u64() {
                values.insert("annotated_nets".into(), json!(annotated));
            }
            findings(
                json!(values),
                report["schema"] == REPORT_SCHEMA && report["ok"] == true && corners.len() == 3,
                "POWER_CHECK",
                "power report does not cover all timing corners",
            )
        }
        "referee" => {
            let parsed: RefereeReport = serde_json::from_value(report.clone())
                .map_err(|e| Error::new("REFEREE_PROTOCOL", e.to_string()))?;
            let complete = parsed.schema == "rusteda.referee.v1"
                && ["drc", "antenna", "lvs", "sta"]
                    .into_iter()
                    .all(|id| parsed.checks.contains_key(id))
                && parsed
                    .checks
                    .values()
                    .all(|row| row.passed && row.violations == 0);
            findings(
                json!({"checks":parsed.checks}),
                complete,
                "REFEREE_CHECK",
                "independent verification was incomplete or detected violations",
            )
        }
        _ => return Err(protocol()),
    })
}

fn scalar_metrics(report: &Value) -> serde_json::Map<String, Value> {
    let mut metrics = serde_json::Map::new();
    let source = report
        .get("metrics")
        .and_then(Value::as_object)
        .or_else(|| report.as_object());
    if let Some(obj) = source {
        for (key, value) in obj {
            if matches!(
                key.as_str(),
                "schema" | "ok" | "error" | "command" | "engine"
            ) {
                continue;
            }
            if value.is_number() || value.is_boolean() || value.is_string() {
                metrics.insert(key.clone(), value.clone());
            }
        }
    }
    if let Some(status) = report.get("status").and_then(Value::as_str) {
        metrics.entry("status").or_insert_with(|| json!(status));
    }
    metrics
}

fn report_error_message(report: &Value, fallback: &str) -> String {
    if let Some(err) = report.get("error") {
        if let Some(msg) = err.get("message").and_then(Value::as_str) {
            return msg.chars().take(1024).collect();
        }
        if let Some(msg) = err.as_str() {
            return msg.chars().take(1024).collect();
        }
    }
    if let Some(msg) = report.get("message").and_then(Value::as_str) {
        return msg.chars().take(1024).collect();
    }
    fallback.into()
}

pub(super) fn macro_place_evidence(report: &Value, exit: Option<i32>) -> Result<Evidence> {
    if !report.is_object() {
        return Err(Error::new(
            "DESIGN_CHECK_PROTOCOL",
            "incomplete macro_place tool report",
        ));
    }
    let status = report.get("status").and_then(Value::as_str);
    let ok = report.get("ok").and_then(Value::as_bool) != Some(false)
        && !matches!(status, Some("failed" | "error" | "unverified"))
        && report.get("error").is_none_or(Value::is_null)
        && exit == Some(0);
    let mut metrics = scalar_metrics(report);
    metrics.insert("engine".into(), json!("rustroad"));
    let message = report_error_message(report, "auto macro placement failed");
    Ok(findings(
        Value::Object(metrics),
        ok,
        "MACRO_PLACE_FAILED",
        message,
    ))
}

pub(super) fn sync_macro_place_density_floorplan(
    g: &Graph,
    floor: &Value,
    prepared_lef: &Path,
    mapped_netlist: &Path,
    output: &Path,
    bounds: &ResourceLimits,
) -> Result<()> {
    let mut density = json_file(&g.path("floorplan", "density-floorplan.json"), bounds)?;
    let dbu = floor["units_per_micron"]
        .as_f64()
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or_else(|| f64::from(g.tech.dbu));
    if let Some(die_obj) = floor.get("die_area").and_then(Value::as_object)
        && ["lx", "ly", "ux", "uy"]
            .iter()
            .all(|k| die_obj.get(*k).and_then(Value::as_i64).is_some())
    {
        let die =
            ["lx", "ly", "ux", "uy"].map(|k| die_obj[k].as_i64().unwrap_or_default() as f64 / dbu);
        density["die_um"] = json!(die);
    }
    if let Some(halo_um) = g.design.macro_place.as_ref().and_then(|spec| spec.halo_um) {
        density["macro_halo_um"] = json!(halo_um);
    }
    if let Some(placements) = floor.get("macro_placements").and_then(Value::as_object) {
        let mut macros = density
            .get("macros")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut netlist_masters = None;
        for (name, placement) in placements {
            let x = placement["x"].as_i64().unwrap_or_default() as f64 / dbu;
            let y = placement["y"].as_i64().unwrap_or_default() as f64 / dbu;
            let orientation = placement
                .get("orientation")
                .cloned()
                .unwrap_or_else(|| json!("N"));
            let cell = macros
                .get(name)
                .and_then(|entry| entry.get("cell"))
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| {
                    g.design.macros.iter().find_map(|spec| {
                        spec.placements
                            .contains_key(name)
                            .then(|| spec.master.clone())
                    })
                })
                .or_else(|| {
                    let map = netlist_masters.get_or_insert_with(|| {
                        let cells = read_text(prepared_lef, bounds)
                            .ok()
                            .and_then(|text| lef::parse(&text, bounds).ok());
                        let mapped = read_text(mapped_netlist, bounds).ok();
                        match (cells, mapped) {
                            (Some(cells), Some(mapped)) => {
                                checks::netlist_footprint(&mapped, &cells.masters, bounds)
                                    .map(|(_, _, insts)| insts)
                                    .unwrap_or_default()
                            }
                            _ => BTreeMap::new(),
                        }
                    });
                    map.get(name).cloned()
                });
            if let Some(cell) = cell {
                macros.insert(
                    name.clone(),
                    json!({
                        "cell": cell,
                        "location_um": [x, y],
                        "orientation": orientation,
                    }),
                );
            }
        }
        density["macros"] = Value::Object(macros);
    }
    storage::json(output, &density, bounds.max_text_bytes)
}

fn pdn_violations(report: &Value) -> Result<u64> {
    let count = |key: &str| -> Result<u64> {
        let mut count = 0;
        for value in [report.get(key), report["metrics"].get(key)]
            .into_iter()
            .flatten()
        {
            let n = match value {
                Value::Array(rows) => rows.len() as u64,
                _ => value.as_u64().ok_or_else(|| {
                    Error::new(
                        "DESIGN_CHECK_PROTOCOL",
                        format!("invalid PDN violation count {key}"),
                    )
                })?,
            };
            count = count.max(n);
        }
        Ok(count)
    };
    // RustROAD's grid subtotal is part of the overall total. Compare totals with
    // their breakdowns so a contradictory zero cannot hide a reported violation.
    let grid = count("open_nodes")?
        .saturating_add(count("floating_islands")?)
        .saturating_add(count("unconnected_instances")?)
        .saturating_add(count("em_violations")?)
        .max(count("total_power_grid_violations")?);
    let details = grid
        .saturating_add(count("short_violations")?)
        .saturating_add(count("obstruction_violations")?)
        .saturating_add(count("domain_crossing_violations")?)
        .saturating_add(count("ir_drop_violations")?.max(count("ir_violations")?))
        .saturating_add(count("drc_violations")?);
    Ok(details
        .max(count("total_violations")?)
        .max(count("violations")?))
}

pub(super) fn pdn_evidence(report: &Value, exit: Option<i32>) -> Result<Evidence> {
    if !report.is_object() {
        return Err(Error::new(
            "DESIGN_CHECK_PROTOCOL",
            "incomplete pdn tool report",
        ));
    }
    let total_violations = pdn_violations(report)?;
    let verified = (report["ok"] == true || report["status"] == "passed")
        && report.get("ok").is_none_or(|ok| ok == true)
        && report.get("status").is_none_or(|status| status == "passed");
    let ok = verified
        && report.get("error").is_none_or(Value::is_null)
        && total_violations == 0
        && exit == Some(0);
    let mut metrics = scalar_metrics(report);
    metrics.insert("engine".into(), json!("rustroad"));
    metrics.insert("scope".into(), json!("declarative_pdn"));
    let fallback = if total_violations > 0 {
        format!("{total_violations} PDN validation violation(s)")
    } else {
        "declarative PDN generation or validation failed".into()
    };
    let message = report_error_message(report, &fallback);
    Ok(findings(Value::Object(metrics), ok, "PDN_CHECK", message))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RefereeReport {
    schema: String,
    checks: BTreeMap<String, RefereeCheck>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RefereeCheck {
    passed: bool,
    violations: usize,
}

/// Older receipt writers could label partially evaluated DRVs as passing.
/// Recheck the fields that distinguish complete proof and timing coverage.
pub(super) fn consistent_pass(step: &str, row: &Evidence) -> bool {
    if row.error.is_some() {
        return false;
    }
    let metrics = &row.metrics;
    match step {
        "lint" => metrics["errors"].as_u64() == Some(0) && metrics["warnings"].is_u64(),
        "lec" | "lec_routed" => {
            metrics["status"] == "equivalent"
                && metrics["proof_outputs"].is_u64()
                && metrics["matched_state_bits"].is_u64()
        }
        "sta" => ["tt", "ss", "ff"].iter().all(|corner| {
            let result = &metrics[corner];
            let timing = &result["metrics"];
            result["verdict"] == "passed"
                && result["error"].is_null()
                && [
                    "drv_status",
                    "max_transition_status",
                    "max_capacitance_status",
                    "max_fanout_status",
                ]
                .iter()
                .all(|key| timing[key] == "met")
                && [
                    "violating_endpoints",
                    "hold_violating_endpoints",
                    "max_transition_violating",
                    "max_capacitance_violating",
                    "max_fanout_violating",
                ]
                .iter()
                .all(|key| timing[key].as_u64() == Some(0))
        }),
        _ => true,
    }
}

/// Summarize the named evidence receipts in a flow output directory.
pub fn report_manufacturability(
    directory: &Path,
    output: Option<&Path>,
    verify: VerifyMode,
) -> Result<CheckReport> {
    let flow_root = if directory.file_name().is_some_and(|name| name == "steps") {
        directory.parent().unwrap_or(directory)
    } else {
        directory
    };
    let locked = flow_root
        .join(".design-flow-owner")
        .is_file()
        .then(|| {
            fs::canonicalize(flow_root)
                .map_err(Error::from)
                .and_then(|path| storage::Output::acquire(&path))
        })
        .transpose()?;
    let steps = if directory.join("steps").is_dir() {
        directory.join("steps")
    } else {
        directory.to_path_buf()
    };
    // The last run selects the applicable receipts. Disabled checks can still
    // have perfectly valid artifacts left over from an older, broader run.
    let summary_path = flow_root.join("flow-receipt.json");
    let summary = if storage::ensure_kind(&summary_path, false)? || locked.is_some() {
        let value: Value = serde_json::from_slice(&read_bytes(&summary_path, RECEIPT_LIMIT)?)?;
        if value["schema"] != REPORT_SCHEMA
            || value["command"] != "rusteda flow run"
            || !value["steps"].is_array()
        {
            return Err(Error::new("DESIGN_STEP_RECEIPT", "invalid flow receipt"));
        }
        let mut ids = BTreeSet::new();
        for row in value["steps"].as_array().into_iter().flatten() {
            if !row["step"].as_str().is_some_and(|id| ids.insert(id))
                || !matches!(
                    row["status"].as_str(),
                    Some("cached" | "completed" | "failed" | "partial" | "blocked" | "skipped")
                )
            {
                return Err(Error::new(
                    "DESIGN_STEP_RECEIPT",
                    "invalid or duplicate flow step",
                ));
            }
        }
        Some(value)
    } else {
        None
    };
    let referee = verify == VerifyMode::Referee
        || summary
            .as_ref()
            .is_some_and(|s| s["verify_mode"] == "referee");
    let mut evidence = BTreeMap::new();
    for &id in checks::REQUIRED_REPORTS
        .iter()
        .chain(checks::LOGIC_REPORTS)
        .chain(referee.then_some(&"referee"))
        .chain(["pdn", "compile_srams"].iter())
    {
        let path = steps.join(format!("{id}.receipt.json"));
        let selected = summary
            .as_ref()
            .and_then(|s| s["steps"].as_array()?.iter().find(|row| row["step"] == id));
        if let Some(run) = &summary {
            let enabled = match id {
                "lint" => run["lint"] == true,
                "lec" | "lec_routed" => run["lec"] == true,
                "pdn" => run["pdn"] == true,
                "compile_srams" => run["infer_sram"] == true,
                _ => true,
            };
            if !enabled && checks::LOGIC_REPORTS.contains(&id) {
                evidence.insert(id.into(), Evidence::skipped());
                continue;
            }
            if selected.is_none() {
                if enabled {
                    evidence.insert(
                        id.into(),
                        Evidence {
                            verdict: Verdict::Missing,
                            metrics: Value::Null,
                            error: None,
                        },
                    );
                }
                continue;
            }
        }
        if selected.is_some_and(|s| s["status"] == "skipped") {
            evidence.insert(id.into(), Evidence::skipped());
            continue;
        }
        if !storage::ensure_kind(&path, false)? {
            if selected.is_some() {
                evidence.insert(
                    id.into(),
                    Evidence {
                        verdict: Verdict::Missing,
                        metrics: Value::Null,
                        error: None,
                    },
                );
            }
            continue;
        }
        let row = match Receipt::from_path(&path, id) {
            Ok(receipt) => {
                let bounds = ResourceLimits::default();
                let mut expected = receipt
                    .inputs
                    .iter()
                    .filter_map(|(path, hash)| hash.as_ref().map(|hash| (path, hash)))
                    .chain(receipt.outputs.iter());
                if matches!(receipt.evidence.verdict, Verdict::Passed | Verdict::Partial)
                    && (receipt.outputs.is_empty()
                        || selected.is_some_and(|s| {
                            (s["status"] != "cached" && s["status"] != receipt.status)
                                || s["cache_key"].as_str() != receipt.cache_key.as_deref()
                                || s["evidence"] != json!(receipt.evidence)
                        })
                        || expected.any(|(path, hash)| {
                            Identity::artifact(path, &bounds).as_ref().ok() != Some(hash)
                        }))
                {
                    findings(
                        Value::Null,
                        false,
                        "DESIGN_ARTIFACT_CHANGED",
                        "check artifacts are missing or changed",
                    )
                } else {
                    receipt.evidence
                }
            }
            Err(error) => findings(Value::Null, false, error.code, error.message),
        };
        evidence.insert(id.into(), row);
    }
    let (report, markdown) = checks::manufacturability(evidence, referee);
    let output = output.unwrap_or(flow_root);
    fs::create_dir_all(output)?;
    storage::json(
        &output.join("manufacturability.json"),
        &report,
        RECEIPT_LIMIT,
    )?;
    storage::write(
        &output.join("manufacturability.md"),
        markdown.as_bytes(),
        RECEIPT_LIMIT,
    )?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_sdc_constrains_fanout_for_pdks_without_library_limit() {
        assert!(!generated_sdc("clk", 50.0, Pdk::Ihp).contains("set_max_fanout"));
        assert!(
            generated_sdc("clk", 50.0, Pdk::Sky130).contains("set_max_fanout 16 [current_design]")
        );
        assert!(
            generated_sdc("clk", 50.0, Pdk::Gf180).contains("set_max_fanout 16 [current_design]")
        );
    }

    #[test]
    fn sta_requires_each_drv_counter() {
        let report = json!({"schema": REPORT_SCHEMA, "ok": true, "metrics":{
            "violating_endpoints":0,"hold_violating_endpoints":0,
            "drv_status":"met","max_transition_status":"met","max_capacitance_status":"met","max_fanout_status":"met",
            "max_transition_violating":0,"max_capacitance_violating":0,"max_fanout_violating":0}});
        assert_eq!(
            native_evidence("sta", &report).unwrap().verdict,
            Verdict::Passed
        );
        let mut partial = report.clone();
        partial["metrics"]["drv_status"] = json!("partial");
        let partial_ev = native_evidence("sta", &partial).unwrap();
        assert_eq!(partial_ev.verdict, Verdict::Partial);
        let mut missing_status = report.clone();
        missing_status["metrics"]
            .as_object_mut()
            .unwrap()
            .remove("drv_status");
        assert!(native_evidence("sta", &missing_status).is_err());
        let mut cap = report.clone();
        cap["metrics"]["max_capacitance_status"] = json!("partial");
        assert_eq!(
            native_evidence("sta", &cap).unwrap().verdict,
            Verdict::Partial
        );
        cap["metrics"]["max_transition_violating"] = json!(1);
        assert_eq!(
            native_evidence("sta", &cap).unwrap().verdict,
            Verdict::Failed
        );
        assert_eq!(partial_ev.metrics["drv_status"], json!("partial"));
        for bad_status in ["unconstrained", "unchecked", "violated"] {
            let mut bad_st = report.clone();
            bad_st["metrics"]["drv_status"] = json!(bad_status);
            assert_eq!(
                native_evidence("sta", &bad_st).unwrap().verdict,
                Verdict::Failed
            );
        }
        for key in [
            "max_transition_violating",
            "max_capacitance_violating",
            "max_fanout_violating",
        ] {
            let mut bad = report.clone();
            bad["metrics"].as_object_mut().unwrap().remove(key);
            assert_eq!(
                native_evidence("sta", &bad).unwrap_err().code,
                "DESIGN_CHECK_PROTOCOL"
            );
            bad["metrics"][key] = json!(-1);
            assert!(native_evidence("sta", &bad).is_err());
            bad["metrics"][key] = Value::Null;
            bad["metrics"][key.replace("_violating", "_status")] = json!("unconstrained");
            assert!(
                native_evidence("sta", &bad)
                    .unwrap_err()
                    .message
                    .contains("unconstrained")
            );
            bad["metrics"][key] = json!(1);
            assert_eq!(
                native_evidence("sta", &bad).unwrap().verdict,
                Verdict::Failed
            );
        }
    }

    #[test]
    fn pdn_requires_positive_consistent_evidence_and_successful_exit() {
        for report in [
            json!({}),
            json!({"total_violations":0}),
            json!({"status":"failed"}),
            json!({"ok":true,"status":"unchecked"}),
            json!({"ok":false,"status":"passed"}),
            json!({"ok":true,"total_violations":0,"metrics":{"short_violations":[{}]}}),
        ] {
            assert_eq!(
                pdn_evidence(&report, Some(0)).unwrap().verdict,
                Verdict::Failed
            );
        }
        assert!(pdn_evidence(&json!({"ok":true,"open_nodes":"?"}), Some(0)).is_err());
        for report in [json!({"ok":true}), json!({"status":"passed"})] {
            assert_eq!(
                pdn_evidence(&report, Some(0)).unwrap().verdict,
                Verdict::Passed
            );
            assert_eq!(
                pdn_evidence(&report, Some(1)).unwrap().verdict,
                Verdict::Failed
            );
        }
    }

    #[test]
    fn pdn_does_not_add_aggregate_and_individual_counts() {
        let report = json!({"ok":false, "total_violations":4, "total_power_grid_violations":2,
            "open_nodes":2, "short_violations":[{}], "obstruction_violations":1});
        let evidence = pdn_evidence(&report, Some(0)).unwrap();
        assert_eq!(
            evidence.error.unwrap().message,
            "4 PDN validation violation(s)"
        );
    }

    #[test]
    fn referee_requires_all_independent_checks() {
        let mut report = json!({"schema":"rusteda.referee.v1","checks":{}});
        let required = ["drc", "antenna", "lvs", "sta"];
        for key in required {
            report["checks"][key] = json!({"passed":true,"violations":0});
        }
        assert_eq!(
            native_evidence("referee", &report).unwrap().verdict,
            Verdict::Passed
        );
        for key in required {
            let mut partial = report.clone();
            partial["checks"].as_object_mut().unwrap().remove(key);
            assert_eq!(
                native_evidence("referee", &partial).unwrap().verdict,
                Verdict::Failed
            );
        }
    }
}
