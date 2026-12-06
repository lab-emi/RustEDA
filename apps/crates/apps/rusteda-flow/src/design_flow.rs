// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Compile and execute the declarative design graph through the native engines.

#![deny(unsafe_code)]

mod graph;
mod native_process;
mod profiles;
mod signoff;
mod sram;
mod storage;
mod tool_checks;

use crate::{
    checks::{self, CellSource, CheckReport, Diagnostic, Evidence, Verdict, lef},
    design::{REPORT_SCHEMA, ResourceLimits, VerifyMode, read_bytes, read_text},
    error::{Error, Result},
    process::{ProcessLimits, ProcessReceipt},
};
use graph::{Graph, Invocation, Step};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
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
    pub infer_sram: bool,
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
            "threads": self.graph.threads, "output": self.graph.output,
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
                return Ok(findings(
                    json!(corners),
                    pass,
                    "STA_CHECK",
                    "one or more timing corners have violations",
                ));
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

fn output_optional(step: &Step, path: &Path, evidence: &Evidence) -> bool {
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

fn primary_sdc(port: &str, period: f64) -> String {
    format!("create_clock -name design_clock -period {period} [get_ports {{{port}}}]\n")
}

fn generated_sdc(port: &str, period: f64) -> String {
    let delay = period * 0.1;
    format!(
        "{}set_input_delay -clock design_clock {delay} [all_inputs]\nset_output_delay -clock design_clock {delay} [all_outputs]\nset_propagated_clock [get_clocks design_clock]\n",
        primary_sdc(port, period)
    )
}

fn json_file(path: &Path, bounds: &ResourceLimits) -> Result<Value> {
    Ok(serde_json::from_slice(&read_bytes(
        path,
        bounds.max_text_bytes,
    )?)?)
}

fn tool_diagnostic(path: &Path) -> String {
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

fn evidence(check: &CheckReport) -> Evidence {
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

fn passed(metrics: Value) -> Evidence {
    Evidence {
        verdict: Verdict::Passed,
        metrics,
        error: None,
    }
}

fn findings(metrics: Value, ok: bool, code: &str, message: impl Into<String>) -> Evidence {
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

fn combined_grid(power: &Path, ground: &Path, bounds: &ResourceLimits) -> Result<CheckReport> {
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

fn native_evidence(step: &str, report: &Value) -> Result<Evidence> {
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
            let drv_violations = drv
                .into_iter()
                .map(|name| metrics.get(name).and_then(Value::as_u64).unwrap_or(0))
                .fold(0, u64::saturating_add);
            findings(
                json!(observed),
                report["schema"] == REPORT_SCHEMA
                    && report["ok"] == true
                    && setup == 0
                    && hold == 0
                    && drv_violations == 0,
                "STA_CHECK",
                format!("{setup} setup, {hold} hold, and {drv_violations} design-rule violations"),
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

fn macro_place_evidence(report: &Value, exit: Option<i32>) -> Result<Evidence> {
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

fn sync_macro_place_density_floorplan(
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

fn pdn_evidence(report: &Value, exit: Option<i32>) -> Result<Evidence> {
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
