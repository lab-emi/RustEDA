// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{findings, passed};
use crate::{
    checks::Evidence,
    design::REPORT_SCHEMA,
    error::{Error, Result},
};
use serde_json::{Value, json};

pub(super) const OVERLAYS: [(&str, &str); 3] = [
    ("drc_main", "drc_main_overlay.json"),
    ("drc_antenna", "drc_antenna_overlay.json"),
    ("lvs", "lvs_overlay.json"),
];

fn protocol(step: &str) -> Error {
    Error::new(
        "DESIGN_CHECK_PROTOCOL",
        format!("inconsistent {step} tool receipt"),
    )
}

fn tool_error(report: &Value) -> Option<String> {
    let code = report["code"]
        .as_str()?
        .chars()
        .take(128)
        .collect::<String>();
    let message = report["message"]
        .as_str()?
        .chars()
        .take(1024)
        .collect::<String>();
    Some(format!("{code} {message}"))
}

pub(super) fn drc(
    step: &str,
    report: &Value,
    pdk: &str,
    top: &str,
    exit: Option<i32>,
) -> Result<Evidence> {
    let (suite, violations_code, unverified_code) = match step {
        "drc_main" => ("main", "DRC_MAIN_VIOLATIONS", "DRC_MAIN_UNVERIFIED"),
        "drc_antenna" => (
            "antenna",
            "DRC_ANTENNA_VIOLATIONS",
            "DRC_ANTENNA_UNVERIFIED",
        ),
        _ => return Err(protocol(step)),
    };
    if report["schema"] != REPORT_SCHEMA || report["pdk"] != pdk || report["suite"] != suite {
        return Err(protocol(step));
    }
    let status = report["status"].as_str().ok_or_else(|| protocol(step))?;
    let mut metrics = json!({
        "engine": "rustdrc", "scope": if suite == "antenna" { "gds_process_order" } else { "gds_main" },
        "pdk": pdk, "top": top, "suite": suite, "status": status,
    });
    if status == "unverified" && report["ok"] == false && exit == Some(2) {
        let error = tool_error(&report["diagnostic"]).ok_or_else(|| protocol(step))?;
        return Ok(findings(metrics, false, unverified_code, error));
    }
    let Some(total) = report["total_violations"].as_u64() else {
        return Err(protocol(step));
    };
    let Some(rules) = report["rules_evaluated"].as_u64().filter(|n| *n > 0) else {
        return Err(protocol(step));
    };
    let counts = report["rule_counts"].as_object().and_then(|counts| {
        counts
            .values()
            .try_fold(0u64, |sum, n| sum.checked_add(n.as_u64()?))
    });
    let clean = total == 0;
    if report["top"] != top
        || !report["deck"].is_string()
        || !report["diagnostic"].is_null()
        || counts != Some(total)
        || report["violations"]
            .as_array()
            .map(|rows| rows.len() as u64)
            != Some(total)
        || report["ok"] != clean
        || status != if clean { "clean" } else { "violations" }
        || exit != Some(i32::from(!clean))
    {
        return Err(protocol(step));
    }
    metrics["deck"] = report["deck"].clone();
    metrics["rules_evaluated"] = json!(rules);
    metrics["total_violations"] = json!(total);
    metrics["rule_counts"] = report["rule_counts"].clone();
    Ok(findings(
        metrics,
        clean,
        violations_code,
        format!("{total} violations in the native {suite} suite"),
    ))
}

pub(super) fn lvs(report: &Value, exit: Option<i32>) -> Result<Evidence> {
    let invalid = || protocol("lvs");
    let status = report["verdict"].as_str().ok_or_else(invalid)?;
    if report["schema"] != REPORT_SCHEMA {
        return Err(invalid());
    }
    let mut metrics =
        json!({"engine": "rustlvs", "scope": "gds_vs_powered_verilog", "status": status});
    for key in [
        "subcircuits_matched",
        "devices_layout",
        "devices_schematic",
        "nets_layout",
        "nets_schematic",
    ] {
        metrics[key] = json!(report[key].as_u64().ok_or_else(invalid)?);
    }
    let mismatches = report["mismatches"].as_array().ok_or_else(invalid)?.len();
    let erc_issues = report["erc_issues"].as_array().ok_or_else(invalid)?.len();
    metrics["mismatches"] = json!(mismatches);
    let evidence = match (status, exit, report["ok"].as_bool()) {
        ("pass", Some(0), Some(true))
            if mismatches == 0
                && erc_issues == 0
                && report["error"].is_null()
                && metrics["subcircuits_matched"] != 0 =>
        {
            passed(metrics)
        }
        ("fail", Some(1), Some(false)) if mismatches > 0 && report["error"].is_null() => findings(
            metrics,
            false,
            "LVS_MISMATCH",
            format!("{mismatches} layout-versus-schematic mismatches"),
        ),
        ("unverified", Some(2), Some(false)) => {
            let error = tool_error(&report["error"]).ok_or_else(invalid)?;
            findings(metrics, false, "LVS_UNVERIFIED", error)
        }
        _ => return Err(invalid()),
    };
    Ok(evidence)
}

pub(super) fn closure(report: &Value, pdk: &str, base: &str, head: &str) -> Result<Evidence> {
    let invalid = || protocol("close_antenna");
    let status = report["status"].as_str().ok_or_else(invalid)?;
    let mut metrics = json!({
        "engine": "rustroad", "status": status, "base_rev": base, "new_rev": head
    });
    for key in [
        "violations_before",
        "violations_after",
        "diodes_inserted",
        "metal_jumpers_applied",
        "via_offsets_applied",
        "rounds",
        "partial_model_nets",
    ] {
        metrics[key] = json!(report[key].as_u64().ok_or_else(invalid)?);
    }
    if report["schema"] != REPORT_SCHEMA
        || report["engine"] != "rustroad"
        || report["command"] != "rustroad close-antenna"
        || report["ok"] != true
        || report["pdk"] != pdk
        || report["base_rev"] != base
        || report["new_rev"] != head
        || !matches!(status, "closed" | "partial" | "unresolved")
        || (status == "unresolved") != (metrics["violations_after"] != 0)
    {
        return Err(invalid());
    }
    // The exported HEAD is usable after a successful transaction. The GDS
    // antenna suite supplies the final verdict for incomplete route models too.
    Ok(passed(metrics))
}
