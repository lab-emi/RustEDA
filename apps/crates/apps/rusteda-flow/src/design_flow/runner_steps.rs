// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Fused multi-suite DRC execution and post-command evidence assembly for `Runner`.

#![deny(unsafe_code)]

use super::{
    Receipt, Runner, evidence, graph, native_process, profiles, signoff, sram, storage, tool_checks,
};
use crate::{
    checks::{self, CellSource, Evidence, Verdict, lef},
    design::{VerifyMode, read_text},
    error::{Error, Result},
    process::{ProcessLimits, ProcessReceipt},
};
use evidence::{
    combined_grid, evidence as check_evidence, findings, json_file, macro_place_evidence,
    native_evidence, output_optional, passed, pdn_evidence, sync_macro_place_density_floorplan,
    tool_diagnostic,
};
use graph::Step;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
use storage::Identity;

impl Runner<'_> {
    pub(super) fn manufacturability(&self, step: &Step) -> (checks::CheckReport, String) {
        let g = self.graph;
        let mut input: BTreeMap<_, _> = step
            .depends_on
            .iter()
            .filter_map(|id| {
                if !g.steps.iter().any(|s| s.id == *id && s.selected) {
                    return Some((id.to_string(), Evidence::skipped()));
                }
                self.receipts
                    .get(id)
                    .map(|r| (id.to_string(), r.evidence.clone()))
            })
            .collect();
        for &id in checks::LOGIC_REPORTS {
            if !step.depends_on.contains(&id) {
                input.insert(id.to_string(), Evidence::skipped());
            }
        }
        checks::manufacturability(input, g.verify == VerifyMode::Referee)
    }

    #[allow(clippy::type_complexity)]
    pub(super) fn ready_fused_drc(
        &self,
        index_of: &BTreeMap<&'static str, usize>,
        state: &[u8],
    ) -> Result<Option<Vec<(usize, String, BTreeMap<PathBuf, Option<Identity>>)>>> {
        // Preview checks require per-step provisional evidence. Unresolved
        // macros must go through the normal runner's structured blocker path.
        if !self.graph.macros.unresolved.is_empty() {
            return Ok(None);
        }
        let ids = ["drc_main", "drc_antenna", "check_latchup"];
        let mut ready = Vec::with_capacity(ids.len());
        let mut shared_program: Option<&Path> = None;
        for id in ids {
            let Some(&i) = index_of.get(id) else {
                return Ok(None);
            };
            if state[i] != 0 {
                return Ok(None);
            }
            let step = &self.graph.steps[i];
            if !step.selected || step.commands.len() != 1 || step.commands[0].tool != "rustdrc" {
                return Ok(None);
            }
            let program = step.commands[0].program.as_path();
            if !program
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n == "rustdrc" || n == "rustdrc.exe")
            {
                return Ok(None);
            }
            if let Some(prev) = shared_program {
                if prev != program {
                    return Ok(None);
                }
            } else {
                shared_program = Some(program);
            }
            let deps_done = step
                .depends_on
                .iter()
                .all(|dep| index_of.get(dep).is_none_or(|&di| state[di] == 2));
            if !deps_done || self.unavailable_dependency(step).is_some() {
                return Ok(None);
            }
            let inputs = self.inputs(step)?;
            let key = storage::key((&step.cache_key, &inputs))?;
            if let Some(receipt) = self.current_receipt(step, &key, &inputs)
                && receipt.evidence.verdict != Verdict::Failed
            {
                return Ok(None);
            }
            ready.push((i, key, inputs));
        }
        Ok(Some(ready))
    }

    /// Execute `drc_main`, `drc_antenna`, and `check_latchup` in one shared
    /// `rustdrc check --suite-out ...` invocation so the GDS is parsed,
    /// flattened, and layer-normalized once instead of three times.
    #[allow(clippy::type_complexity)]
    pub(super) fn execute_fused_drc(
        &self,
        batch: Vec<(usize, String, BTreeMap<PathBuf, Option<Identity>>)>,
    ) -> Vec<(usize, Result<Receipt>)> {
        let started = Instant::now();
        let g = self.graph;
        let bounds = &g.limits.resources;
        let mut prepared = Vec::with_capacity(batch.len());
        let mut init_err: Option<Error> = None;
        for (i, key, inputs) in batch {
            let step = &g.steps[i];
            let receipt = Receipt::new(step, Some(key), inputs);
            let work = g.dir(step.id);
            if init_err.is_none() {
                let prep = (|| -> Result<()> {
                    storage::remove_file(&g.receipt_path(step.id))?;
                    if storage::ensure_kind(&work, true)? {
                        fs::remove_dir_all(&work)?;
                    }
                    fs::create_dir(&work)?;
                    g.verify_inputs(step)?;
                    Ok(())
                })();
                if let Err(err) = prep {
                    init_err = Some(err);
                }
            }
            prepared.push((i, step, work, receipt));
        }
        if let Some(err) = init_err {
            return prepared
                .into_iter()
                .map(|(i, step, _, mut receipt)| {
                    receipt.failed(Error::new(err.code, err.message.clone()));
                    receipt.elapsed_seconds = started.elapsed().as_secs_f64();
                    let res = self.write_receipt(step, &receipt).map(|()| receipt);
                    (i, res)
                })
                .collect();
        }
        let main_inv = &prepared[0].1.commands[0];
        let max_input_bytes = bounds.max_file_bytes.min(256 << 20);
        let max_memory_bytes = bounds.memory_mib << 20;
        let gds_path = g.path("export_gds", "design.gds");
        let signoff_threads = g.threads.min(64);
        let args = vec![
            "check".into(),
            "--gds".into(),
            gds_path.display().to_string(),
            "--pdk".into(),
            g.design.pdk.name().into(),
            "--top".into(),
            g.design.top().into(),
            "--suite".into(),
            "all".into(),
            "--threads".into(),
            signoff_threads.to_string(),
            "--max-input-bytes".into(),
            max_input_bytes.to_string(),
            "--max-memory-bytes".into(),
            max_memory_bytes.to_string(),
            "--json".into(),
            "--suite-out".into(),
            format!("main={}", g.path("drc_main", "report.json").display()),
            "--suite-out".into(),
            format!("antenna={}", g.path("drc_antenna", "report.json").display()),
            "--suite-out".into(),
            format!(
                "latchup={}",
                g.path("check_latchup", "report.json").display()
            ),
            "--suite-rdb".into(),
            format!("main={}", g.path("drc_main", "drc_main.lyrdb").display()),
            "--suite-rdb".into(),
            format!(
                "antenna={}",
                g.path("drc_antenna", "drc_antenna.lyrdb").display()
            ),
            "--suite-overlay".into(),
            format!(
                "main={}",
                g.path("drc_main", signoff::OVERLAYS[0].1).display()
            ),
            "--suite-overlay".into(),
            format!(
                "antenna={}",
                g.path("drc_antenna", signoff::OVERLAYS[1].1).display()
            ),
        ];
        let timeout_secs = prepared
            .iter()
            .map(|(_, step, _, _)| step.timeout_secs)
            .max()
            .unwrap_or(600);
        let limits = ProcessLimits {
            timeout_secs,
            memory_mib: bounds.memory_mib,
            max_log_bytes: bounds.max_log_bytes,
        };
        let log = prepared[0].2.join("command-1");
        let run_result = (|| -> Result<ProcessReceipt> {
            let pin = g
                .tools
                .get("rustdrc")
                .ok_or_else(|| Error::new("DESIGN_GRAPH", "missing tool identity"))?;
            pin.stamp.verify(&main_inv.program)?;
            let fused = g.command("rustdrc", args)?;
            let proc_res = native_process::run(
                &fused.program,
                &fused.args,
                &prepared[0].2,
                &log,
                &limits,
                true,
            )?;
            pin.stamp.verify(&main_inv.program)?;
            Ok(proc_res)
        })();
        let elapsed = started.elapsed().as_secs_f64();
        let proc_receipt = match run_result {
            Ok(p) => p,
            Err(err) => {
                return prepared
                    .into_iter()
                    .map(|(i, step, _, mut receipt)| {
                        receipt.failed(Error::new(err.code, err.message.clone()));
                        receipt.elapsed_seconds = elapsed;
                        let res = self.write_receipt(step, &receipt).map(|()| receipt);
                        (i, res)
                    })
                    .collect();
            }
        };
        let proc_usable = !proc_receipt.timed_out
            && !proc_receipt.log_limit_exceeded
            && matches!(proc_receipt.exit_code, Some(0..=2));
        prepared
            .into_iter()
            .map(|(i, step, _, mut receipt)| {
                receipt.processes.push(proc_receipt.clone());
                let eval = (|| -> Result<Evidence> {
                    if !proc_usable {
                        let code = if proc_receipt.timed_out {
                            "DESIGN_TOOL_TIMEOUT"
                        } else if proc_receipt.log_limit_exceeded {
                            "DESIGN_TOOL_LOG_LIMIT"
                        } else {
                            "DESIGN_TOOL_FAILED"
                        };
                        return Err(Error::new(
                            code,
                            format!(
                                "rustdrc exited {:?}; {} (stderr: {})",
                                proc_receipt.exit_code,
                                tool_diagnostic(&proc_receipt.stderr),
                                proc_receipt.stderr.display()
                            ),
                        ));
                    }
                    let report_path = step
                        .file("report.json")
                        .ok_or_else(|| Error::new("DESIGN_GRAPH", "missing output report.json"))?;
                    let report = json_file(report_path, bounds)?;
                    let sub_exit = if proc_receipt.exit_code == Some(2) {
                        Some(2)
                    } else {
                        match report["status"].as_str() {
                            Some("clean") => Some(0),
                            Some("violations") => Some(1),
                            Some("unverified") => Some(2),
                            _ => proc_receipt.exit_code,
                        }
                    };
                    let ev = signoff::drc(
                        step.id,
                        &report,
                        g.design.pdk.name(),
                        g.design.top(),
                        sub_exit,
                    )?;
                    g.verify_inputs(step)?;
                    Ok(ev)
                })();
                match eval {
                    Ok(evidence) => {
                        let mut size = 0;
                        let captured =
                            step.outputs
                                .iter()
                                .try_fold(BTreeMap::new(), |mut outputs, path| {
                                    if output_optional(step, path, &evidence)
                                        && !storage::ensure_kind(path, false)?
                                    {
                                        return Ok(outputs);
                                    }
                                    let identity = Identity::artifact(path, bounds)?;
                                    size = storage::append_bytes(size, identity.bytes, bounds)?;
                                    outputs.insert(path.clone(), identity);
                                    Ok(outputs)
                                });
                        match captured {
                            Ok(outputs) => {
                                receipt.outputs = outputs;
                                receipt.evidence = evidence.clone();
                                if evidence.verdict == Verdict::Passed {
                                    receipt.status = "completed".into();
                                } else if evidence.verdict == Verdict::Partial {
                                    receipt.status = "partial".into();
                                }
                            }
                            Err(error) => receipt.failed(error),
                        }
                    }
                    Err(error) => receipt.failed(error),
                }
                receipt.elapsed_seconds = elapsed;
                let res = self.write_receipt(step, &receipt).map(|()| receipt);
                (i, res)
            })
            .collect()
    }

    pub(super) fn after_commands(&self, step: &Step, receipt: &Receipt) -> Result<Evidence> {
        let g = self.graph;
        let bounds = &g.limits.resources;
        let output = |name| {
            step.file(name)
                .ok_or_else(|| Error::new("DESIGN_GRAPH", format!("missing output {name}")))
        };
        let prepared = g.cell_lef();
        let mapped = g.path(g.mapped_stage(), "mapped.v");
        let physical = g.physical_stage();
        let def = g.path(physical, "routed.def");
        let exit = receipt
            .processes
            .last()
            .and_then(|process| process.exit_code);
        let check = match step.id {
            "synth" => {
                let generated = read_text(output("raw.v")?, bounds)?;
                let normalized = checks::sanitize(
                    &generated,
                    bounds,
                    &g.profile.buffer,
                    &g.profile.high,
                    &g.profile.low,
                    &g.macros.analog,
                )?;
                let controls = g
                    .clock
                    .iter()
                    .chain(&g.design.reset_port)
                    .chain(&g.design.reset_ports)
                    .map(String::as_str);
                checks::validate_control_ports(&normalized, controls, bounds)?;
                storage::write(
                    output("mapped.v")?,
                    normalized.as_bytes(),
                    bounds.max_text_bytes,
                )?;
                None
            }
            "floorplan" => {
                let compiled = sram::compiled(g)?;
                let cells = lef::parse(&read_text(&prepared, bounds)?, bounds)?;
                let mapped = read_text(&mapped, bounds)?;
                let floor = profiles::floorplan(
                    &g.design,
                    Some(&mapped),
                    &g.tech,
                    &g.profile,
                    &cells,
                    &compiled,
                    bounds,
                )?;
                storage::json(output("floorplan.json")?, &floor, bounds.max_text_bytes)?;
                let dbu = f64::from(g.tech.dbu);
                let die = ["lx", "ly", "ux", "uy"].map(|coord| {
                    floor["die_area"][coord].as_i64().unwrap_or_default() as f64 / dbu
                });
                let mut macros: BTreeMap<_, _> = g.design.macros.iter().flat_map(|spec| {
                    spec.placements.iter().map(|(name, placement)| {
                        (name.clone(), json!({"cell":spec.master,"location_um":placement.origin_um,"orientation":placement.orientation}))
                    })
                }).collect();
                let coord = |value: &Value, key| value[key].as_i64().unwrap_or_default();
                let halo = if compiled.is_empty() {
                    0.0
                } else {
                    profiles::macro_halo(g.design.pdk)
                };
                for m in &compiled {
                    for name in &m.instances {
                        let placement = &floor["macro_placements"][name];
                        let x = coord(placement, "x");
                        let y = coord(placement, "y");
                        macros.insert(
                            name.clone(),
                            json!({
                                "cell":m.name, "location_um":[x as f64 / dbu, y as f64 / dbu],
                                "orientation":placement["orientation"],
                            }),
                        );
                    }
                }
                if let Some(path) = step.file("physical.json") {
                    let mut physical_config =
                        json_file(&g.path("prepare_inputs", "physical.json"), bounds)?;
                    if !compiled.is_empty() && g.design.pdk == crate::design::Pdk::Ihp {
                        physical_config["macro_supply"]["pin_via"] = json!(sram::IHP_SUPPLY_VIA);
                    }
                    if macros.is_empty()
                        && let Some(config) = physical_config.as_object_mut()
                    {
                        config.remove("macro_supply");
                    }
                    storage::json(path, &physical_config, bounds.max_text_bytes)?;
                }
                let density = json!({
                    "top":g.design.top(),"die_um":die,"macro_halo_um":halo,"macros":macros
                });
                storage::json(
                    output("density-floorplan.json")?,
                    &density,
                    bounds.max_text_bytes,
                )?;
                None
            }
            "macro_place" => {
                let report = json_file(output("report.json")?, bounds)?;
                let evidence = macro_place_evidence(&report, exit)?;
                if evidence.verdict != Verdict::Passed {
                    return Ok(evidence);
                }
                let floor = json_file(output("floorplan.json")?, bounds)?;
                let physical_cfg = json_file(output("physical.json")?, bounds)?;
                if !floor.is_object() || !physical_cfg.is_object() {
                    return Err(Error::new(
                        "DESIGN_CHECK_PROTOCOL",
                        "macro_place must emit JSON objects for floorplan and physical config",
                    ));
                }
                sync_macro_place_density_floorplan(
                    g,
                    &floor,
                    &prepared,
                    &mapped,
                    output("density-floorplan.json")?,
                    bounds,
                )?;
                return Ok(evidence);
            }
            "pdn" => {
                let report = json_file(output("report.json")?, bounds)?;
                let evidence = pdn_evidence(&report, exit)?;
                if evidence.verdict == Verdict::Passed
                    && !json_file(output("pdn.json")?, bounds)?.is_object()
                {
                    return Err(Error::new(
                        "DESIGN_CHECK_PROTOCOL",
                        "pdn must emit a JSON object for --out-pdn",
                    ));
                }
                return Ok(evidence);
            }
            "check_netlist_assigns" => Some(checks::netlist_assigns(
                &mapped,
                g.limits.allow_const_assigns,
                bounds,
            )?),
            "check_disconnected_pins" => {
                let buses = g
                    .design
                    .macros
                    .iter()
                    .map(|m| (m.master.clone(), m.pin_buses.clone()))
                    .chain(
                        sram::compiled(g)?
                            .iter()
                            .map(|m| (m.name.clone(), m.bus_ranges())),
                    )
                    .collect();
                Some(checks::disconnected_pins_with_buses(
                    &g.path(physical, "routed.v"),
                    &[&prepared],
                    &[],
                    g.limits.max_disconnected_pins,
                    bounds,
                    &buses,
                )?)
            }
            "report_wirelength" => Some(checks::wirelength(
                &def,
                &[&prepared],
                g.limits.max_wirelength_um,
                bounds,
            )?),
            "report_cell_frequency" => Some(checks::cell_frequency(
                CellSource::Def(&def),
                &[&prepared],
                &[],
                bounds,
            )?),
            "ir_drop" => {
                let result = combined_grid(output("power.json")?, output("ground.json")?, bounds)?;
                return Ok(check_evidence(&result));
            }
            "check_power_grid" => Some(combined_grid(
                &g.path("ir_drop", "power.json"),
                &g.path("ir_drop", "ground.json"),
                bounds,
            )?),
            "sta" => {
                let mut corners = BTreeMap::new();
                for corner in ["tt", "ss", "ff"] {
                    let path = step.file(&format!("report-{corner}.json")).ok_or_else(|| {
                        Error::new("DESIGN_GRAPH", format!("missing {corner} timing output"))
                    })?;
                    let raw = json_file(path, bounds)?;
                    if raw["scope"]["corner"] != corner || raw["scope"]["wire_model"] != "spef_rc" {
                        return Err(Error::new(
                            "DESIGN_CHECK_PROTOCOL",
                            format!("missing extracted {corner} timing report"),
                        ));
                    }
                    corners.insert(corner, native_evidence(step.id, &raw)?);
                }
                if corners.values().all(|ev| ev.verdict == Verdict::Passed) {
                    return Ok(passed(json!(corners)));
                }
                if corners
                    .values()
                    .all(|ev| matches!(ev.verdict, Verdict::Passed | Verdict::Partial))
                {
                    return Ok(Evidence {
                        verdict: Verdict::Partial,
                        metrics: json!(corners),
                        error: Some(checks::Diagnostic {
                            code: "STA_PARTIAL".into(),
                            message: "Incomplete design-rule coverage in one or more corners"
                                .into(),
                        }),
                    });
                }
                let mut failing_corners = Vec::new();
                let mut total_setup = 0u64;
                let mut total_hold = 0u64;
                let mut total_tran = 0u64;
                let mut total_cap = 0u64;
                let mut total_fanout = 0u64;
                for (name, ev) in &corners {
                    if ev.verdict == Verdict::Failed {
                        failing_corners.push(*name);
                        let count = |key: &str| {
                            ev.metrics[key].as_u64().ok_or_else(|| {
                                Error::new(
                                    "DESIGN_CHECK_PROTOCOL",
                                    format!("invalid STA metric {key} for {name}"),
                                )
                            })
                        };
                        total_setup = total_setup.saturating_add(count("violating_endpoints")?);
                        total_hold = total_hold.saturating_add(count("hold_violating_endpoints")?);
                        total_tran = total_tran.saturating_add(count("max_transition_violating")?);
                        total_cap = total_cap.saturating_add(count("max_capacitance_violating")?);
                        total_fanout = total_fanout.saturating_add(count("max_fanout_violating")?);
                    }
                }
                let total_drv = total_tran
                    .saturating_add(total_cap)
                    .saturating_add(total_fanout);
                let corner_list = failing_corners.join(", ");
                let message = if total_setup == 0 && total_hold == 0 && total_drv > 0 {
                    format!(
                        "setup/hold timing met across all corners; DRV-only violations in {corner_list} \
                         (max_transition={total_tran}, max_capacitance={total_cap}, max_fanout={total_fanout})"
                    )
                } else if total_drv == 0 && (total_setup > 0 || total_hold > 0) {
                    format!(
                        "setup/hold timing violations in {corner_list} \
                         ({total_setup} setup, {total_hold} hold)"
                    )
                } else if total_setup > 0 || total_hold > 0 {
                    format!(
                        "setup/hold timing and DRV violations in {corner_list} \
                         ({total_setup} setup, {total_hold} hold; \
                         DRV: max_transition={total_tran}, max_capacitance={total_cap}, max_fanout={total_fanout})"
                    )
                } else {
                    format!("STA check failed in corners: {corner_list}")
                };
                return Ok(findings(json!(corners), false, "STA_CHECK", message));
            }
            "close_antenna" => {
                let base = read_text(&g.path("route", "workspace/HEAD"), bounds)?;
                let head = read_text(&output("workspace")?.join("HEAD"), bounds)?;
                return signoff::closure(
                    &json_file(output("report.json")?, bounds)?,
                    g.design.pdk.name(),
                    base.trim(),
                    head.trim(),
                );
            }
            "drc_main" | "drc_antenna" | "check_latchup" => {
                return signoff::drc(
                    step.id,
                    &json_file(output("report.json")?, bounds)?,
                    g.design.pdk.name(),
                    g.design.top(),
                    exit,
                );
            }
            "lvs" => return signoff::lvs(&json_file(output("report.json")?, bounds)?, exit),
            "lint" | "lec" | "lec_routed" | "sim" => {
                let report = json_file(output("report.json")?, bounds)?;
                let vcd = (step.id == "sim")
                    .then(|| {
                        g.design
                            .simulation
                            .as_ref()?
                            .vcd
                            .as_ref()
                            .map(|vcd| g.dir(step.id).join(vcd))
                    })
                    .flatten();
                return tool_checks::evidence(step.id, &report, exit, vcd.as_deref());
            }
            "drc" | "check_density" | "power" | "referee" => {
                return native_evidence(step.id, &json_file(output("report.json")?, bounds)?);
            }
            "report_manufacturability" => {
                let (report, markdown) = self.manufacturability(step);
                storage::json(
                    output("manufacturability.json")?,
                    &report,
                    bounds.max_text_bytes,
                )?;
                storage::write(
                    output("manufacturability.md")?,
                    markdown.as_bytes(),
                    bounds.max_text_bytes,
                )?;
                return Ok(check_evidence(&report));
            }
            _ => None,
        };
        if let Some(check) = check {
            storage::json(output("report.json")?, &check, bounds.max_text_bytes)?;
            Ok(check_evidence(&check))
        } else {
            Ok(passed(Value::Null))
        }
    }
}
