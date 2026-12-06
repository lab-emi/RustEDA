// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Compile and execute the declarative design graph through the native engines.

#![deny(unsafe_code)]

mod evidence;
mod graph;
mod native_process;
mod profiles;
mod signoff;
mod sram;
mod storage;
mod tool_checks;

use crate::{
    checks::{self, CellSource, Diagnostic, Evidence, Verdict, lef},
    design::{REPORT_SCHEMA, VerifyMode, read_bytes, read_text},
    error::{Error, Result},
    process::{ProcessLimits, ProcessReceipt},
};
pub use evidence::report_manufacturability;
use evidence::{
    combined_grid, evidence, findings, generated_sdc, json_file, macro_place_evidence,
    native_evidence, output_optional, passed, pdn_evidence, primary_sdc,
    sync_macro_place_density_floorplan, tool_diagnostic,
};
use graph::{Graph, Invocation, Step};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
use storage::Identity;

const RECEIPT_LIMIT: u64 = 8 << 20;
const STEP_RECEIPT: &str = "design-step-receipt";

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub output: Option<PathBuf>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub skip: Vec<String>,
    pub only: Vec<String>,
    pub verify: Option<VerifyMode>,
    pub threads: Option<usize>,
    pub device: Option<rusteda_compute::device::DeviceChoice>,
    pub infer_sram: bool,
    pub lint: bool,
    pub lec: bool,
}

pub fn plan(config: &Path, options: &Options) -> Result<Value> {
    Ok(graph::compile(config, options)?.view())
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    schema: String,
    kind: String,
    step: String,
    status: String,
    recipe_key: String,
    cache_key: Option<String>,
    elapsed_seconds: f64,
    inputs: BTreeMap<PathBuf, Option<Identity>>,
    outputs: BTreeMap<PathBuf, Identity>,
    processes: Vec<ProcessReceipt>,
    evidence: Evidence,
    python_subprocesses: u32,
}

impl Receipt {
    fn new(
        step: &Step,
        cache_key: Option<String>,
        inputs: BTreeMap<PathBuf, Option<Identity>>,
    ) -> Self {
        Self {
            schema: REPORT_SCHEMA.into(),
            kind: STEP_RECEIPT.into(),
            step: step.id.into(),
            status: "failed".into(),
            recipe_key: step.cache_key.clone(),
            cache_key,
            elapsed_seconds: 0.0,
            inputs,
            outputs: BTreeMap::new(),
            processes: Vec::new(),
            evidence: Evidence {
                verdict: Verdict::Failed,
                metrics: Value::Null,
                error: None,
            },
            python_subprocesses: 0,
        }
    }

    fn from_path(path: &Path, expected_step: &str) -> Result<Self> {
        if !storage::ensure_kind(path, false)? {
            return Err(Error::new("DESIGN_STEP_RECEIPT", "step receipt is missing"));
        }
        let receipt: Self = serde_json::from_slice(&read_bytes(path, RECEIPT_LIMIT)?)
            .map_err(|e| Error::new("DESIGN_STEP_RECEIPT", e.to_string()))?;
        let valid_status = matches!(
            (receipt.status.as_str(), receipt.evidence.verdict),
            ("completed", Verdict::Passed)
                | ("partial", Verdict::Partial)
                | ("failed", Verdict::Failed)
                | ("blocked", Verdict::Blocked)
        );
        if receipt.schema != REPORT_SCHEMA
            || receipt.kind != STEP_RECEIPT
            || receipt.step != expected_step
            || !valid_status
            || receipt.python_subprocesses != 0
            || !receipt.elapsed_seconds.is_finite()
            || receipt.elapsed_seconds < 0.0
        {
            return Err(Error::new(
                "DESIGN_STEP_RECEIPT",
                "step receipt identity or verdict is inconsistent",
            ));
        }
        Ok(receipt)
    }

    fn failed(&mut self, error: Error) {
        self.status = "failed".into();
        self.evidence.verdict = Verdict::Failed;
        self.evidence.error = Some(error.into());
    }
}

