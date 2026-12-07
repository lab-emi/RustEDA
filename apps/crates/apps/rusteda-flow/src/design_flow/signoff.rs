// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{findings, passed, storage};
use crate::{
    checks::Evidence,
    design::{REPORT_SCHEMA, ResourceLimits, read_bytes, read_text, regular},
    error::{Error, Result},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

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
    let (suite, scope, violations_code, unverified_code) = match step {
        "drc_main" => (
            "main",
            "gds_main",
            "DRC_MAIN_VIOLATIONS",
            "DRC_MAIN_UNVERIFIED",
        ),
        "drc_antenna" => (
            "antenna",
            "gds_process_order",
            "DRC_ANTENNA_VIOLATIONS",
            "DRC_ANTENNA_UNVERIFIED",
        ),
        "check_latchup" => (
            "latchup",
            "gds_latchup",
            "LATCHUP_CHECK",
            "LATCHUP_UNVERIFIED",
        ),
        _ => return Err(protocol(step)),
    };
    if report["schema"] != REPORT_SCHEMA || report["pdk"] != pdk || report["suite"] != suite {
        return Err(protocol(step));
    }
    let status = report["status"].as_str().ok_or_else(|| protocol(step))?;
    let mut metrics = json!({
        "engine": "rustdrc", "scope": scope,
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

/// Stage the IHP standard-cell CDL for RustLVS, dropping redundant `w=`/`l=`
/// parameters on `dantenna`/`dpantenna` diode cards when matching `a=` and `p=`
/// (area and perimeter) are already present. RustRCX extracts IHP antenna
/// diodes with `a` and `p`, which uniquely determine `{w, l}` for a rectangle,
/// while the PDK CDL declares both forms.
pub(super) fn normalize_ihp_cell_cdl(
    source: &Path,
    output: &Path,
    bounds: &ResourceLimits,
) -> Result<()> {
    let text = read_text(source, bounds)?;
    let mut out = String::with_capacity(text.len());
    let mut lines = text.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        let mut statement = line.to_owned();
        while let Some(rest) = lines.next_if(|next| next.trim_start().starts_with('+')) {
            statement.push_str(rest);
        }
        let trimmed = statement.trim_start();
        let keyword = trimmed.split_whitespace().next().unwrap_or_default();
        if keyword.eq_ignore_ascii_case(".include") || keyword.eq_ignore_ascii_case(".inc") {
            let rewritten = resolve_cdl_include(source, &statement)?;
            out.push_str(&rewritten);
        } else if keyword.starts_with(['D', 'd'])
            && let Some(rewritten) = normalize_ihp_diode_card(&statement)
        {
            out.push_str(&rewritten);
        } else {
            out.push_str(&statement);
        }
        if out.len() as u64 > bounds.max_text_bytes {
            return Err(Error::new(
                "DESIGN_BUDGET",
                "normalized LVS cell CDL exceeds text budget",
            ));
        }
    }
    storage::write(output, out.as_bytes(), bounds.max_text_bytes)
}

/// Stage the SKY130 standard-cell SPICE/CDL netlist for RustLVS, converting
/// Magic/ngspice `scale=1e-6` MOSFET/resistor `w=`/`l=` (`>= 1e-3`, e.g.
/// `w=420000u`) and picometer diode `perim=`/`area=` parameters into standard
/// SI meters while leaving already-SI netlists untouched.
pub(super) fn normalize_sky130_cell_spice(
    source: &Path,
    output: &Path,
    bounds: &ResourceLimits,
) -> Result<()> {
    let text = read_text(source, bounds)?;
    let mut out = String::with_capacity(text.len());
    let mut lines = text.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        let mut statement = line.to_owned();
        while let Some(rest) = lines.next_if(|next| next.trim_start().starts_with('+')) {
            statement.push_str(rest);
        }
        let trimmed = statement.trim_start();
        let keyword = trimmed.split_whitespace().next().unwrap_or_default();
        if keyword.eq_ignore_ascii_case(".include") || keyword.eq_ignore_ascii_case(".inc") {
            let rewritten = resolve_cdl_include(source, &statement)?;
            out.push_str(&rewritten);
        } else if keyword.starts_with(['X', 'x', 'M', 'm', 'D', 'd', 'R', 'r'])
            && let Some(rewritten) = normalize_sky130_device_card(&statement)
        {
            out.push_str(&rewritten);
        } else {
            out.push_str(&statement);
        }
        if out.len() as u64 > bounds.max_text_bytes {
            return Err(Error::new(
                "DESIGN_BUDGET",
                "normalized LVS cell SPICE exceeds text budget",
            ));
        }
    }
    storage::write(output, out.as_bytes(), bounds.max_text_bytes)
}

fn normalize_sky130_device_card(statement: &str) -> Option<String> {
    let tokens: Vec<&str> = statement
        .split_whitespace()
        .filter(|&tok| tok != "+")
        .collect();
    if tokens.len() < 4 {
        return None;
    }
    let mut changed = false;
    let mut rebuilt = Vec::with_capacity(tokens.len());
    for tok in tokens {
        if let Some((key, val)) = tok.split_once('=')
            && let Some(parsed) = parse_spice_number(val)
            && parsed > 0.0
        {
            let scaled = match key.to_ascii_lowercase().as_str() {
                "w" | "l" if parsed >= 1e-3 => Some(parsed * 1e-6),
                "perim" | "p" | "pj" if parsed >= 1e3 => Some(parsed * 1e-12),
                "area" | "a" if parsed >= 1e6 => Some(parsed * 1e-24),
                _ => None,
            };
            if let Some(si) = scaled {
                rebuilt.push(format!("{key}={si:.9e}"));
                changed = true;
                continue;
            }
        }
        rebuilt.push(tok.to_owned());
    }
    changed.then(|| format!("{}\n", rebuilt.join(" ")))
}

fn resolve_cdl_include(source: &Path, statement: &str) -> Result<String> {
    let joined: String = statement
        .lines()
        .enumerate()
        .map(|(i, line)| {
            let t = line.trim();
            if i == 0 {
                t
            } else {
                t.strip_prefix('+').unwrap_or(t).trim_start()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let (keyword, rest) = joined
        .split_once(char::is_whitespace)
        .unwrap_or((joined.as_str(), ""));
    let arg = rest.trim();
    let target = match arg.as_bytes().first() {
        Some(q @ (b'\'' | b'"')) => arg[1..].split_once(char::from(*q)).map(|(name, _)| name),
        Some(_) => arg.split_whitespace().next(),
        None => None,
    }
    .filter(|name| !name.is_empty())
    .ok_or_else(|| {
        Error::new(
            "PDK_ASSET",
            format!("invalid SPICE include in {}", source.display()),
        )
    })?;
    let resolved = regular(&source.with_file_name(target))
        .map_err(|error| Error::new("PDK_ASSET", error.message))?;
    Ok(format!("{keyword} \"{}\"\n", resolved.display()))
}

fn normalize_ihp_diode_card(statement: &str) -> Option<String> {
    let tokens: Vec<&str> = statement
        .split_whitespace()
        .filter(|&tok| tok != "+")
        .collect();
    if tokens.len() < 6 {
        return None;
    }
    let model = tokens[3];
    if !model.eq_ignore_ascii_case("dantenna") && !model.eq_ignore_ascii_case("dpantenna") {
        return None;
    }
    let mut w = None;
    let mut l = None;
    let mut a = None;
    let mut p = None;
    for &tok in &tokens[4..] {
        let Some((key, val)) = tok.split_once('=') else {
            continue;
        };
        let parsed = parse_spice_number(val)?;
        match key.to_ascii_lowercase().as_str() {
            "w" => w = Some(parsed),
            "l" => l = Some(parsed),
            "a" | "area" => a = Some(parsed),
            "p" | "perim" | "pj" => p = Some(parsed),
            _ => {}
        }
    }
    let (Some(w), Some(l), Some(a), Some(p)) = (w, l, a, p) else {
        return None;
    };
    if w <= 0.0 || l <= 0.0 || a <= 0.0 || p <= 0.0 {
        return None;
    }
    let expected_a = w * l;
    let expected_p = 2.0 * (w + l);
    if ((expected_a - a) / a).abs() > 0.01 || ((expected_p - p) / p).abs() > 0.01 {
        return None;
    }
    let kept: Vec<&str> = tokens
        .into_iter()
        .enumerate()
        .filter(|&(idx, tok)| {
            if idx < 4 {
                return true;
            }
            !tok.split_once('=')
                .is_some_and(|(k, _)| k.eq_ignore_ascii_case("w") || k.eq_ignore_ascii_case("l"))
        })
        .map(|(_, tok)| tok)
        .collect();
    Some(format!("{}\n", kept.join(" ")))
}

fn parse_spice_number(raw: &str) -> Option<f64> {
    let s = raw.trim();
    let split = s
        .char_indices()
        .find(|&(_, c)| !(c.is_ascii_digit() || matches!(c, '.' | '+' | '-' | 'e' | 'E')))
        .map_or(s.len(), |(i, _)| i);
    let (num, suffix) = s.split_at(split);
    let value: f64 = num.parse().ok()?;
    let scale = match suffix.to_ascii_lowercase().as_str() {
        "" => 1.0,
        "f" => 1e-15,
        "p" => 1e-12,
        "n" => 1e-9,
        "u" => 1e-6,
        "m" => 1e-3,
        "k" => 1e3,
        "meg" => 1e6,
        "g" => 1e9,
        "t" => 1e12,
        "mil" => 25.4e-6,
        _ => return None,
    };
    let scaled = value * scale;
    scaled.is_finite().then_some(scaled)
}

/// Extract the `tt` per-instance static power table for `rustroad ir-drop`.
/// Foundry passive-pin Liberty tables (such as IHP `sg13g2_antennanp`) use
/// opposite-sign rise/fall internal energies that cancel over full cycles but
/// can leave a tiny negative half-cycle `internal_w` over a finite VCD trace;
/// clamp only those passive half-cycle cells to their non-negative `leakage_w`.
pub(super) fn ir_power_table(
    power_report: &Path,
    output: &Path,
    bounds: &ResourceLimits,
) -> Result<()> {
    let invalid = || Error::new("DESIGN_IR_POWER", "invalid or incomplete tt power report");
    let report: Value = serde_json::from_slice(&read_bytes(power_report, bounds.max_text_bytes)?)?;
    let corners = report["corners"].as_array().ok_or_else(invalid)?;
    let tt = corners
        .iter()
        .find(|row| row["corner"] == "tt")
        .ok_or_else(invalid)?;
    let instances = tt["instances"].as_array().ok_or_else(invalid)?;
    bounds.records(instances.len(), "IR power instances")?;
    let mut table = BTreeMap::new();
    for row in instances {
        let name = row["name"].as_str().ok_or_else(invalid)?;
        let internal = row["internal_w"]
            .as_f64()
            .filter(|v| v.is_finite())
            .ok_or_else(invalid)?;
        let switching = row["switching_w"]
            .as_f64()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .ok_or_else(invalid)?;
        let leakage = row["leakage_w"]
            .as_f64()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .ok_or_else(invalid)?;
        let total = row["total_w"]
            .as_f64()
            .filter(|v| v.is_finite())
            .ok_or_else(invalid)?;
        let watts = if total >= 0.0 {
            total
        } else if internal < 0.0 {
            let _ = switching;
            leakage
        } else {
            return Err(Error::new(
                "DESIGN_IR_POWER",
                format!("unexpected negative power for {name}"),
            ));
        };
        if table.insert(name.to_owned(), watts).is_some() {
            return Err(invalid());
        }
    }
    storage::json(output, &table, bounds.max_text_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ihp_diode_normalization_strips_only_consistent_redundant_wl() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("stdcell.cdl");
        let dst = dir.path().join("norm.cdl");
        std::fs::write(
            &src,
            ".SUBCKT sg13g2_antennanp A VDD VSS\n\
             DD1 VSS A dantenna m=1 w=780n l=780n a=608.4f p=3.12u\n\
             DD0 A VDD dpantenna m=1 w=1.05u l=1.34u a=1.407p p=4.78u\n\
             DD2 VSS A dantenna m=1 w=780n l=780n a=999f p=3.12u\n\
             MN0 Y A VSS VSS sg13_lv_nmos w=740n l=130n\n\
             .ENDS\n",
        )
        .unwrap();
        normalize_ihp_cell_cdl(&src, &dst, &ResourceLimits::default()).unwrap();
        let out = std::fs::read_to_string(&dst).unwrap();
        assert!(out.contains("DD1 VSS A dantenna m=1 a=608.4f p=3.12u\n"));
        assert!(out.contains("DD0 A VDD dpantenna m=1 a=1.407p p=4.78u\n"));
        // Inconsistent a != w*l is preserved verbatim so LVS still catches CDL errors.
        assert!(out.contains("DD2 VSS A dantenna m=1 w=780n l=780n a=999f p=3.12u\n"));
        // MOSFETs are untouched.
        assert!(out.contains("MN0 Y A VSS VSS sg13_lv_nmos w=740n l=130n\n"));
    }

    #[test]
    fn sky130_spice_normalization_scales_magic_units_to_si() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("stdcell.spice");
        let dst = dir.path().join("norm.spice");
        std::fs::write(
            &src,
            ".subckt sky130_fd_sc_hd__diode_2 DIODE VGND VNB VPB VPWR\n\
             XD0 VNB DIODE sky130_fd_pr__diode_pw2nd_05v5 perim=2.64e+06 area=4.347e+11\n\
             X0 VGND A Y VNB sky130_fd_pr__nfet_01v8 w=420000u l=150000u\n\
             X1 VGND A Y VNB sky130_fd_pr__nfet_01v8 w=0.42u l=0.15u\n\
             .ends\n",
        )
        .unwrap();
        normalize_sky130_cell_spice(&src, &dst, &ResourceLimits::default()).unwrap();
        let out = std::fs::read_to_string(&dst).unwrap();
        assert!(out.contains("perim=2.640000000e-6 area=4.347000000e-13"));
        assert!(out.contains("w=4.200000000e-7 l=1.500000000e-7"));
        // Already-SI cards are left verbatim.
        assert!(out.contains("X1 VGND A Y VNB sky130_fd_pr__nfet_01v8 w=0.42u l=0.15u\n"));
    }

    #[test]
    fn ir_power_table_clamps_only_negative_passive_internal_power() {
        let dir = tempfile::tempdir().unwrap();
        let report = dir.path().join("report.json");
        let out = dir.path().join("power-tt.json");
        std::fs::write(
            &report,
            json!({
                "corners": [{
                    "corner": "tt",
                    "instances": [
                        {"name": "u0", "internal_w": 1e-6, "switching_w": 2e-6, "leakage_w": 1e-9, "total_w": 3.001e-6},
                        {"name": "diode0", "internal_w": -3.47e-9, "switching_w": 0.0, "leakage_w": 8.17e-12, "total_w": -3.46e-9}
                    ]
                }]
            })
            .to_string(),
        )
        .unwrap();
        ir_power_table(&report, &out, &ResourceLimits::default()).unwrap();
        let table: BTreeMap<String, f64> =
            serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
        assert_eq!(table["u0"], 3.001e-6);
        assert_eq!(table["diode0"], 8.17e-12);
    }

    #[test]
    fn drc_latchup_suite_evidence_validates_clean_and_violating_reports() {
        let clean = json!({
            "schema": REPORT_SCHEMA, "ok": true, "status": "clean",
            "pdk": "ihp-sg13g2", "suite": "latchup", "deck": "IHP", "top": "top",
            "rules_evaluated": 2, "total_violations": 0, "rule_counts": {}, "violations": [],
            "diagnostic": null
        });
        let ev = drc("check_latchup", &clean, "ihp-sg13g2", "top", Some(0)).unwrap();
        assert_eq!(ev.verdict, crate::checks::Verdict::Passed);
        assert_eq!(ev.metrics["scope"], "gds_latchup");

        let bad = json!({
            "schema": REPORT_SCHEMA, "ok": false, "status": "violations",
            "pdk": "ihp-sg13g2", "suite": "latchup", "deck": "IHP", "top": "top",
            "rules_evaluated": 2, "total_violations": 1, "rule_counts": {"LU.a": 1},
            "violations": [{"rule": "LU.a"}], "diagnostic": null
        });
        let ev = drc("check_latchup", &bad, "ihp-sg13g2", "top", Some(1)).unwrap();
        assert_eq!(ev.verdict, crate::checks::Verdict::Failed);
        assert_eq!(ev.error.unwrap().code, "LATCHUP_CHECK");
    }
}
