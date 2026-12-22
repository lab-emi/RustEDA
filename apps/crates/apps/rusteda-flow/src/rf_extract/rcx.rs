// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors
#![forbid(unsafe_code)]

use super::{Error, Path, PathBuf, Result, RfPartitionDoc, Value, fs, run_cmd_checked};
use std::fmt::Write as _;

pub(super) fn parse_rcx_report(stdout: &str, cuts: &[String]) -> Result<Value> {
    let report: Value = serde_json::from_str(stdout)
        .map_err(|e| Error::new("RF_RCX_PROTOCOL", format!("invalid RustRCX JSON: {e}")))?;
    let payload = report.get("payload").unwrap_or(&report);
    if report["ok"] == false || payload["status"] != "ok" {
        return Err(Error::new(
            "RF_RCX_PROTOCOL",
            "missing or failed RustRCX status",
        ));
    }
    if !cuts.is_empty() {
        let cut = &payload["cut_report"];
        if !cut["excluded_shapes"].is_u64()
            || !cut["overlapping_shapes"].is_u64()
            || !cut["cut_cells"]
                .as_array()
                .is_some_and(|cells| cuts.iter().all(|c| cells.iter().any(|cell| cell == c)))
        {
            return Err(Error::new(
                "RF_RCX_PROTOCOL",
                "incomplete RustRCX cut report",
            ));
        }
    }
    Ok(report)
}

pub(super) fn lvs_layout(
    partition: &RfPartitionDoc,
    rustrcx: &Path,
    rcx_args: &[String],
    top_gds: &Path,
    bbox_cdl: &str,
    output: &Path,
    logs: &Path,
) -> Result<PathBuf> {
    if partition.rcx_cut_cells.is_empty() {
        return Ok(top_gds.to_owned());
    }
    let dev_sp = output.join("active_lvs_dev.sp");
    let mut lvs_rcx_args = rcx_args.to_vec();
    let pos = lvs_rcx_args
        .windows(2)
        .position(|pair| pair[0] == "--out-spice")
        .ok_or_else(|| Error::new("RF_RCX_LVS_FAILED", "missing --out-spice"))?;
    lvs_rcx_args[pos + 1] = dev_sp.display().to_string();
    lvs_rcx_args.extend(["--mode".into(), "devices".into()]);
    if dev_sp.try_exists()? {
        fs::remove_file(&dev_sp)?;
    }
    let dev_report = run_cmd_checked(
        rustrcx,
        &lvs_rcx_args,
        output,
        &logs.join("rcx_lvs"),
        "RF_RCX_LVS_FAILED",
    )?;
    parse_rcx_report(&dev_report, &partition.rcx_cut_cells)?;
    let dev_text = fs::read_to_string(&dev_sp).map_err(|e| {
        Error::new(
            "RF_RCX_LVS_FAILED",
            format!("missing cut device netlist: {e}"),
        )
    })?;
    if dev_text.trim().is_empty() {
        return Err(Error::new("RF_RCX_LVS_FAILED", "empty cut device netlist"));
    }
    let mut combined = bbox_cdl.to_owned();
    for reg in &partition.em_regions {
        if reg.cell_name != reg.cdl_master {
            let pins: Vec<&str> = reg
                .ports
                .iter()
                .map(|p| p.schematic_pin.as_deref().unwrap_or(p.name.as_str()))
                .collect();
            let _ = writeln!(combined, ".SUBCKT {} {}", reg.cell_name, pins.join(" "));
            let _ = writeln!(combined, ".ENDS {}", reg.cell_name);
        }
    }
    combined.push('\n');
    combined.push_str(&dev_text);
    let bb_sp = output.join("active_lvs_blackbox.sp");
    fs::write(&bb_sp, combined)?;
    Ok(bb_sp)
}
