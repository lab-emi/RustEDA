// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Unified Layout+EM co-simulation orchestrator (`rusteda flow rf-extract`).
//!
//! Reads a schematic (`.rschem`), layout (`.rlayout`), and `rusteda.rf-partition.v1`
//! manifest; partitions active cores (`rustrcx extract-gds --cut`) from passive EM regions
//! (`rustems solve --out-spice --out-overlay`); proves zero double-counting via
//! [`DoubleCountReceipt`]; checks 1-to-1 pin bijection; stitches frequency-domain (`Y`
//! Touchstone for `.sp`/`.hb`) and time-domain (DC-exact passive VF `X` for `.tran`/`.pss`)
//! netlists; and optionally invokes `rustschem lvs` against per-cell EM blackbox masters.
#![forbid(unsafe_code)]

use crate::{
    design_flow::native_process,
    engine,
    error::{Error, Result},
    process::ProcessLimits,
};
use rusteda_rf_contract::{
    DoubleCountReceipt, EM_PORT_SCHEMA, EmFillPolicy, EmPortBijection, EmPortDoc, EmSolverTier,
    RF_PARTITION_SCHEMA, RfEmRegionBinding, RfExtractReceipt, RfPartitionDoc, RfPartitionMode,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

/// Options passed to [`run_rf_extract`].
#[derive(Clone, Debug)]
pub struct RfExtractOptions {
    pub schematic: PathBuf,
    pub layout: PathBuf,
    pub partition: PathBuf,
    pub output: PathBuf,
    pub cache_dir: Option<PathBuf>,
    pub dbu_per_micron: i64,
    pub include_dummy_fill: bool,
    pub skip_lvs: bool,
    pub device: Option<String>,
    pub threads: Option<usize>,
    pub dry_run: bool,
    pub tools: RfToolOverrides,
}

/// Optional explicit binary paths (defaults probe `.work/target/<Module>/release/` then `PATH`).
#[derive(Clone, Debug, Default)]
pub struct RfToolOverrides {
    pub rustschem: Option<PathBuf>,
    pub rustlayout: Option<PathBuf>,
    pub rustems: Option<PathBuf>,
    pub rustrcx: Option<PathBuf>,
    pub rustlvs: Option<PathBuf>,
}

/// Extracted artifact pair produced by `RustEMS` for one region or coupled passive network.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EmRegionArtifact {
    pub region_id: String,
    pub cell_name: String,
    pub cdl_master: String,
    pub cache_key: String,
    pub cache_hit: bool,
    pub touchstone_path: String,
    pub vf_spice_path: String,
    pub overlay_path: String,
    pub vf_subckt_name: String,
    pub vf_has_ref_pin: bool,
    pub port_names: Vec<String>,
    pub reference_net: String,
}

/// Minimal `X` stub entry parsed from a SPICE/CDL netlist for pin-bijection verification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedSubcktCall {
    pub instance: String,
    pub master: String,
    pub pins: Vec<String>,
}

fn find_companion(explicit: Option<&Path>, rel: &str, name: &str) -> Result<PathBuf> {
    if let Some(p) = explicit {
        return engine::resolve_tool(p);
    }
    let local = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find_map(|dir| {
            let candidate = dir.join(rel);
            candidate.is_file().then_some(candidate)
        });
    engine::resolve_tool(&local.unwrap_or_else(|| PathBuf::from(name)))
}

fn sha256_bytes(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

fn sha256_file(path: &Path) -> Result<String> {
    let bytes = fs::read(path)?;
    Ok(sha256_bytes(&bytes))
}

fn tier_flag(tier: EmSolverTier) -> &'static str {
    match tier {
        EmSolverTier::Auto => "auto",
        EmSolverTier::Peec => "peec",
        EmSolverTier::FullWave => "full-wave",
    }
}

/// Computes a deterministic content-addressed cache key for an EM region solve.
pub fn compute_em_cache_key(
    gds_sha: &str,
    ports_sha: &str,
    pdk: &str,
    region: &RfEmRegionBinding,
    include_dummy_fill: bool,
) -> String {
    let payload = json!({
        "gds_sha": gds_sha,
        "ports_sha": ports_sha,
        "pdk": pdk,
        "tier": tier_flag(region.tier),
        "f_start_ghz": region.f_start_ghz,
        "f_stop_ghz": region.f_stop_ghz,
        "points": region.points,
        "afs": region.afs,
        "include_dc": region.include_dc,
        "fill_policy": region.fill_policy,
        "include_dummy_fill": include_dummy_fill,
    });
    sha256_bytes(payload.to_string().as_bytes())
        .trim_start_matches("sha256:")
        .to_owned()
}

