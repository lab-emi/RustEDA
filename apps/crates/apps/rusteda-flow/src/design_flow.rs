// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Compile and execute the declarative design graph through the native engines.

#![deny(unsafe_code)]

pub(crate) mod abstracts;
mod evidence;
mod graph;
pub(crate) mod native_process;
mod profiles;
mod runner_steps;
mod signoff;
mod sram;
mod storage;
pub(crate) mod sync;
mod tool_checks;

use crate::{
    checks::{Diagnostic, Evidence, Verdict, lef},
    design::{REPORT_SCHEMA, VerifyMode, read_bytes, read_text},
    error::{Error, Result},
    process::{ProcessLimits, ProcessReceipt},
};
pub use abstracts::run_abstract_value;
pub use evidence::report_manufacturability;
use evidence::{
    findings, generated_sdc, json_file, output_optional, passed, primary_sdc, tool_diagnostic,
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
pub use sync::run_sync_value;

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
    pub provisional: bool,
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
            || (matches!(receipt.evidence.verdict, Verdict::Passed | Verdict::Partial)
                && !receipt.processes.iter().all(ProcessReceipt::success)
                && !receipt.clean_fused_suite())
            || (receipt.evidence.verdict == Verdict::Passed
                && !evidence::consistent_pass(expected_step, &receipt.evidence))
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

    // A fused process exits 1 if any suite finds a violation. Only reuse a
    // successful sibling if its own bound report independently checks out.
    fn clean_fused_suite(&self) -> bool {
        let [process] = self.processes.as_slice() else {
            return false;
        };
        if process.timed_out
            || process.log_limit_exceeded
            || process.exit_code != Some(1)
            || !process
                .arguments
                .windows(2)
                .any(|args| args == ["--suite", "all"])
        {
            return false;
        }
        let suite = match self.step.as_str() {
            "drc_main" => "main",
            "drc_antenna" => "antenna",
            "check_latchup" => "latchup",
            _ => return false,
        };
        let metrics = &self.evidence.metrics;
        let (Some(pdk), Some(top)) = (metrics["pdk"].as_str(), metrics["top"].as_str()) else {
            return false;
        };
        let Some(path) = self.outputs.keys().find(|p| p.ends_with("report.json")) else {
            return false;
        };
        if !process.arguments.windows(2).any(|args| {
            args[0] == "--suite-out" && args[1] == format!("{suite}={}", path.display())
        }) {
            return false;
        }
        evidence::json_file(path, &Default::default())
            .and_then(|report| signoff::drc(&self.step, &report, pdk, top, Some(0)))
            .is_ok_and(|row| row.verdict == Verdict::Passed && row.metrics == *metrics)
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
        let total = self.graph.steps.len();
        let mut reports: Vec<Option<Value>> = vec![None; total];
        let mut state: Vec<u8> = vec![0; total]; // 0 = pending, 1 = running, 2 = done
        let mut ok = true;
        let index_of: BTreeMap<&'static str, usize> = self
            .graph
            .steps
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id, i))
            .collect();
        for (i, step) in self.graph.steps.iter().enumerate() {
            if !needed.contains(step.id) {
                reports[i] = Some(json!({"step": step.id, "status": "skipped"}));
                state[i] = 2;
            }
        }
        let max_concurrent = self.graph.threads.max(1);
        std::thread::scope(|scope| -> Result<()> {
            let (tx, rx) = std::sync::mpsc::channel::<Vec<(usize, Result<Receipt>)>>();
            let mut in_flight = 0usize;
            loop {
                let mut progressed = false;
                if in_flight < max_concurrent
                    && let Some(fused) = self.ready_fused_drc(&index_of, &state)?
                {
                    for &(i, _, _) in &fused {
                        state[i] = 1;
                    }
                    in_flight += 1;
                    progressed = true;
                    let graph = self.graph;
                    let tx_step = tx.clone();
                    scope.spawn(move || {
                        let worker = Runner {
                            graph,
                            receipts: BTreeMap::new(),
                            reports: Vec::new(),
                        };
                        let res = worker.execute_fused_drc(fused);
                        let _ = tx_step.send(res);
                    });
                }
                for i in 0..total {
                    if state[i] != 0 {
                        continue;
                    }
                    let step = &self.graph.steps[i];
                    let deps_done = step
                        .depends_on
                        .iter()
                        .all(|dep| index_of.get(dep).is_none_or(|&di| state[di] == 2));
                    if !deps_done {
                        continue;
                    }
                    // Check eligibility before accepting any cached signoff result, even
                    // for --only selections with missing or stale upstream receipts.
                    let blocker = if self.graph.macros.blocked(step.id) {
                        Some(self.graph.macros.diagnostic())
                    } else {
                        self.unavailable_dependency(step).map(|dep| {
                            Error::new(
                                "DESIGN_DEPENDENCY",
                                format!("{dep} has no current usable receipt"),
                            )
                        })
                    };
                    if let Some(blocker) = blocker {
                        if step.selected {
                            let mut receipt = Receipt::new(step, None, BTreeMap::new());
                            receipt.status = "blocked".into();
                            receipt.evidence.verdict = Verdict::Blocked;
                            receipt.evidence.error = Some(blocker.into());
                            if self.graph.macros.blocked(step.id) {
                                receipt.evidence.metrics =
                                    json!({"unresolved_macros": self.graph.macros.unresolved});
                            }
                            self.write_receipt(step, &receipt)?;
                            reports[i] = Some(json!({
                                "step": step.id, "status": &receipt.status, "cache_hit": false,
                                "cache_key": receipt.cache_key, "elapsed_seconds": 0.0,
                                "receipt": self.graph.receipt_path(step.id), "evidence": receipt.evidence,
                            }));
                            ok = false;
                            self.receipts.insert(step.id, receipt);
                        } else {
                            reports[i] = Some(json!({"step": step.id, "status": "skipped"}));
                        }
                        state[i] = 2;
                        progressed = true;
                        continue;
                    }
                    let inputs = self.inputs(step)?;
                    let key = storage::key((&step.cache_key, &inputs))?;
                    if let Some(receipt) = self.current_receipt(step, &key, &inputs) {
                        if !(receipt.evidence.verdict == Verdict::Failed && step.selected) {
                            let cached = receipt.evidence.verdict != Verdict::Failed;
                            let status = if !step.selected {
                                "skipped"
                            } else if cached {
                                "cached"
                            } else {
                                &receipt.status
                            };
                            reports[i] = Some(json!({
                                "step": step.id, "status": status, "cache_hit": cached,
                                "cache_key": receipt.cache_key, "elapsed_seconds": 0.0,
                                "receipt": self.graph.receipt_path(step.id), "evidence": receipt.evidence,
                            }));
                            if step.selected && receipt.evidence.verdict != Verdict::Passed {
                                ok = false;
                            }
                            self.receipts.insert(step.id, receipt);
                            state[i] = 2;
                            progressed = true;
                            continue;
                        }
                    } else if !step.selected {
                        reports[i] = Some(json!({"step": step.id, "status": "skipped"}));
                        state[i] = 2;
                        progressed = true;
                        continue;
                    }
                    // `report_manufacturability` reads `self.receipts`, so run it on the
                    // coordinator thread once all in-flight tasks finish.
                    if step.id == "report_manufacturability" {
                        if in_flight > 0 {
                            continue;
                        }
                        let receipt = self.execute(step, key, inputs)?;
                        reports[i] = Some(json!({
                            "step": step.id, "status": &receipt.status, "cache_hit": false,
                            "cache_key": receipt.cache_key,
                            "elapsed_seconds": receipt.elapsed_seconds,
                            "receipt": self.graph.receipt_path(step.id), "evidence": receipt.evidence,
                        }));
                        if receipt.evidence.verdict != Verdict::Passed {
                            ok = false;
                        }
                        self.receipts.insert(step.id, receipt);
                        state[i] = 2;
                        progressed = true;
                        continue;
                    }
                    if in_flight >= max_concurrent {
                        continue;
                    }
                    state[i] = 1;
                    in_flight += 1;
                    progressed = true;
                    let graph = self.graph;
                    let tx_step = tx.clone();
                    scope.spawn(move || {
                        let worker = Runner {
                            graph,
                            receipts: BTreeMap::new(),
                            reports: Vec::new(),
                        };
                        let res = worker.execute(step, key, inputs);
                        let _ = tx_step.send(vec![(i, res)]);
                    });
                }
                if in_flight == 0 {
                    if progressed {
                        continue;
                    }
                    break;
                }
                let batch = rx.recv().map_err(|_| {
                    Error::new(
                        "DESIGN_FLOW",
                        "parallel step worker terminated unexpectedly",
                    )
                })?;
                in_flight -= 1;
                for (i, result) in batch {
                    let step = &self.graph.steps[i];
                    let receipt = result?;
                    reports[i] = Some(json!({
                        "step": step.id, "status": &receipt.status, "cache_hit": false,
                        "cache_key": receipt.cache_key,
                        "elapsed_seconds": receipt.elapsed_seconds,
                        "receipt": self.graph.receipt_path(step.id), "evidence": receipt.evidence,
                    }));
                    if receipt.evidence.verdict != Verdict::Passed {
                        ok = false;
                    }
                    self.receipts.insert(step.id, receipt);
                    state[i] = 2;
                }
            }
            Ok(())
        })?;
        self.reports = reports
            .into_iter()
            .enumerate()
            .map(|(i, r)| {
                r.unwrap_or_else(|| json!({"step": self.graph.steps[i].id, "status": "skipped"}))
            })
            .collect();
        let manufacturability = self.receipts.get("report_manufacturability").map(|m| {
            json!({
                "ok": m.evidence.verdict == Verdict::Passed, "verdict": m.evidence.verdict,
                "metrics": m.evidence.metrics,
                "json": self.graph.output.join("manufacturability.json"),
                "markdown": self.graph.output.join("manufacturability.md"),
            })
        });
        let error = (!ok).then(|| {
            if self.graph.steps.iter().any(|s| s.selected && self.graph.macros.blocked(s.id)) {
                json!(Diagnostic::from(self.graph.macros.diagnostic()))
            } else {
                json!({"code":"DESIGN_FLOW_FAILED","message":"one or more selected design stages failed or have incomplete coverage"})
            }
        });
        let mut summary = json!({
            "schema": REPORT_SCHEMA, "ok": ok, "command": "rusteda flow run",
            "design_name": self.graph.design.design_name, "top_module": self.graph.design.top(),
            "pdk": self.graph.design.pdk.name(), "scl": self.graph.design.scl(), "verify_mode": self.graph.verify,
            "lint": self.graph.design.lint, "lec": self.graph.design.lec,
            "infer_sram": self.graph.design.infer_sram,
            "macro_place": self.graph.design.macro_place_enabled(),
            "pdn": self.graph.design.pdn_enabled(),
            "threads": self.graph.threads, "device": self.graph.device.name(), "output": self.graph.output,
            "elapsed_seconds": started.elapsed().as_secs_f64(), "python_subprocesses": 0,
            "steps": self.reports, "manufacturability": manufacturability, "error": error,
        });
        self.graph.macros.annotate(&mut summary);
        Ok(summary)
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
        // The aggregate is derived from this run's selected and verified evidence.
        // Do not accept a cached verdict that disagrees with that evidence.
        if step.id == "report_manufacturability" {
            let (report, _) = self.manufacturability(step);
            if json!(evidence::evidence(&report)) != json!(receipt.evidence) {
                return None;
            }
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
            let mut evidence = match runtime_evidence {
                Some(evidence) => evidence,
                None => self.after_commands(step, &receipt)?,
            };
            if step.id == "sta" && !graph.macros.untimed.is_empty() {
                evidence.metrics["untimed_pins"] = json!(graph.macros.untimed);
                evidence.metrics["scope"] = json!("planning");
            }
            if graph.macros.preview && graph::MacroInputs::requires_body(step.id) {
                evidence.metrics = json!({
                    "provisional_virtual_macros": graph.macros.unresolved,
                    "preview_metrics": evidence.metrics,
                });
                if !matches!(step.id, "gds_bundle" | "export_gds")
                    && evidence.verdict == Verdict::Passed
                {
                    evidence.verdict = Verdict::Partial;
                    evidence.error = Some(Diagnostic {
                        code: "PROVISIONAL_VIRTUAL_MACROS".into(),
                        message: "Checks used preview geometry and cannot establish signoff".into(),
                    });
                }
            }
            graph.verify_inputs(step)?;
            if matches!(evidence.verdict, Verdict::Passed | Verdict::Partial)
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
                    generated_sdc(clock, g.design.clock_period_ns, g.design.pdk)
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
            "lvs" if g.design.pdk == crate::design::Pdk::Sky130 => {
                signoff::normalize_sky130_cell_spice(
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
        // Independent read-only command groups (`ir_drop` VDD/VSS solves and
        // trailing `sta` corner reports) execute concurrently while preserving
        // deterministic receipt ordering.
        if step.id == "ir_drop" && step.commands.len() > 1 {
            return self.invoke_parallel(step, &step.commands, receipt, work);
        }
        if step.id == "sta" && step.commands.len() > 4 {
            for invocation in &step.commands[..3] {
                self.invoke(step, invocation, receipt, work)?;
            }
            return self.invoke_parallel(step, &step.commands[3..], receipt, work);
        }
        for invocation in &step.commands {
            self.invoke(step, invocation, receipt, work)?;
        }
        Ok(())
    }

    fn invoke_parallel(
        &self,
        step: &Step,
        invocations: &[Invocation],
        receipt: &mut Receipt,
        work: &Path,
    ) -> Result<()> {
        let bounds = &self.graph.limits.resources;
        let limits = ProcessLimits {
            timeout_secs: step.timeout_secs,
            memory_mib: bounds.memory_mib,
            max_log_bytes: bounds.max_log_bytes,
        };
        let base_idx = receipt.processes.len();
        let mut prepared = Vec::with_capacity(invocations.len());
        for (offset, invocation) in invocations.iter().enumerate() {
            let log = work.join(format!("command-{}", base_idx + offset + 1));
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
            prepared.push((invocation, pin, log, args));
        }
        let limits_ref = &limits;
        let results: Vec<Result<crate::process::ProcessReceipt>> = std::thread::scope(|scope| {
            let handles: Vec<_> = prepared
                .iter()
                .map(|(invocation, _, log, args)| {
                    scope.spawn(move || {
                        native_process::run(
                            &invocation.program,
                            args,
                            work,
                            log,
                            limits_ref,
                            invocation.tool != "rustlvs",
                        )
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| {
                    h.join()
                        .map_err(|_| Error::new("DESIGN_TOOL_FAILED", "command worker panicked"))?
                })
                .collect()
        });
        for ((invocation, pin, _, _), result) in prepared.into_iter().zip(results) {
            let result = result?;
            let usable = result.success()
                || (invocation.report_on_failure
                    && result.exit_code.is_some()
                    && !result.timed_out
                    && !result.log_limit_exceeded
                    && (fs::metadata(&result.stdout).is_ok_and(|meta| meta.len() != 0)
                        || (invocation.stdout.is_none()
                            && step.file("report.json").is_some_and(|p| {
                                fs::metadata(p).is_ok_and(|meta| meta.len() != 0)
                            }))));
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
}
