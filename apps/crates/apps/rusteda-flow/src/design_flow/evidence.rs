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
    design::{REPORT_SCHEMA, ResourceLimits, VerifyMode, read_bytes, read_text},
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

pub(super) fn generated_sdc(port: &str, period: f64) -> String {
    let delay = period * 0.1;
    format!(
        "{}set_input_delay -clock design_clock {delay} [all_inputs]\nset_output_delay -clock design_clock {delay} [all_outputs]\nset_propagated_clock [get_clocks design_clock]\n",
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
            let observed: BTreeMap<_, _> = [
                "wns_ns",
                "whs_ns",
                "violating_endpoints",
                "hold_violating_endpoints",
                "worst_setup_slack_ns",
                "worst_hold_slack_ns",
            ]
            .into_iter()
            .chain(drv)
            .filter_map(|name| metrics.get(name).map(|v| (name, v)))
            .collect();
            let setup = metrics
                .get("violating_endpoints")
                .and_then(Value::as_u64)
                .ok_or_else(protocol)?;
            let hold = metrics
                .get("hold_violating_endpoints")
                .and_then(Value::as_u64)
                .ok_or_else(protocol)?;
            let max_tran = metrics
                .get("max_transition_violating")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let max_cap = metrics
                .get("max_capacitance_violating")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let max_fanout = metrics
                .get("max_fanout_violating")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let drv_violations = max_tran.saturating_add(max_cap).saturating_add(max_fanout);
            let summary = if setup == 0 && hold == 0 && drv_violations > 0 {
                format!(
                    "setup/hold timing clean; {drv_violations} DRV violations \
                     (max_transition={max_tran}, max_capacitance={max_cap}, max_fanout={max_fanout})"
                )
            } else if drv_violations == 0 {
                format!("{setup} setup and {hold} hold timing violations (DRV clean)")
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
                    && setup == 0
                    && hold == 0
                    && drv_violations == 0,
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
                && ["drc", "antenna"].into_iter().all(|id| {
                    parsed
                        .checks
                        .get(id)
                        .is_some_and(|row| row.passed && row.violations == 0)
                })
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

fn pdn_violation_count(report: &Value, key: &str) -> u64 {
    let extract = |obj: &Value| {
        obj.get(key).map(|v| match v {
            Value::Number(n) => n.as_u64().unwrap_or(0),
            Value::Array(arr) => arr.len() as u64,
            _ => 0,
        })
    };
    extract(report)
        .or_else(|| report.get("metrics").and_then(extract))
        .unwrap_or(0)
}

pub(super) fn pdn_evidence(report: &Value, exit: Option<i32>) -> Result<Evidence> {
    if !report.is_object() {
        return Err(Error::new(
            "DESIGN_CHECK_PROTOCOL",
            "incomplete pdn tool report",
        ));
    }
    let status = report.get("status").and_then(Value::as_str);
    let violation_keys = [
        "total_violations",
        "short_violations",
        "obstruction_violations",
        "domain_crossing_violations",
        "total_power_grid_violations",
        "ir_drop_violations",
        "open_nodes",
        "floating_islands",
        "unconnected_instances",
        "em_violations",
        "ir_violations",
        "drc_violations",
        "violations",
    ];
    let total_violations: u64 = violation_keys
        .into_iter()
        .map(|k| pdn_violation_count(report, k))
        .fold(0, u64::saturating_add);
    let ok = report.get("ok").and_then(Value::as_bool) != Some(false)
        && !matches!(
            status,
            Some("failed" | "error" | "violations" | "unverified")
        )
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
    let _locked = flow_root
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
    let mut evidence = BTreeMap::new();
    for &id in checks::REQUIRED_REPORTS
        .iter()
        .chain((verify == VerifyMode::Referee).then_some(&"referee"))
        .chain(storage::ensure_kind(&steps.join("pdn.receipt.json"), false)?.then_some(&"pdn"))
    {
        let path = steps.join(format!("{id}.receipt.json"));
        if !storage::ensure_kind(&path, false)? {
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
    let (report, markdown) = checks::manufacturability(evidence, verify == VerifyMode::Referee);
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
