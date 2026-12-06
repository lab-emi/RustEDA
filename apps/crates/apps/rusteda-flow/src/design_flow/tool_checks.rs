// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{findings, storage};
use crate::{
    checks::Evidence,
    design::{REPORT_SCHEMA, ResourceLimits},
    error::{Error, Result},
};
use serde_json::{Value, json};
use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

pub(super) fn gold_sources(
    files: &[PathBuf],
    output: &Path,
    bounds: &ResourceLimits,
) -> Result<()> {
    let mut source = String::new();
    for path in files {
        let path = path
            .to_str()
            .filter(|s| !s.contains(['"', '\\', '\n', '\r']))
            .ok_or_else(|| {
                Error::new(
                    "DESIGN_LEC_INPUT",
                    "RTL path cannot be represented as a Verilog include",
                )
            })?;
        writeln!(source, "`include \"{path}\"").unwrap();
    }
    storage::write(output, source.as_bytes(), bounds.max_text_bytes)
}

pub(super) fn evidence(
    step: &str,
    report: &Value,
    exit: Option<i32>,
    vcd: Option<&Path>,
) -> Result<Evidence> {
    let invalid = || {
        Error::new(
            "DESIGN_CHECK_PROTOCOL",
            format!("inconsistent {step} tool receipt"),
        )
    };
    if report["schema"] != REPORT_SCHEMA {
        return Err(invalid());
    }
    let ok = report["ok"].as_bool().ok_or_else(invalid)?;
    let metrics = match step {
        "lint" => {
            let summary = &report["summary"];
            let errors = summary["errors"].as_u64().ok_or_else(invalid)?;
            let warnings = summary["warnings"].as_u64().ok_or_else(invalid)?;
            let diagnostics = report["diagnostics"].as_array().ok_or_else(invalid)?;
            if ok != (errors == 0)
                || errors.checked_add(warnings) != Some(diagnostics.len() as u64)
                || exit != Some(i32::from(!ok))
            {
                return Err(invalid());
            }
            return Ok(findings(
                summary.clone(),
                ok,
                "RTL_LINT",
                format!("{errors} RTL lint errors"),
            ));
        }
        "lec" | "lec_routed" => {
            let status = report["status"].as_str().ok_or_else(invalid)?;
            if !matches!(
                (status, ok, exit),
                ("equivalent", true, Some(0))
                    | ("not_equivalent", false, Some(1))
                    | ("unverified", false, Some(2))
            ) || !report["proof_outputs"].is_u64()
                || !report["matched_state_bits"].is_u64()
            {
                return Err(invalid());
            }
            json!({
                "status": status, "proof_outputs": report["proof_outputs"],
                "matched_state_bits": report["matched_state_bits"], "code": report["code"],
            })
        }
        "sim" => {
            let failures = report["assertions_failed"].as_u64().ok_or_else(invalid)?;
            let bytes = report["vcd_bytes"].as_u64().ok_or_else(invalid)?;
            let violations = report["timing_violations"]
                .as_array()
                .ok_or_else(invalid)?
                .len();
            if report["passed"] != ok
                || !report["events_processed"].is_u64()
                || report["assertions"]
                    .as_array()
                    .map(|rows| rows.len() as u64)
                    != Some(failures)
                || ok != (failures == 0 && violations == 0 && report["error"].is_null())
                || ok != (exit == Some(0))
                || (vcd.is_none() && bytes != 0)
            {
                return Err(invalid());
            }
            if ok
                && let Some(vcd) = vcd
                && (bytes == 0 || fs::metadata(vcd)?.len() != bytes)
            {
                return Err(invalid());
            }
            json!({
                "assertions_failed": failures, "timing_violations": violations,
                "sim_time_ps": report["sim_time_ps"], "events_processed": report["events_processed"],
                "vcd_bytes": bytes, "error": report["error"],
            })
        }
        _ => return Err(invalid()),
    };
    let (code, message) = if step == "sim" {
        (
            "SIMULATION_FAILED",
            report["error"]["message"]
                .as_str()
                .unwrap_or("simulation assertions or timing checks failed"),
        )
    } else {
        (
            "LEC_CHECK",
            report["message"]
                .as_str()
                .unwrap_or("logic equivalence was not proved"),
        )
    };
    Ok(findings(metrics, ok, code, message))
}