/// Parses `X<inst> <p1> <p2> ... <master> [k=v...]` lines (joining `+` continuations).
pub fn parse_subckt_calls(spice_text: &str) -> Vec<ParsedSubcktCall> {
    let mut logical: Vec<String> = Vec::new();
    for raw in spice_text.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('*') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('+')
            && let Some(prev) = logical.last_mut()
        {
            prev.push(' ');
            prev.push_str(rest.trim());
            continue;
        }
        logical.push(trimmed.to_owned());
    }
    let mut calls = Vec::new();
    for line in logical {
        if !(line.starts_with('X') || line.starts_with('x')) {
            continue;
        }
        let tokens: Vec<&str> = line
            .split_whitespace()
            .take_while(|tok| !tok.contains('=') && !tok.eq_ignore_ascii_case("params:"))
            .collect();
        if tokens.len() < 3 {
            continue;
        }
        calls.push(ParsedSubcktCall {
            instance: tokens[0].to_owned(),
            master: tokens[tokens.len() - 1].to_owned(),
            pins: tokens[1..tokens.len() - 1]
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
        });
    }
    calls
}

/// Renames `.subckt <old>` and matching `.ends <old>` lines to `<new>` (case-insensitive) so a
/// stitched wrapper `.subckt <cell_name>` never shadows the included `RustEMS` VF macromodel.
pub fn rename_vf_subckt(vf_text: &str, old: &str, new_name: &str) -> String {
    let mut out = String::with_capacity(vf_text.len() + 32);
    for line in vf_text.lines() {
        let trimmed = line.trim_start();
        let mut parts = trimmed.splitn(3, char::is_whitespace);
        if let (Some(kw), Some(name), rest) = (parts.next(), parts.next(), parts.next())
            && (kw.eq_ignore_ascii_case(".subckt") || kw.eq_ignore_ascii_case(".ends"))
            && name.eq_ignore_ascii_case(old)
        {
            out.push_str(kw);
            out.push(' ');
            out.push_str(new_name);
            if let Some(r) = rest {
                let r = r.trim_start();
                if !r.is_empty() {
                    out.push(' ');
                    out.push_str(r);
                }
            }
            out.push('\n');
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Parses `.subckt <name> <pins...>` and returns the last `(name, pin_count)`.
pub fn detect_vf_subckt(vf_text: &str) -> Option<(String, usize)> {
    let mut last = None;
    for line in vf_text.lines() {
        let tokens: Vec<&str> = line
            .split_whitespace()
            .take_while(|t| !t.contains('=') && !t.eq_ignore_ascii_case("params:"))
            .collect();
        if tokens.len() >= 2 && tokens[0].eq_ignore_ascii_case(".subckt") {
            last = Some((tokens[1].to_owned(), tokens.len() - 2));
        }
    }
    last
}

/// Emits stub `.SUBCKT <cdl_master> <ports...>` definitions used for `RustLVS` EM blackboxing.
pub fn render_em_blackbox_cdl(regions: &[RfEmRegionBinding]) -> String {
    let mut out =
        String::from("* Auto-generated EM blackbox CDL masters (rusteda flow rf-extract)\n");
    for reg in regions {
        let pins: Vec<&str> = reg
            .ports
            .iter()
            .map(|p| p.schematic_pin.as_deref().unwrap_or(p.name.as_str()))
            .collect();
        let _ = writeln!(out, ".SUBCKT {} {}", reg.cdl_master, pins.join(" "));
        let _ = writeln!(out, ".ENDS {}", reg.cdl_master);
    }
    out
}

/// Builds the frequency-domain (`.sp`/`.hb` `Y` Touchstone) and time-domain (`.tran`/`.pss`
/// passive VF `X`) wrapper subcircuits bound to the active-core PEX netlist.
pub fn render_stitched_netlists(
    top_cell: &str,
    active_pex_include: &str,
    artifacts: &[EmRegionArtifact],
) -> (String, String) {
    let mut freq = format!(
        "* Stitched Layout+EM frequency-domain netlist for {top_cell}\n\
         * Active-core PEX (.include) + RustEMS Touchstone Y-blocks (zero double-counting)\n\
         .include \"{active_pex_include}\"\n\n"
    );
    let mut tran = format!(
        "* Stitched Layout+EM time-domain netlist for {top_cell}\n\
         * Active-core PEX (.include) + RustEMS DC-exact passive VF macromodels\n\
         .include \"{active_pex_include}\"\n\n"
    );

    let mut emitted_masters = BTreeSet::new();
    for art in artifacts {
        if !emitted_masters.insert(art.cell_name.clone()) {
            continue;
        }
        let pin_list = art.port_names.join(" ");
        let ref_net = if art.reference_net.is_empty() {
            "0"
        } else {
            art.reference_net.as_str()
        };
        let _ = writeln!(freq, ".subckt {} {}", art.cell_name, pin_list);
        let _ = writeln!(
            freq,
            "Y{} {} {} file=\"{}\"",
            art.region_id, pin_list, ref_net, art.touchstone_path
        );
        let _ = writeln!(freq, ".ends {}\n", art.cell_name);

        let _ = writeln!(tran, ".include \"{}\"", art.vf_spice_path);
        let _ = writeln!(tran, ".subckt {} {}", art.cell_name, pin_list);
        if art.vf_has_ref_pin {
            let _ = writeln!(
                tran,
                "X{} {} {} {}",
                art.region_id, pin_list, ref_net, art.vf_subckt_name
            );
        } else {
            let _ = writeln!(
                tran,
                "X{} {} {}",
                art.region_id, pin_list, art.vf_subckt_name
            );
        }
        let _ = writeln!(tran, ".ends {}\n", art.cell_name);
    }

    (freq, tran)
}

/// Rewrites `active_pex.sp` in `coupled_passive_network` mode, stripping individual per-region
/// `X<inst> ... <cell_name>` cut stubs and appending a single combined
/// `X_PASSIVE <ordered_port_nets> <coupled_master>` call right before `.ends` (or `.end`).
pub fn rewrite_coupled_active_pex(
    active_pex: &str,
    regions: &[RfEmRegionBinding],
    coupled_master: &str,
) -> Result<(String, Vec<String>)> {
    let mut logical: Vec<String> = Vec::new();
    for raw in active_pex.lines() {
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix('+')
            && !logical.is_empty()
            && !logical
                .last()
                .is_some_and(|l| l.trim_start().starts_with('*'))
        {
            let prev = logical.last_mut().expect("non-empty");
            prev.push(' ');
            prev.push_str(rest.trim());
            continue;
        }
        logical.push(raw.to_owned());
    }
    let cut_cells: Vec<String> = regions
        .iter()
        .filter(|r| r.cut_in_rcx)
        .map(|r| r.cell_name.to_ascii_lowercase())
        .collect();
    let mut removed_by_cell: std::collections::BTreeMap<String, Vec<ParsedSubcktCall>> =
        std::collections::BTreeMap::new();
    let mut kept: Vec<String> = Vec::with_capacity(logical.len());
    for line in &logical {
        let parsed = parse_subckt_calls(line);
        if let Some(call) = parsed.first()
            && cut_cells.contains(&call.master.to_ascii_lowercase())
        {
            removed_by_cell
                .entry(call.master.to_ascii_lowercase())
                .or_default()
                .push(call.clone());
            kept.push(format!("* [coupled-passive replaced] {}", line.trim()));
            continue;
        }
        kept.push(line.clone());
    }
    let mut ordered_nets = Vec::new();
    for reg in regions {
        if !reg.cut_in_rcx {
            continue;
        }
        let key = reg.cell_name.to_ascii_lowercase();
        let entry = removed_by_cell.get_mut(&key).filter(|v| !v.is_empty());
        let Some(list) = entry else {
            return Err(Error::new(
                "RF_COUPLED_STITCH",
                format!(
                    "coupled-passive stitch could not find cut stub for region `{}` cell `{}`",
                    reg.id, reg.cell_name
                ),
            ));
        };
        let pick = if reg.instance_names.is_empty() {
            0
        } else {
            list.iter()
                .position(|c| {
                    let cn = c.instance.to_ascii_lowercase();
                    let cn_nox = cn.strip_prefix('x').unwrap_or(&cn);
                    reg.instance_names.iter().any(|want| {
                        let wn = want.to_ascii_lowercase();
                        let wn_nox = wn.strip_prefix('x').unwrap_or(&wn);
                        cn == wn || cn_nox == wn_nox
                    })
                })
                .unwrap_or(0)
        };
        let call = list.remove(pick);
        if call.pins.len() != reg.ports.len() {
            return Err(Error::new(
                "RF_COUPLED_STITCH",
                format!(
                    "region `{}` stub `{}` has {} pins, expected {} for coupled-passive stitch",
                    reg.id,
                    call.instance,
                    call.pins.len(),
                    reg.ports.len()
                ),
            ));
        }
        ordered_nets.extend(call.pins);
    }
    let coupled_line = format!("X_PASSIVE {} {coupled_master}", ordered_nets.join(" "));
    let insert_at = kept
        .iter()
        .rposition(|l| {
            let low = l.trim().to_ascii_lowercase();
            low.starts_with(".ends") || low == ".end"
        })
        .unwrap_or(kept.len());
    kept.insert(insert_at, coupled_line);
    let mut out = kept.join("\n");
    out.push('\n');
    Ok((out, ordered_nets))
}

/// Checks 1-to-1 pin count and port-name/order bijection between `partition`, `RustRCX` cut stubs
/// (including `cut_report.instances[].pins` when emitted), and schematic CDL calls, returning the
/// [`DoubleCountReceipt`].
pub fn build_double_count_receipt(
    partition: &RfPartitionDoc,
    rcx_summary: &Value,
    rcx_calls: &[ParsedSubcktCall],
    cdl_calls: &[ParsedSubcktCall],
) -> DoubleCountReceipt {
    let mut warnings = Vec::new();
    let mut bijections = Vec::new();
    let mut pin_bijection_ok = true;

    let cut_report = rcx_summary
        .get("cut_report")
        .or_else(|| rcx_summary.get("payload").and_then(|p| p.get("cut_report")));
    let excluded_rcx_shapes = cut_report
        .and_then(|c| c.get("excluded_shapes"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let overlapping_shapes = cut_report
        .and_then(|c| c.get("overlapping_shapes"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let reported_cut_cells: BTreeSet<String> = cut_report
        .and_then(|c| c.get("cut_cells"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();

    let mut cut_cells_verified = true;
    for want in &partition.rcx_cut_cells {
        if !reported_cut_cells.contains(want) {
            cut_cells_verified = false;
            warnings.push(format!(
                "cut cell `{want}` was not confirmed in rustrcx cut_report"
            ));
        }
    }

    let mut no_met_filler_ok = true;
    if partition
        .em_regions
        .iter()
        .any(|r| r.fill_policy == EmFillPolicy::Exclude)
        && partition.fill_exclusion_layers.is_empty()
    {
        no_met_filler_ok = false;
        warnings.push(
            "at least one EM region uses fill_policy=exclude but fill_exclusion_layers is empty"
                .into(),
        );
    }

    for reg in &partition.em_regions {
        let em_ports = &reg.ports;
        let cdl_matches: Vec<&ParsedSubcktCall> = cdl_calls
            .iter()
            .filter(|c| c.master.eq_ignore_ascii_case(&reg.cdl_master))
            .collect();
        if cdl_matches.is_empty() {
            pin_bijection_ok = false;
            warnings.push(format!(
                "region `{}` CDL master `{}` not found in schematic CDL",
                reg.id, reg.cdl_master
            ));
        }
        for call in &cdl_matches {
            if call.pins.len() != em_ports.len() {
                pin_bijection_ok = false;
                warnings.push(format!(
                    "region `{}` CDL instance `{}` has {} pins, expected {} EM ports",
                    reg.id,
                    call.instance,
                    call.pins.len(),
                    em_ports.len()
                ));
            }
        }
        let rcx_matches: Vec<&ParsedSubcktCall> = rcx_calls
            .iter()
            .filter(|c| c.master.eq_ignore_ascii_case(&reg.cell_name))
            .collect();
        if reg.cut_in_rcx && rcx_matches.is_empty() {
            pin_bijection_ok = false;
            warnings.push(format!(
                "region `{}` cut cell `{}` emitted no X stub in RustRCX SPICE",
                reg.id, reg.cell_name
            ));
        }
        for call in &rcx_matches {
            if call.pins.len() != em_ports.len() {
                pin_bijection_ok = false;
                warnings.push(format!(
                    "region `{}` RustRCX stub `{}` has {} pins, expected {} EM ports",
                    reg.id,
                    call.instance,
                    call.pins.len(),
                    em_ports.len()
                ));
            }
        }
        let cut_instances = cut_report
            .and_then(|c| c.get("instances"))
            .and_then(Value::as_array);
        if let Some(insts) = cut_instances {
            let expected_pins: Vec<&str> = em_ports.iter().map(|p| p.name.as_str()).collect();
            for inst in insts {
                let Some(cell) = inst.get("cell").and_then(Value::as_str) else {
                    continue;
                };
                if !cell.eq_ignore_ascii_case(&reg.cell_name) {
                    continue;
                }
                let inst_name = inst.get("instance").and_then(Value::as_str).unwrap_or("?");
                if let Some(dang) = inst.get("dangling_pins").and_then(Value::as_array)
                    && !dang.is_empty()
                {
                    let names: Vec<&str> = dang.iter().filter_map(Value::as_str).collect();
                    pin_bijection_ok = false;
                    warnings.push(format!(
                        "region `{}` cut instance `{inst_name}` has dangling pins: {}",
                        reg.id,
                        names.join(", ")
                    ));
                }
                if let Some(pins) = inst.get("pins").and_then(Value::as_array) {
                    let got_pins: Vec<&str> = pins
                        .iter()
                        .filter_map(|p| p.get("pin").and_then(Value::as_str))
                        .collect();
                    let matches_order = got_pins.len() == expected_pins.len()
                        && got_pins
                            .iter()
                            .zip(&expected_pins)
                            .all(|(a, b)| a.eq_ignore_ascii_case(b));
                    if !matches_order {
                        pin_bijection_ok = false;
                        warnings.push(format!(
                            "region `{}` cut instance `{inst_name}` pin order mismatch: got {:?}, expected {:?}",
                            reg.id, got_pins, expected_pins
                        ));
                    }
                }
            }
        }
        let mut seen_ports = BTreeSet::new();
        for port in em_ports {
            if !seen_ports.insert(port.name.to_ascii_lowercase()) {
                pin_bijection_ok = false;
                warnings.push(format!(
                    "region `{}` declares duplicate EM port `{}`",
                    reg.id, port.name
                ));
            }
            let schem_pin = port
                .schematic_pin
                .clone()
                .unwrap_or_else(|| port.name.clone());
            bijections.push(EmPortBijection {
                region_id: reg.id.clone(),
                em_port: port.name.clone(),
                rcx_pin: port.name.clone(),
                schematic_pin: schem_pin,
            });
        }
    }

    DoubleCountReceipt {
        overlapping_shapes,
        excluded_rcx_shapes,
        cut_cells_verified,
        pin_bijection_ok,
        no_met_filler_ok,
        bijections,
        warnings,
    }
}

fn compile_region_ports_json(
    partition: &RfPartitionDoc,
    region: &RfEmRegionBinding,
    dbu_per_micron: i64,
) -> Result<Value> {
    let doc = EmPortDoc {
        schema: EM_PORT_SCHEMA.into(),
        cell: region.cell_name.clone(),
        pdk: partition.pdk.clone(),
        dbu_per_micron,
        regions: vec![],
        ports: region.ports.clone(),
    };
    doc.to_rustems_ports_json(None)
        .map_err(|msg| Error::new("RF_PORT_INVALID", msg))
}

fn default_cache_dir(output: &Path) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|dir| dir.join("apps/Cargo.toml").is_file())
        .map(|root| root.join(".work/rusteda-cache/rf"))
        .unwrap_or_else(|| output.join(".rf-cache"))
}

fn run_cmd_checked(
    program: &Path,
    args: &[String],
    cwd: &Path,
    log_dir: &Path,
    code: &'static str,
) -> Result<String> {
    if log_dir.exists() {
        let _ = fs::remove_dir_all(log_dir);
    }
    let limits = ProcessLimits {
        timeout_secs: 1800,
        memory_mib: 65_536,
        max_log_bytes: 32 * 1024 * 1024,
    };
    let receipt = native_process::run(program, args, cwd, log_dir, &limits, true)?;
    let stdout = fs::read_to_string(&receipt.stdout).unwrap_or_default();
    if !receipt.success() {
        let stderr = fs::read_to_string(&receipt.stderr).unwrap_or_default();
        return Err(Error::new(
            code,
            format!(
                "{} failed (exit {:?}): {}",
                program.display(),
                receipt.exit_code,
                stderr.lines().take(12).collect::<Vec<_>>().join(" | ")
            ),
        ));
    }
    Ok(stdout)
}

/// Executes the unified `rusteda flow rf-extract` pipeline and returns a `rusteda.v1` JSON value.
pub fn run_rf_extract(opts: &RfExtractOptions) -> Result<Value> {
    let raw_part = fs::read_to_string(&opts.partition)?;
    let mut partition: RfPartitionDoc = serde_json::from_str(&raw_part)
        .map_err(|e| Error::new("RF_PARTITION_PARSE", format!("invalid partition JSON: {e}")))?;
    partition
        .validate()
        .map_err(|msg| Error::new("RF_PARTITION_INVALID", msg))?;

    let rustschem = find_companion(
        opts.tools.rustschem.as_deref(),
        ".work/target/RustSchem/release/rustschem",
        "rustschem",
    )?;
    let rustlayout = find_companion(
        opts.tools.rustlayout.as_deref(),
        ".work/target/RustLayout/release/rustlayout",
        "rustlayout",
    )?;
    let rustems = find_companion(
        opts.tools.rustems.as_deref(),
        ".work/target/RustEMS/release/rustems",
        "rustems",
    )?;
    let rustrcx = find_companion(
        opts.tools.rustrcx.as_deref(),
        ".work/target/RustRCX/release/rustrcx",
        "rustrcx",
    )?;

    if opts.dry_run {
        return Ok(json!({
            "schema": "rusteda.v1",
            "ok": true,
            "status": "planned",
            "command": "rf-extract",
            "partition_schema": RF_PARTITION_SCHEMA,
            "top_cell": partition.top_cell,
            "pdk": partition.pdk,
            "mode": partition.mode,
            "em_regions": partition.em_regions.len(),
            "rcx_cut_cells": partition.rcx_cut_cells,
            "tools": {
                "rustschem": rustschem,
                "rustlayout": rustlayout,
                "rustems": rustems,
                "rustrcx": rustrcx,
            }
        }));
    }

    fs::create_dir_all(&opts.output)?;
    let logs = opts.output.join("logs");
    fs::create_dir_all(&logs)?;
    let cache_root = opts
        .cache_dir
        .clone()
        .unwrap_or_else(|| default_cache_dir(&opts.output));
    fs::create_dir_all(&cache_root)?;

    // 1. Export full layout GDS and schematic CDL.
    let top_gds = opts.output.join(format!("{}.gds", partition.top_cell));
    run_cmd_checked(
        &rustlayout,
        &[
            "export-gds".into(),
            opts.layout.display().to_string(),
            "--out".into(),
            top_gds.display().to_string(),
        ],
        &opts.output,
        &logs.join("layout_export_top"),
        "RF_LAYOUT_EXPORT",
    )?;

    let schem_cdl = opts.output.join(format!("{}.cdl", partition.top_cell));
    run_cmd_checked(
        &rustschem,
        &[
            "netlist".into(),
            opts.schematic.display().to_string(),
            "--dialect".into(),
            "cdl".into(),
            "--out".into(),
            schem_cdl.display().to_string(),
        ],
        &opts.output,
        &logs.join("schem_cdl"),
        "RF_SCHEM_CDL",
    )?;
    let cdl_text = fs::read_to_string(&schem_cdl)?;
    let cdl_calls = parse_subckt_calls(&cdl_text);

    // 2. Extract EM regions (per-block or coupled-passive-network).
    let mut artifacts = Vec::new();
    let mut cache_hits = 0u32;
    let mut cache_misses = 0u32;
    let is_coupled_multi = matches!(partition.mode, RfPartitionMode::CoupledPassiveNetwork)
        && partition.em_regions.len() > 1;
    let coupled_gds_and_ports: Option<(PathBuf, Option<PathBuf>)> = if is_coupled_multi {
        let coupled_cell = format!("{}_PASSIVE", partition.top_cell);
        let passive_gds = opts.output.join(format!("{coupled_cell}.gds"));
        let passive_ports = opts.output.join(format!("{coupled_cell}.ports.json"));
        let regions_csv = partition
            .em_regions
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>()
            .join(",");
        run_cmd_checked(
            &rustlayout,
            &[
                "em".into(),
                "export-coupled-gds".into(),
                opts.layout.display().to_string(),
                "--cell".into(),
                partition.top_cell.clone(),
                "--regions".into(),
                regions_csv,
                "--out-cell".into(),
                coupled_cell,
                "--out".into(),
                passive_gds.display().to_string(),
                "--out-ports".into(),
                passive_ports.display().to_string(),
            ],
            &opts.output,
            &logs.join("layout_export_coupled"),
            "RF_COUPLED_EXPORT",
        )?;
        Some((
            passive_gds,
            passive_ports.is_file().then_some(passive_ports),
        ))
    } else {
        None
    };
    let region_list: Vec<RfEmRegionBinding> = match partition.mode {
        RfPartitionMode::PerBlock => partition.em_regions.clone(),
        RfPartitionMode::CoupledPassiveNetwork => {
            // Export all passive ports combined into a single coupled-network job when > 1 region.
            if partition.em_regions.len() <= 1 {
                partition.em_regions.clone()
            } else {
                let first = &partition.em_regions[0];
                let mut combined_ports = Vec::new();
                for r in &partition.em_regions {
                    for p in &r.ports {
                        let mut renamed = p.clone();
                        renamed.name = format!("{}_{}", r.id, p.name);
                        combined_ports.push(renamed);
                    }
                }
                vec![RfEmRegionBinding {
                    id: "coupled_passive".into(),
                    cell_name: format!("{}_PASSIVE", partition.top_cell),
                    instance_names: vec!["X_PASSIVE".into()],
                    geometry: first.geometry.clone(),
                    cut_in_rcx: false,
                    tier: first.tier,
                    f_start_ghz: partition
                        .em_regions
                        .iter()
                        .map(|r| r.f_start_ghz)
                        .fold(f64::INFINITY, f64::min),
                    f_stop_ghz: partition
                        .em_regions
                        .iter()
                        .map(|r| r.f_stop_ghz)
                        .fold(0.0_f64, f64::max),
                    points: partition
                        .em_regions
                        .iter()
                        .map(|r| r.points)
                        .max()
                        .unwrap_or(60),
                    afs: partition.em_regions.iter().all(|r| r.afs),
                    include_dc: partition.em_regions.iter().any(|r| r.include_dc),
                    fill_policy: first.fill_policy,
                    ports: combined_ports,
                    cdl_master: format!("{}_PASSIVE", partition.top_cell),
                }]
            }
        }
    };

    for reg in &region_list {
        let (em_gds, ports_path, ports_bytes) = if is_coupled_multi
            && let Some((ref cgds, ref cports)) = coupled_gds_and_ports
        {
            if let Some(cp) = cports {
                (cgds.clone(), cp.clone(), fs::read(cp)?)
            } else {
                let reg_ports_json =
                    compile_region_ports_json(&partition, reg, opts.dbu_per_micron)?;
                let bytes = serde_json::to_vec_pretty(&reg_ports_json)
                    .map_err(|e| Error::new("RF_PORT_JSON", e.to_string()))?;
                let pp = opts.output.join(format!("em_{}.ports.json", reg.id));
                fs::write(&pp, &bytes)?;
                (cgds.clone(), pp, bytes)
            }
        } else {
            let reg_ports_json = compile_region_ports_json(&partition, reg, opts.dbu_per_micron)?;
            let bytes = serde_json::to_vec_pretty(&reg_ports_json)
                .map_err(|e| Error::new("RF_PORT_JSON", e.to_string()))?;
            let pp = opts.output.join(format!("em_{}.ports.json", reg.id));
            fs::write(&pp, &bytes)?;
            (top_gds.clone(), pp, bytes)
        };

        let gds_sha = sha256_file(&em_gds)?;
        let ports_sha = sha256_bytes(&ports_bytes);
        let key = compute_em_cache_key(
            &gds_sha,
            &ports_sha,
            &partition.pdk,
            reg,
            opts.include_dummy_fill,
        );
        let entry = cache_root.join(&key);
        let nports = reg.ports.len().max(1);
        let snp = entry.join(format!("model.s{nports}p"));
        let vf = entry.join("macro.sp");
        let ov = entry.join("overlay.json");

        let hit = snp.is_file() && vf.is_file();
        if hit {
            cache_hits += 1;
        } else {
            cache_misses += 1;
            fs::create_dir_all(&entry)?;
            let mut args = vec![
                "solve".into(),
                em_gds.display().to_string(),
                "--top-cell".into(),
                reg.cell_name.clone(),
                "--stackup".into(),
                partition.pdk.clone(),
                "--ports".into(),
                ports_path.display().to_string(),
                "--tier".into(),
                tier_flag(reg.tier).into(),
                "--f-start-ghz".into(),
                reg.f_start_ghz.to_string(),
                "--f-stop-ghz".into(),
                reg.f_stop_ghz.to_string(),
                "--points".into(),
                reg.points.to_string(),
                "--out".into(),
                snp.display().to_string(),
                "--out-spice".into(),
                vf.display().to_string(),
                "--out-overlay".into(),
                ov.display().to_string(),
                "--format".into(),
                "json".into(),
            ];
            if reg.afs {
                args.push("--afs".into());
            }
            if let Some(dev) = &opts.device {
                args.extend(["--device".into(), dev.clone()]);
            }
            if let Some(th) = opts.threads {
                args.extend(["--threads".into(), th.to_string()]);
            }
            run_cmd_checked(
                &rustems,
                &args,
                &opts.output,
                &logs.join(format!("ems_{}", reg.id)),
                "RF_EMS_FAILED",
            )?;
        }

        let vf_text = fs::read_to_string(&vf)?;
        let (raw_vf_subckt, vf_pin_count) = detect_vf_subckt(&vf_text)
            .unwrap_or_else(|| (reg.cell_name.clone(), reg.ports.len() + 1));
        let (vf_path_for_stitch, vf_subckt) = if raw_vf_subckt.eq_ignore_ascii_case(&reg.cell_name)
        {
            let renamed = format!("{raw_vf_subckt}_vf_core");
            let local_vf = opts.output.join(format!("em_{}_vf.sp", reg.id));
            fs::write(
                &local_vf,
                rename_vf_subckt(&vf_text, &raw_vf_subckt, &renamed),
            )?;
            (local_vf, renamed)
        } else {
            (vf.clone(), raw_vf_subckt)
        };
        let vf_has_ref_pin = vf_pin_count == reg.ports.len() + 1;
        let ref_net = reg
            .ports
            .iter()
            .find_map(|p| p.reference_net.clone())
            .unwrap_or_else(|| "0".into());
        artifacts.push(EmRegionArtifact {
            region_id: reg.id.clone(),
            cell_name: reg.cell_name.clone(),
            cdl_master: reg.cdl_master.clone(),
            cache_key: key,
            cache_hit: hit,
            touchstone_path: snp.display().to_string(),
            vf_spice_path: vf_path_for_stitch.display().to_string(),
            overlay_path: ov.display().to_string(),
            vf_subckt_name: vf_subckt,
            vf_has_ref_pin,
            port_names: reg.ports.iter().map(|p| p.name.clone()).collect(),
            reference_net: ref_net,
        });
    }

    // 3. Run RustRCX active-core PEX with `--cut` on every EM region cell.
    let active_pex = opts.output.join("active_pex.sp");
    let mut rcx_args = vec![
        "extract-gds".into(),
        top_gds.display().to_string(),
        "--pdk".into(),
        partition.pdk.clone(),
        "--cell".into(),
        partition.top_cell.clone(),
        "--out-spice".into(),
        active_pex.display().to_string(),
        "--format".into(),
        "json".into(),
    ];
    for cut in &partition.rcx_cut_cells {
        rcx_args.extend(["--cut".into(), cut.clone()]);
    }
    if !opts.include_dummy_fill {
        for layer in &partition.fill_exclusion_layers {
            rcx_args.extend(["--exclusion-marker-layer".into(), layer.clone()]);
        }
    }
    if let Some(dev) = &opts.device {
        rcx_args.extend(["--device".into(), dev.clone()]);
    }
    if let Some(th) = opts.threads {
        rcx_args.extend(["--threads".into(), th.to_string()]);
    }
    let rcx_stdout = run_cmd_checked(
        &rustrcx,
        &rcx_args,
        &opts.output,
        &logs.join("rcx_active"),
        "RF_RCX_FAILED",
    )?;
    let rcx_summary: Value = serde_json::from_str(&rcx_stdout).unwrap_or_else(|_| json!({}));
    let rcx_text = fs::read_to_string(&active_pex)?;
    let rcx_calls = parse_subckt_calls(&rcx_text);

    // 4. Verify zero double-counting & pin bijection, and emit stitched netlists.
    let dc_receipt = build_double_count_receipt(&partition, &rcx_summary, &rcx_calls, &cdl_calls);
    let stitched_pex_path = if is_coupled_multi {
        let coupled_master = format!("{}_PASSIVE", partition.top_cell);
        let (rewritten, _) =
            rewrite_coupled_active_pex(&rcx_text, &partition.em_regions, &coupled_master)?;
        let p = opts.output.join("active_pex_coupled.sp");
        fs::write(&p, rewritten)?;
        p
    } else {
        active_pex.clone()
    };
    let (freq_text, tran_text) = render_stitched_netlists(
        &partition.top_cell,
        &stitched_pex_path.display().to_string(),
        &artifacts,
    );
    let freq_path = opts.output.join("rf_extracted_freq.sp");
    let tran_path = opts.output.join("rf_extracted_tran.sp");
    fs::write(&freq_path, &freq_text)?;
    fs::write(&tran_path, &tran_text)?;

    let bbox_cdl = render_em_blackbox_cdl(&partition.em_regions);
    let bbox_cdl_path = opts.output.join("em_blackbox.cdl");
    fs::write(&bbox_cdl_path, &bbox_cdl)?;

    // 5. Optional RustLVS check using unique per-cell EM blackbox masters.
    // Extract a device-only `--cut` SPICE netlist from RustRCX and prepend the empty EM blackbox
    // interfaces so RustLVS does not flatten real spiral inductors and short their terminals
    // through the metallic underpass, while still rejecting swapped pins or missing instances.
    let lvs_clean = if opts.skip_lvs {
        false
    } else {
        let mut lvs_layout = top_gds.clone();
        if !partition.rcx_cut_cells.is_empty() {
            let dev_sp = opts.output.join("active_lvs_dev.sp");
            let mut lvs_rcx_args = rcx_args.clone();
            if let Some(pos) = lvs_rcx_args.iter().position(|a| a == "--out-spice")
                && pos + 1 < lvs_rcx_args.len()
            {
                lvs_rcx_args[pos + 1] = dev_sp.display().to_string();
            }
            lvs_rcx_args.extend(["--mode".into(), "devices".into()]);
            if run_cmd_checked(
                &rustrcx,
                &lvs_rcx_args,
                &opts.output,
                &logs.join("rcx_lvs"),
                "RF_RCX_LVS_FAILED",
            )
            .is_ok()
                && let Ok(dev_text) = fs::read_to_string(&dev_sp)
            {
                let mut combined = bbox_cdl.clone();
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
                let bb_sp = opts.output.join("active_lvs_blackbox.sp");
                fs::write(&bb_sp, combined)?;
                lvs_layout = bb_sp;
            }
        }
        let mut lvs_args = vec![
            "lvs".into(),
            opts.schematic.display().to_string(),
            "--layout".into(),
            lvs_layout.display().to_string(),
            "--top".into(),
            partition.top_cell.clone(),
            "--pdk".into(),
            partition.pdk.clone(),
            "--cell-cdl".into(),
            bbox_cdl_path.display().to_string(),
            "--format".into(),
            "json".into(),
        ];
        if let Some(th) = opts.threads {
            lvs_args.extend(["--threads".into(), th.to_string()]);
        }
        run_cmd_checked(
            &rustschem,
            &lvs_args,
            &opts.output,
            &logs.join("lvs"),
            "RF_LVS_FAILED",
        )
        .is_ok()
    };

    let schematic_elec_rev = run_cmd_checked(
        &rustschem,
        &[
            "inspect".into(),
            opts.schematic.display().to_string(),
            "--format".into(),
            "json".into(),
        ],
        &opts.output,
        &logs.join("schem_inspect"),
        "RF_SCHEM_INSPECT",
    )
    .ok()
    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
    .and_then(|v| {
        v.get("payload")
            .and_then(|p| p.get("elec_rev").or_else(|| p.get("rev")))
            .and_then(Value::as_str)
            .map(str::to_owned)
    })
    .unwrap_or(sha256_file(&opts.schematic)?);

    let extract_receipt = RfExtractReceipt {
        schematic_elec_rev,
        layout_rev: sha256_file(&opts.layout)?,
        active_pex_spice: active_pex.display().to_string(),
        freq_domain_netlist: freq_path.display().to_string(),
        time_domain_netlist: tran_path.display().to_string(),
        stitched_touchstone: None,
        lvs_clean,
        em_cache_hits: cache_hits,
        em_cache_misses: cache_misses,
    };

    let clean = dc_receipt.is_clean() && (opts.skip_lvs || lvs_clean);
    partition.double_count_receipt = Some(dc_receipt);
    partition.extract_receipt = Some(extract_receipt);

    let receipt_path = opts.output.join("partition_receipt.json");
    fs::write(
        &receipt_path,
        serde_json::to_string_pretty(&partition)
            .map_err(|e| Error::new("RF_RECEIPT_JSON", e.to_string()))?,
    )?;

    Ok(json!({
        "schema": "rusteda.v1",
        "ok": clean,
        "status": if clean { "pass" } else { "fail" },
        "command": "rf-extract",
        "receipt": receipt_path,
        "artifacts": artifacts,
        "partition": partition,
    }))
}

#[cfg(test)]
mod tests;