pub fn run(config: &Path, options: &Options) -> Result<Value> {
    let started = Instant::now();
    let graph = graph::compile(config, options)?;
    let _locked = storage::Output::acquire(&graph.output)?;
    let path = graph.output.join("flow-receipt.json");
    storage::remove_file(&path)?;
    let summary = Runner {
        graph: &graph,
        receipts: BTreeMap::new(),
        reports: Vec::new(),
    }
    .run(started)?;
    storage::json(&path, &summary, RECEIPT_LIMIT)?;
    Ok(summary)
}

struct Runner<'a> {
    graph: &'a Graph,
    receipts: BTreeMap<&'static str, Receipt>,
    reports: Vec<Value>,
}

impl Runner<'_> {
    fn run(mut self, started: Instant) -> Result<Value> {
        let needed = self.required_steps();
        let mut ok = true;
        for step in &self.graph.steps {
            if !needed.contains(step.id) {
                self.reports
                    .push(json!({"step": step.id, "status": "skipped"}));
                continue;
            }
            let tracked = if let Some(dep) = self.unavailable_dependency(step) {
                if step.selected {
                    let mut receipt = Receipt::new(step, None, BTreeMap::new());
                    receipt.status = "blocked".into();
                    receipt.evidence.verdict = Verdict::Blocked;
                    receipt.evidence.error = Some(Diagnostic {
                        code: "DESIGN_DEPENDENCY".into(),
                        message: format!("{dep} has no current usable receipt"),
                    });
                    self.write_receipt(step, &receipt)?;
                    Some((receipt, false))
                } else {
                    None
                }
            } else {
                let inputs = self.inputs(step)?;
                let key = storage::key((&step.cache_key, &inputs))?;
                if let Some(receipt) = self.current_receipt(step, &key, &inputs) {
                    if receipt.evidence.verdict == Verdict::Failed && step.selected {
                        Some((self.execute(step, key, inputs)?, false))
                    } else {
                        let cached = receipt.evidence.verdict != Verdict::Failed;
                        Some((receipt, cached))
                    }
                } else if step.selected {
                    Some((self.execute(step, key, inputs)?, false))
                } else {
                    None
                }
            };
            if let Some((receipt, cached)) = tracked {
                let status = if !step.selected {
                    "skipped"
                } else if cached {
                    "cached"
                } else {
                    &receipt.status
                };
                self.reports.push(json!({
                    "step": step.id, "status": status, "cache_hit": cached, "cache_key": receipt.cache_key,
                    "elapsed_seconds": if step.selected && !cached { receipt.elapsed_seconds } else { 0.0 },
                    "receipt": self.graph.receipt_path(step.id), "evidence": receipt.evidence,
                }));
                if step.selected
                    && matches!(receipt.evidence.verdict, Verdict::Failed | Verdict::Blocked)
                {
                    ok = false;
                }
                self.receipts.insert(step.id, receipt);
            } else {
                self.reports
                    .push(json!({"step": step.id, "status": "skipped"}));
            }
        }
        let manufacturability = self.receipts.get("report_manufacturability").map(|m| {
            json!({
                "ok": m.evidence.verdict == Verdict::Passed, "verdict": m.evidence.verdict,
                "metrics": m.evidence.metrics,
                "json": self.graph.output.join("manufacturability.json"),
                "markdown": self.graph.output.join("manufacturability.md"),
            })
        });
        let error = (!ok).then(|| json!({"code":"DESIGN_FLOW_FAILED","message":"one or more selected design stages failed"}));
        Ok(json!({
            "schema": REPORT_SCHEMA, "ok": ok, "command": "rusteda flow run",
            "design_name": self.graph.design.design_name, "top_module": self.graph.design.top(),
            "pdk": self.graph.design.pdk.name(), "scl": self.graph.design.scl(), "verify_mode": self.graph.verify,
            "infer_sram": self.graph.design.infer_sram,
            "macro_place": self.graph.design.macro_place_enabled(),
            "pdn": self.graph.design.pdn_enabled(),
            "threads": self.graph.threads, "device": self.graph.device.name(), "output": self.graph.output,
            "elapsed_seconds": started.elapsed().as_secs_f64(), "python_subprocesses": 0,
            "steps": self.reports, "manufacturability": manufacturability, "error": error,
        }))
    }

    fn required_steps(&self) -> BTreeSet<&'static str> {
        let mut needed = BTreeSet::new();
        for step in self.graph.steps.iter().rev() {
            if step.selected || needed.contains(step.id) {
                needed.insert(step.id);
                needed.extend(step.depends_on.iter().copied());
            }
        }
        needed
    }

    fn unavailable_dependency(&self, step: &Step) -> Option<&'static str> {
        if step.id == "report_manufacturability" {
            return None;
        }
        step.depends_on.iter().copied().find(|dep| {
            if step.id == "layout_render" && signoff::OVERLAYS.iter().any(|(id, _)| id == dep) {
                return false;
            }
            self.receipts.get(dep).is_none_or(|receipt| {
                let consumed_report = matches!(
                    (step.id, *dep),
                    ("power", "sta") | ("check_power_grid", "ir_drop")
                );
                receipt.evidence.verdict != Verdict::Passed
                    && !(consumed_report && !receipt.outputs.is_empty())
            })
        })
    }

    fn inputs(&self, step: &Step) -> Result<BTreeMap<PathBuf, Option<Identity>>> {
        let graph = self.graph;
        let mut total = 0;
        step.inputs
            .iter()
            .map(|input| {
                let hash = match input.producer {
                    None => graph
                        .identities
                        .get(&input.path)
                        .map(|(identity, _)| identity.clone()),
                    Some(producer) => {
                        let receipt = self.receipts.get(producer);
                        if input.path == graph.receipt_path(producer) && receipt.is_some() {
                            Some(Identity::file(&input.path, &graph.limits.resources)?)
                        } else {
                            receipt.and_then(|r| r.outputs.get(&input.path)).cloned()
                        }
                    }
                };
                if let Some(hash) = &hash {
                    total = storage::append_bytes(total, hash.bytes, &graph.limits.resources)?;
                }
                Ok((input.path.clone(), hash))
            })
            .collect()
    }

    fn current_receipt(
        &self,
        step: &Step,
        key: &str,
        inputs: &BTreeMap<PathBuf, Option<Identity>>,
    ) -> Option<Receipt> {
        self.graph.verify_inputs(step).ok()?;
        for command in &step.commands {
            self.graph
                .tools
                .get(command.tool)?
                .stamp
                .verify(&command.program)
                .ok()?;
        }
        if let Some(tool) = step.runtime_tool {
            let tool = self.graph.tools.get(tool)?;
            tool.stamp.verify(&tool.path).ok()?;
        }
        let receipt = Receipt::from_path(&self.graph.receipt_path(step.id), step.id).ok()?;
        if receipt.evidence.verdict == Verdict::Blocked
            || receipt.recipe_key != step.cache_key
            || receipt.cache_key.as_deref() != Some(key)
            || receipt.inputs != *inputs
            || storage::ensure_kind(&self.graph.dir(step.id), true).ok() != Some(true)
        {
            return None;
        }
        if receipt.evidence.verdict == Verdict::Failed && receipt.outputs.is_empty() {
            return Some(receipt);
        }
        if receipt
            .outputs
            .keys()
            .any(|path| !step.outputs.contains(path))
        {
            return None;
        }
        for path in &step.outputs {
            if !receipt.outputs.contains_key(path)
                && output_optional(step, path, &receipt.evidence)
                && !storage::ensure_kind(path, false).ok()?
            {
                continue;
            }
            let actual = Identity::artifact(path, &self.graph.limits.resources).ok()?;
            if receipt.outputs.get(path) != Some(&actual) {
                return None;
            }
        }
        Some(receipt)
    }

    fn write_receipt(&self, step: &Step, receipt: &Receipt) -> Result<()> {
        storage::json(&self.graph.receipt_path(step.id), receipt, RECEIPT_LIMIT)
    }

    fn execute(
        &self,
        step: &Step,
        cache_key: String,
        inputs: BTreeMap<PathBuf, Option<Identity>>,
    ) -> Result<Receipt> {
        let started = Instant::now();
        let graph = self.graph;
        let bounds = &graph.limits.resources;
        let mut receipt = Receipt::new(step, Some(cache_key), inputs);
        let work = graph.dir(step.id);
        storage::remove_file(&graph.receipt_path(step.id))?;
        if storage::ensure_kind(&work, true)? {
            fs::remove_dir_all(&work)?;
        }
        fs::create_dir(&work)?;
        let result = (|| {
            graph.verify_inputs(step)?;
            self.before_commands(step)?;
            let runtime_evidence = match step.runtime_tool {
                Some("rustsram") => Some(passed(sram::compile(graph, &work, |args| {
                    self.invoke(step, &graph.command("rustsram", args)?, &mut receipt, &work)?;
                    let process = receipt.processes.last().ok_or_else(|| {
                        Error::new("DESIGN_GRAPH", "missing SRAM compiler receipt")
                    })?;
                    json_file(&process.stdout, bounds)
                })?)),
                Some("rustsys") => Some(passed(sram::lec_models(graph, &work, |args| {
                    self.invoke(step, &graph.command("rustsys", args)?, &mut receipt, &work)
                })?)),
                Some(_) => return Err(Error::new("DESIGN_GRAPH", "unknown runtime tool")),
                None => None,
            };
            self.commands(step, &mut receipt, &work)?;
            let evidence = match runtime_evidence {
                Some(evidence) => evidence,
                None => self.after_commands(step, &receipt)?,
            };
            graph.verify_inputs(step)?;
            if evidence.verdict == Verdict::Passed
                && receipt.processes.iter().any(|process| !process.success())
            {
                return Err(Error::new(
                    "DESIGN_CHECK_PROTOCOL",
                    "passing tool report has a failing process exit",
                ));
            }
            Ok(evidence)
        })();
        if let Ok(evidence) = result.as_ref() {
            let mut size = 0;
            let captured = step
                .outputs
                .iter()
                .try_fold(BTreeMap::new(), |mut outputs, path| {
                    if output_optional(step, path, evidence) && !storage::ensure_kind(path, false)?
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
        } else if let Err(error) = result {
            receipt.failed(error);
        }
        receipt.elapsed_seconds = started.elapsed().as_secs_f64();
        self.write_receipt(step, &receipt)?;
        Ok(receipt)
    }

    fn before_commands(&self, step: &Step) -> Result<()> {
        let g = self.graph;
        let bounds = &g.limits.resources;
        match step.id {
            "prepare_inputs" => {
                let p = |name| g.path(step.id, name);
                let combined = profiles::combine_lef(&g.lefs, bounds)?;
                let cells = lef::parse(&combined, bounds)?;
                storage::write(&p("cells.lef"), combined.as_bytes(), bounds.max_text_bytes)?;
                storage::json(
                    &p("routing.json"),
                    &g.profile.routing,
                    bounds.max_text_bytes,
                )?;
                let mut physical = g.profile.physical.clone();
                if let Some(clock) = &g.clock {
                    physical["clock"]["port"] = json!(clock);
                    let primary = primary_sdc(clock, g.design.clock_period_ns);
                    storage::write(&p("cts.sdc"), primary.as_bytes(), bounds.max_text_bytes)?;
                } else if let Some(object) = physical.as_object_mut() {
                    object.remove("clock");
                }
                let sdc = if let Some(source) = &g.sdc_source {
                    read_text(source, bounds)?
                } else if let Some(clock) = &g.clock {
                    generated_sdc(clock, g.design.clock_period_ns)
                } else {
                    return Err(Error::new(
                        "DESIGN_CLOCK",
                        "clock_port is required to generate SDC",
                    ));
                };
                storage::write(&p("design.sdc"), sdc.as_bytes(), bounds.max_text_bytes)?;
                storage::json(&p("physical.json"), &physical, bounds.max_text_bytes)?;
                storage::write(
                    &p("ir-tech.json"),
                    g.profile.ir_tech.as_bytes(),
                    bounds.max_text_bytes,
                )?;
                if let Some(output) = step.file("magic.tech")
                    && let Some(extract) = &g.assets.magic_extract
                {
                    let mut magic = read_text(&g.assets.magic, bounds)?;
                    if !magic.lines().any(|line| line.trim() == "extract") {
                        magic.push('\n');
                        magic.push_str(&read_text(extract, bounds)?);
                    }
                    storage::write(output, magic.as_bytes(), bounds.max_text_bytes)?;
                }
                let floor =
                    profiles::floorplan(&g.design, None, &g.tech, &g.profile, &cells, &[], bounds)?;
                storage::json(&p("floorplan.json"), &floor, bounds.max_text_bytes)?;
            }
            "synth" if g.design.infer_sram => fs::create_dir(g.path(step.id, "sram"))?,
            "lec" | "lec_routed" => {
                if g.rtl.len() > 1 {
                    tool_checks::gold_sources(&g.rtl, &g.path(step.id, "gold.sv"), bounds)?;
                }
                if g.design.infer_sram {
                    let netlist = if step.id == "lec" {
                        g.path(g.mapped_stage(), "mapped.v")
                    } else {
                        g.path(g.physical_stage(), "routed.v")
                    };
                    sram::lec_gate(g, &netlist, &g.path(step.id, "gate.v"))?;
                }
            }
            "sim" => {
                if let Some(vcd) = g
                    .design
                    .simulation
                    .as_ref()
                    .and_then(|spec| spec.vcd.as_ref())
                    && let Some(parent) = g.dir(step.id).join(vcd).parent()
                {
                    fs::create_dir_all(parent)?;
                }
            }
            "place" | "cts" | "resize" | "route" | "close_antenna" => {
                let prior = step
                    .depends_on
                    .last()
                    .ok_or_else(|| Error::new("DESIGN_GRAPH", "missing prior physical stage"))?;
                storage::copy_workspace(
                    &g.path(prior, "workspace"),
                    &g.path(step.id, "workspace"),
                    bounds,
                )?;
                if step.id == "cts" && g.clock.is_none() {
                    storage::json(
                        &g.path(step.id, "cts.json"),
                        &json!({"status":"no_primary_clock"}),
                        bounds.max_text_bytes,
                    )?;
                }
            }
            "lvs" if g.design.pdk == crate::design::Pdk::Ihp => {
                signoff::normalize_ihp_cell_cdl(
                    &g.assets.cell_cdl,
                    &g.path(step.id, "cell.cdl"),
                    bounds,
                )?;
            }
            "ir_drop" => {
                signoff::ir_power_table(
                    &g.path("power", "report.json"),
                    &g.path(step.id, "power-tt.json"),
                    bounds,
                )?;
            }
            _ => {}
        }
        Ok(())
    }

    fn commands(&self, step: &Step, receipt: &mut Receipt, work: &Path) -> Result<()> {
        for invocation in &step.commands {
            self.invoke(step, invocation, receipt, work)?;
        }
        Ok(())
    }

    fn invoke(
        &self,
        step: &Step,
        invocation: &Invocation,
        receipt: &mut Receipt,
        work: &Path,
    ) -> Result<()> {
        let bounds = &self.graph.limits.resources;
        let limits = ProcessLimits {
            timeout_secs: step.timeout_secs,
            memory_mib: bounds.memory_mib,
            max_log_bytes: bounds.max_log_bytes,
        };
        let log = work.join(format!("command-{}", receipt.processes.len() + 1));
        let pin = self
            .graph
            .tools
            .get(invocation.tool)
            .ok_or_else(|| Error::new("DESIGN_GRAPH", "missing tool identity"))?;
        pin.stamp.verify(&invocation.program)?;
        let mut args = invocation.args.clone();
        for overlay in &invocation.optional_overlays {
            if receipt.inputs.get(overlay).is_some_and(Option::is_some) {
                args.extend(["--overlay".into(), overlay.display().to_string()]);
            }
        }
        if let Some(kind) = invocation.sram_inputs {
            args.extend(sram::command_inputs(self.graph, kind)?);
        }
        // RustLVS uses its in-process extractor with an empty environment.
        let result = native_process::run(
            &invocation.program,
            &args,
            work,
            &log,
            &limits,
            invocation.tool != "rustlvs",
        )?;
        let usable = result.success()
            || (invocation.report_on_failure
                && result.exit_code.is_some()
                && !result.timed_out
                && !result.log_limit_exceeded
                && (fs::metadata(&result.stdout).is_ok_and(|meta| meta.len() != 0)
                    || (invocation.stdout.is_none()
                        && step
                            .file("report.json")
                            .is_some_and(|p| fs::metadata(p).is_ok_and(|meta| meta.len() != 0)))));
        receipt.processes.push(result);
        pin.stamp.verify(&invocation.program)?;
        let result = receipt
            .processes
            .last()
            .ok_or_else(|| Error::new("DESIGN_GRAPH", "missing process result"))?;
        if let Some(path) = &invocation.stdout {
            let maximum = if path.extension().is_some_and(|s| s == "json") {
                bounds.max_log_bytes.min(bounds.max_text_bytes)
            } else {
                bounds.max_log_bytes
            };
            let bytes = read_bytes(&result.stdout, maximum)?;
            storage::write(path, &bytes, maximum)?;
        }
        if !usable {
            let message = format!(
                "{} exited {:?}; {} (stderr: {})",
                invocation.tool,
                result.exit_code,
                tool_diagnostic(&result.stderr),
                result.stderr.display()
            );
            let code = if result.timed_out {
                "DESIGN_TOOL_TIMEOUT"
            } else if result.log_limit_exceeded {
                "DESIGN_TOOL_LOG_LIMIT"
            } else {
                "DESIGN_TOOL_FAILED"
            };
            return Err(Error::new(code, message));
        }
        Ok(())
    }

    fn after_commands(&self, step: &Step, receipt: &Receipt) -> Result<Evidence> {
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
                return Ok(evidence(&result));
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
                let pass = corners
                    .values()
                    .all(|corner| corner.verdict == Verdict::Passed);
                let mut failing_corners = Vec::new();
                let mut total_setup = 0u64;
                let mut total_hold = 0u64;
                let mut total_tran = 0u64;
                let mut total_cap = 0u64;
                let mut total_fanout = 0u64;
                for (name, ev) in &corners {
                    if ev.verdict != Verdict::Passed {
                        failing_corners.push(*name);
                        if let Some(m) = ev.metrics.as_object() {
                            total_setup = total_setup.saturating_add(
                                m.get("violating_endpoints")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(0),
                            );
                            total_hold = total_hold.saturating_add(
                                m.get("hold_violating_endpoints")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(0),
                            );
                            total_tran = total_tran.saturating_add(
                                m.get("max_transition_violating")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(0),
                            );
                            total_cap = total_cap.saturating_add(
                                m.get("max_capacitance_violating")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(0),
                            );
                            total_fanout = total_fanout.saturating_add(
                                m.get("max_fanout_violating")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(0),
                            );
                        }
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
                         ({total_setup} setup, {total_hold} hold; DRV clean)"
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
                return Ok(findings(json!(corners), pass, "STA_CHECK", message));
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
                let input = step
                    .depends_on
                    .iter()
                    .filter_map(|id| {
                        self.receipts
                            .get(id)
                            .map(|r| (id.to_string(), r.evidence.clone()))
                    })
                    .collect();
                let (report, markdown) =
                    checks::manufacturability(input, g.verify == VerifyMode::Referee);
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
                return Ok(evidence(&report));
            }
            _ => None,
        };
        if let Some(check) = check {
            storage::json(output("report.json")?, &check, bounds.max_text_bytes)?;
            Ok(evidence(&check))
        } else {
            Ok(passed(Value::Null))
        }
    }
}
