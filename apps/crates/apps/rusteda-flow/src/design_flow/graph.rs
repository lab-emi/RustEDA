// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{
    Options, native_process,
    profiles::{Assets, Profile, Technology},
    sram,
    storage::{self, FileStamp, Identity},
};
use crate::{
    checks,
    design::{self, Design, DesignLimits, ResourceLimits, VerifyMode, read_text},
    engine,
    error::{Error, Result},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    env,
    path::{Path, PathBuf},
};

mod macros;
mod steps;
pub(super) use macros::MacroInputs;

#[derive(Debug, Serialize)]
pub(super) struct Tool {
    pub path: PathBuf,
    #[serde(flatten)]
    pub identity: Identity,
    #[serde(skip)]
    pub stamp: FileStamp,
}

#[derive(Debug, Serialize)]
pub(super) struct Invocation {
    pub tool: &'static str,
    pub program: PathBuf,
    pub tool_sha256: String,
    pub args: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stdout: Option<PathBuf>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub report_on_failure: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub optional_overlays: Vec<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sram_inputs: Option<SramInputs>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SramInputs {
    StaImport,
    LibertyTt,
    Resize,
    Lvs,
    Simulation,
    MacroLef,
}

impl Invocation {
    fn capture(mut self, path: PathBuf) -> Self {
        self.stdout = Some(path);
        self
    }

    fn findings(mut self) -> Self {
        self.report_on_failure = true;
        self
    }

    fn with_srams(mut self, enabled: bool, inputs: SramInputs) -> Self {
        self.sram_inputs = enabled.then_some(inputs);
        self
    }
}

#[derive(Debug, Serialize)]
pub(super) struct Step {
    pub id: &'static str,
    pub action: &'static str,
    pub depends_on: Vec<&'static str>,
    pub commands: Vec<Invocation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime_tool: Option<&'static str>,
    pub inputs: Vec<Input>,
    pub outputs: Vec<PathBuf>,
    pub timeout_secs: u64,
    pub cache_key: String,
    pub selected: bool,
}

impl Step {
    pub fn file(&self, name: &str) -> Option<&Path> {
        self.outputs
            .iter()
            .find(|p| p.file_name().is_some_and(|n| n == name))
            .map(PathBuf::as_path)
    }
}

#[derive(Debug, Serialize)]
pub(super) struct Input {
    pub path: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub producer: Option<&'static str>,
}

pub(super) struct Graph {
    pub design: Design,
    pub limits: DesignLimits,
    pub verify: VerifyMode,
    pub threads: usize,
    pub device: rusteda_compute::device::DeviceChoice,
    pub output: PathBuf,
    pub tools: BTreeMap<&'static str, Tool>,
    pub assets: Assets,
    pub profile: Profile,
    pub tech: Technology,
    pub cell_cdl_inputs: BTreeSet<PathBuf>,
    pub clock: Option<String>,
    pub lefs: Vec<PathBuf>,
    pub sdc_source: Option<PathBuf>,
    pub pdn_spec: Option<PathBuf>,
    pub rtl: Vec<PathBuf>,
    pub simulation: Option<SimulationInputs>,
    pub steps: Vec<Step>,
    pub identities: BTreeMap<PathBuf, (Identity, FileStamp)>,
    pub config: PathBuf,
    pub macros: MacroInputs,
    pub implementation: Identity,
}

pub(super) struct SimulationInputs {
    pub testbench: Option<PathBuf>,
    pub sdf: Option<PathBuf>,
    pub inputs: BTreeSet<PathBuf>,
}

impl Graph {
    pub fn verify_inputs(&self, step: &Step) -> Result<()> {
        let external = step
            .inputs
            .iter()
            .filter(|input| input.producer.is_none())
            .map(|i| &i.path);
        for path in external
            .chain([&self.config])
            .chain(self.macros.manifests.keys())
        {
            let (identity, stamp) = self
                .identities
                .get(path)
                .ok_or_else(|| Error::new("DESIGN_GRAPH", "missing static input identity"))?;
            stamp.verify(path)?;
            self.macros.verify_digest(path, &identity.sha256)?;
        }
        Ok(())
    }

    pub fn dir(&self, step: &str) -> PathBuf {
        self.output.join("artifacts").join(step)
    }

    pub fn path(&self, step: &str, name: &str) -> PathBuf {
        self.dir(step).join(name)
    }

    pub fn physical_stage(&self) -> &'static str {
        if self.design.close_antenna {
            "close_antenna"
        } else {
            "route"
        }
    }

    pub fn mapped_stage(&self) -> &'static str {
        if self.design.infer_sram {
            "compile_srams"
        } else {
            "synth"
        }
    }

    pub fn floorplan_stage(&self) -> &'static str {
        if self.design.macro_place_enabled() {
            "macro_place"
        } else {
            "floorplan"
        }
    }

    pub fn tech_lef(&self) -> PathBuf {
        if self.design.infer_sram && self.design.pdk == design::Pdk::Ihp {
            self.path("compile_srams", "tech.lef")
        } else {
            self.assets.tech_lef.clone()
        }
    }

    pub fn cell_lef(&self) -> PathBuf {
        self.path(
            if self.design.infer_sram {
                "compile_srams"
            } else {
                "prepare_inputs"
            },
            "cells.lef",
        )
    }

    fn rc_stage(&self) -> &'static str {
        if self.design.infer_sram && self.design.pdk == design::Pdk::Ihp {
            "compile_srams"
        } else {
            "prepare_inputs"
        }
    }

    pub fn receipt_path(&self, step: &str) -> PathBuf {
        self.output
            .join("steps")
            .join(format!("{step}.receipt.json"))
    }

    pub fn command(&self, tool: &'static str, mut args: Vec<String>) -> Result<Invocation> {
        let binary = self
            .tools
            .get(tool)
            .ok_or_else(|| Error::new("DESIGN_TOOL", format!("tool {tool} was not resolved")))?;
        if self.device != rusteda_compute::device::DeviceChoice::Auto
            && tool != "referee"
            && !args
                .iter()
                .any(|a| a == "--device" || a.starts_with("--device="))
        {
            let mut prefixed = Vec::with_capacity(args.len() + 2);
            prefixed.push("--device".to_owned());
            prefixed.push(self.device.name().to_owned());
            prefixed.extend(args);
            args = prefixed;
        }
        if args.len() > crate::process::MAX_ARGUMENTS
            || args.iter().any(|a| a.contains('\0'))
            || args.iter().map(String::len).sum::<usize>() > 1024 * 1024
        {
            return Err(Error::new(
                "DESIGN_COMMAND",
                "invalid tool argument count, size or content",
            ));
        }
        Ok(Invocation {
            tool,
            program: binary.path.clone(),
            tool_sha256: binary.identity.sha256.clone(),
            args,
            stdout: None,
            report_on_failure: false,
            optional_overlays: Vec::new(),
            sram_inputs: None,
        })
    }

    fn road(&self, workspace: Option<&Path>, args: Vec<String>) -> Result<Invocation> {
        let b = &self.limits.resources;
        let mut prefix = args![
            "--threads",
            self.threads,
            "--max-cells",
            b.max_records.min(250_000),
            "--max-input-mib",
            (b.max_text_bytes >> 20).max(1),
            "--max-rows",
            b.max_rows,
            "--max-expansions",
            b.max_route_expansions,
            "--max-nets",
            b.max_records.min(250_000),
            "--max-pins",
            b.max_records.min(1_000_000),
            "--max-aliases",
            b.max_records.min(500_000),
        ];
        if let Some(workspace) = workspace {
            prefix.extend(args!["--workspace", workspace.display()]);
        }
        prefix.extend(args);
        self.command("rustroad", prefix)
    }

    fn add(
        &mut self,
        id: &'static str,
        action: &'static str,
        deps: &[&'static str],
        external: impl IntoIterator<Item = PathBuf>,
        names: &[&str],
        commands: Vec<Invocation>,
    ) -> Result<()> {
        let mut inputs = BTreeMap::new();
        // Preserve the exact signoff inputs for offline receipt verification. Planning
        // uses the canonical projection so a body edit cannot invalidate cached routes.
        let signoff = MacroInputs::requires_body(id);
        let raw_config = (self.macros.plan_key.is_none() || signoff).then(|| self.config.clone());
        let manifests = self.macros.manifests.keys().filter(|_| signoff).cloned();
        for path in external.into_iter().chain(raw_config).chain(manifests) {
            let (hash, _) = self.identities.get(&path).ok_or_else(|| {
                Error::new(
                    "DESIGN_GRAPH",
                    format!("missing SHA-256 for {}", path.display()),
                )
            })?;
            inputs.insert(
                path.clone(),
                Input {
                    path,
                    sha256: Some(hash.sha256.clone()),
                    producer: None,
                },
            );
        }
        let deps: Vec<_> = (self.design.infer_sram
            && commands.iter().any(|command| command.sram_inputs.is_some())
            && !deps.contains(&"compile_srams"))
        .then_some("compile_srams")
        .into_iter()
        .chain(deps.iter().copied())
        .collect();
        let mut upstream = Vec::new();
        for &dep in &deps {
            let producer = self
                .steps
                .iter()
                .find(|step| step.id == dep)
                .ok_or_else(|| {
                    Error::new("DESIGN_GRAPH", format!("unknown dependency {dep} of {id}"))
                })?;
            upstream.push((dep, &producer.cache_key));
            for path in &producer.outputs {
                inputs.insert(
                    path.clone(),
                    Input {
                        path: path.clone(),
                        sha256: None,
                        producer: Some(dep),
                    },
                );
            }
        }
        if id == "report_manufacturability" {
            for &dep in &deps {
                let path = self.receipt_path(dep);
                inputs.insert(
                    path.clone(),
                    Input {
                        path,
                        sha256: None,
                        producer: Some(dep),
                    },
                );
            }
        }
        let outputs: Vec<_> = names
            .iter()
            .map(|name| {
                if id == "report_manufacturability" {
                    self.output.join(name)
                } else {
                    self.path(id, name)
                }
            })
            .collect();
        let inputs: Vec<_> = inputs.into_values().collect();
        let timeout_secs = self
            .limits
            .timeout_secs
            .unwrap_or(self.limits.resources.timeout_secs);
        let runtime_tool = match id {
            "compile_srams" => Some("rustsram"),
            "lec_models" => Some("rustsys"),
            _ => None,
        };
        let bodies = matches!(id, "gds_bundle" | "export_gds").then_some((
            &self.macros.bodies,
            &self.macros.unresolved,
            self.macros.preview,
        ));
        let cache_key = storage::key((
            design::DESIGN_SCHEMA,
            &self.macros.plan_key,
            bodies,
            &self.implementation,
            id,
            action,
            &inputs,
            &outputs,
            &commands,
            &upstream,
            timeout_secs,
            self.threads,
            &self.limits,
            runtime_tool.map(|name| &self.tools[name]),
        ))?;
        self.steps.push(Step {
            id,
            action,
            depends_on: deps,
            commands,
            runtime_tool,
            inputs,
            outputs,
            timeout_secs,
            cache_key,
            selected: true,
        });
        Ok(())
    }

    pub fn view(&self) -> Value {
        let mut view = json!({
            "schema": design::REPORT_SCHEMA, "ok": true, "command": "rusteda flow plan",
            "design_schema": design::DESIGN_SCHEMA, "design_name": self.design.design_name,
            "top_module": self.design.top(), "pdk": self.design.pdk.name(), "scl": self.design.scl(),
            "clock_port": self.clock, "threads": self.threads, "device": self.device.name(), "verify_mode": self.verify, "output": self.output,
            "infer_sram": self.design.infer_sram,
            "macro_place": self.design.macro_place_enabled(),
            "pdn": self.design.pdn_enabled(),
            "pdk_assets": self.assets, "tools": self.tools, "resource_limits": self.limits.resources,
            "cache_key_kind": "recipe", "steps": self.steps, "python_subprocesses": 0
        });
        if self.macros.plan_key.is_some() {
            view["macro_interface_revs"] = json!(self.macros.interfaces);
            view["macro_body_revs"] = json!(self.macros.bodies);
            self.macros.annotate(&mut view);
            for (step, node) in self
                .steps
                .iter()
                .zip(view["steps"].as_array_mut().into_iter().flatten())
            {
                if self.macros.blocked(step.id) {
                    node["blocker"] = json!(checks::Diagnostic::from(self.macros.diagnostic()));
                }
            }
        }
        view
    }
}

macro_rules! arguments {
    ($($arg:expr),* $(,)?) => { vec![$($arg.to_string()),*] }
}
use arguments as args;

pub(super) fn compile(path: &Path, options: &Options) -> Result<Graph> {
    let path = design::regular(path)?;
    let base = path
        .parent()
        .ok_or_else(|| Error::new("DESIGN_CONFIG", "design config has no parent directory"))?;
    let config_stamp = FileStamp::for_path(&path)?;
    let mut design = Design::load(&path)?;
    design.provisional |= options.provisional;
    design.infer_sram |= options.infer_sram;
    design.lint |= options.lint;
    design.lec |= options.lec;
    let device = options
        .device
        .or_else(|| {
            design
                .device
                .as_deref()
                .and_then(rusteda_compute::device::DeviceChoice::parse)
        })
        .unwrap_or_else(rusteda_compute::device::DeviceChoice::from_env_or_default);
    let limits = design.limits.clone().unwrap_or_default();
    limits.validate()?;
    let bounds = &limits.resources;
    let threads = options.threads.or(design.threads).unwrap_or(2);
    design::validate_threads(threads)?;
    let verify = options.verify.unwrap_or(design.verify_mode);
    let output = storage::absolute_output(
        &options
            .output
            .clone()
            .unwrap_or_else(|| base.join(format!("{}-flow", design.design_name))),
    )?;
    let mut rtl = design
        .rtl_files
        .iter()
        .map(|path| design::resolve(base, path))
        .collect::<Result<Vec<_>>>()?;
    let mut rtl_sources = rtl_inputs(&rtl, bounds)?;
    let simulation = design
        .simulation
        .as_ref()
        .map(|spec| {
            let resolve = |path: &PathBuf| design::resolve(base, path);
            let testbench = spec.testbench.as_ref().map(resolve).transpose()?;
            let sdf = spec.sdf.as_ref().map(resolve).transpose()?;
            let mut inputs = rtl_inputs(testbench.as_slice(), bounds)?;
            inputs.extend(sdf.iter().cloned());
            Ok::<_, Error>(SimulationInputs {
                testbench,
                sdf,
                inputs,
            })
        })
        .transpose()?;
    let sdc_source = design
        .sdc
        .as_deref()
        .map(|p| design::resolve(base, p))
        .transpose()?;
    let pdn_spec = design
        .pdn
        .as_ref()
        .and_then(|pdn| pdn.spec.as_deref())
        .map(|p| design::resolve(base, p))
        .transpose()?;
    let clock = match (&design.clock_port, &sdc_source) {
        (Some(port), _) => Some(port.clone()),
        (None, Some(source)) => {
            checks::clock_port_from_sdc(&read_text(source, bounds)?)?.map(str::to_owned)
        }
        _ => None,
    };
    let assets = Assets::load(
        design::discover_pdk(
            design.pdk,
            design.scl(),
            design.pdk_root.as_ref().map(|p| base.join(p)),
        )?,
        design.pdk,
        design.scl(),
        design
            .cell_cdl
            .as_deref()
            .map(|path| design::resolve(base, path))
            .transpose()?,
    )?;
    let mut cell_cdl_inputs = super::profiles::cell_netlist_inputs(&assets.cell_cdl, bounds)?;
    let sram_inputs = if design.infer_sram {
        sram::pdk_inputs(&assets.root, design.pdk)?
    } else {
        Vec::new()
    };
    let mut profile = Profile::new(&design, threads, bounds);
    let current_exe = env::current_exe()?;
    let (tools, tech) = std::thread::scope(|scope| -> Result<_> {
        let tools_handle = scope.spawn(|| tools(&design, base, verify, bounds));
        let tech_res = Technology::load(&assets, &profile, bounds)?;
        let tools_res = tools_handle
            .join()
            .map_err(|_| Error::new("DESIGN_GRAPH", "tool pinning worker panicked"))??;
        Ok((tools_res, tech_res))
    })?;
    let implementation = if let Some(tool) = tools.get("rusteda").filter(|t| t.path == current_exe)
    {
        tool.identity.clone()
    } else {
        Identity::file(&current_exe, bounds)?
    };
    let mut lefs = vec![assets.cell_lef.clone()];
    let mut gds = vec![assets.cell_gds.clone()];
    let mut liberty: BTreeMap<&str, Vec<PathBuf>> = assets
        .liberty
        .iter()
        .map(|(&key, path)| (key, vec![path.clone()]))
        .collect();
    let macros = MacroInputs::resolve(
        &mut design,
        base,
        tech.dbu,
        bounds,
        &mut lefs,
        &mut gds,
        &mut liberty,
    )?;
    // Route SPEF extraction feeds planning STA. A request for device-level
    // PEX needs the actual body, even when preview streamout is enabled.
    if !macros.unresolved.is_empty()
        && options
            .only
            .iter()
            .chain(&options.to)
            .chain(&options.from)
            .any(|id| matches!(id.as_str(), "pex" | "signoff_pex" | "signoff-pex"))
    {
        return Err(macros.diagnostic());
    }
    for shell in &macros.shells {
        if !rtl_sources.contains(shell) {
            rtl.push(shell.clone());
        }
    }
    rtl_sources.extend(rtl_inputs(&macros.shells, bounds)?);
    for (name, usage) in &macros.supplies {
        let kind = if usage == "POWER" { "power" } else { "ground" };
        if profile.physical[format!("{kind}_pin")] != *name {
            let pins = profile.physical[format!("body_{kind}_pins")]
                .as_array_mut()
                .ok_or_else(|| Error::new("DESIGN_MACRO_ABSTRACT", "missing PDK supply role"))?;
            if !pins.iter().any(|n| n == name) {
                pins.push(json!(name));
            }
        }
    }
    for cdl in &macros.cdl {
        cell_cdl_inputs.extend(super::profiles::cell_netlist_inputs(cdl, bounds)?);
    }
    let macro_verilog = rtl_inputs(&macros.verilog, bounds)?;
    let mut simulation = simulation;
    if let Some(inputs) = &mut simulation {
        inputs.inputs.extend(macro_verilog.iter().cloned());
    }
    let external: BTreeSet<_> = assets
        .inputs()
        .chain(macros.manifests.keys().map(PathBuf::as_path))
        .chain(macro_verilog.iter().map(PathBuf::as_path))
        .chain(cell_cdl_inputs.iter().map(PathBuf::as_path))
        .chain(rtl_sources.iter().map(PathBuf::as_path))
        .chain(
            simulation
                .iter()
                .flat_map(|sim| sim.inputs.iter().map(PathBuf::as_path)),
        )
        .chain(sram_inputs.iter().map(PathBuf::as_path))
        .chain(
            lefs.iter()
                .chain(&gds)
                .chain(liberty.values().flatten())
                .map(PathBuf::as_path),
        )
        .chain(sdc_source.as_deref())
        .chain(pdn_spec.as_deref())
        .chain([path.as_path()])
        .collect();
    let overlaps = |path: &Path| {
        path.starts_with(output.join("artifacts")) || path.starts_with(output.join("steps"))
    };
    let mut bytes = 0;
    for tool in tools.values() {
        if overlaps(&tool.path) {
            return Err(Error::new(
                "DESIGN_INPUT",
                format!("tool overlaps managed output: {}", tool.path.display()),
            ));
        }
        bytes = storage::append_bytes(bytes, tool.identity.bytes, bounds)?;
    }
    let external_list: Vec<&Path> = external.into_iter().collect();
    for &p in &external_list {
        if overlaps(p) {
            return Err(Error::new(
                "DESIGN_INPUT",
                format!("input overlaps managed flow output: {}", p.display()),
            ));
        }
    }
    let pin_workers = threads.clamp(1, 8).min(external_list.len().max(1));
    let pinned_external: Vec<(PathBuf, Identity, FileStamp)> =
        if pin_workers <= 1 || external_list.len() < 4 {
            let mut out = Vec::with_capacity(external_list.len());
            for p in external_list {
                let (identity, stamp) = FileStamp::pin(p, bounds)?;
                out.push((p.to_path_buf(), identity, stamp));
            }
            out
        } else {
            let chunk_size = external_list.len().div_ceil(pin_workers);
            std::thread::scope(|scope| -> Result<Vec<(PathBuf, Identity, FileStamp)>> {
                let mut handles = Vec::with_capacity(pin_workers);
                for chunk in external_list.chunks(chunk_size) {
                    handles.push(scope.spawn(move || -> Result<_> {
                        let mut local = Vec::with_capacity(chunk.len());
                        for &p in chunk {
                            let (identity, stamp) = FileStamp::pin(p, bounds)?;
                            local.push((p.to_path_buf(), identity, stamp));
                        }
                        Ok(local)
                    }));
                }
                let mut out = Vec::with_capacity(external_list.len());
                for handle in handles {
                    let chunk = handle.join().map_err(|_| {
                        Error::new("DESIGN_GRAPH", "input pinning worker panicked")
                    })??;
                    out.extend(chunk);
                }
                Ok(out)
            })?
        };
    let mut identities = BTreeMap::new();
    for (p, identity, stamp) in pinned_external {
        bytes = storage::append_bytes(bytes, identity.bytes, bounds)?;
        identities.insert(p, (identity, stamp));
    }

    config_stamp.verify(&path)?;
    for manifest in macros.manifests.keys() {
        macros.verify_digest(manifest, &identities[manifest].0.sha256)?;
    }
    let mut graph = Graph {
        design,
        macros,
        limits,
        verify,
        threads,
        device,
        output,
        tools,
        assets,
        profile,
        tech,
        cell_cdl_inputs,
        clock,
        lefs,
        sdc_source,
        pdn_spec,
        rtl,
        simulation,
        steps: Vec::new(),
        identities,
        config: path,
        implementation,
    };
    steps::compile(&mut graph, &gds, rtl_sources, &liberty, sram_inputs)?;
    select(&mut graph.steps, options)?;
    // A cached upstream artifact may feed another stage. It must not turn a skipped
    // check into a pass when the same output directory is used for a narrower run.
    let skipped: BTreeSet<_> = graph
        .steps
        .iter()
        .filter(|s| !s.selected)
        .map(|s| s.id)
        .collect();
    if let Some(summary) = graph
        .steps
        .iter_mut()
        .find(|s| s.id == "report_manufacturability")
    {
        let omitted: Vec<_> = summary
            .depends_on
            .iter()
            .filter(|id| skipped.contains(**id))
            .collect();
        summary.cache_key = storage::key((&summary.cache_key, omitted))?;
    }
    Ok(graph)
}

fn tools(
    design: &Design,
    base: &Path,
    verify: VerifyMode,
    bounds: &ResourceLimits,
) -> Result<BTreeMap<&'static str, Tool>> {
    let choices = design.tools.clone().unwrap_or_default();
    let current = env::current_exe()?;
    let cwd = env::current_dir()?;
    let root = base
        .ancestors()
        .chain(cwd.ancestors())
        .chain(current.ancestors())
        .chain(
            engine::build_directory()
                .into_iter()
                .flat_map(Path::ancestors),
        )
        .find(|path| path.join(".work/target").is_dir() && path.join("apps/Cargo.toml").is_file());
    let has_rustems = choices.rustems.is_some()
        || root.is_some_and(|r| {
            r.join(".work/target/RustEMS/release/rustems").is_file()
                || r.join(".work/target/RustEMS/debug/rustems").is_file()
        });
    let choices = [
        ("rustsys", "RustSys", choices.rustsys),
        ("rustroad", "RustROAD", choices.rustroad),
        ("ruststa", "RustSTA", choices.ruststa),
        ("rustrcx", "RustRCX", choices.rustrcx),
        ("rustlayout", "RustLayout", choices.rustlayout),
        ("rustdrc", "RustDRC", choices.rustdrc),
        ("rustlvs", "RustLVS", choices.rustlvs),
        ("rusteda", "RustEDA", choices.rusteda),
    ]
    .into_iter()
    .chain(has_rustems.then_some(("rustems", "RustEMS", choices.rustems)))
    .chain(
        design
            .infer_sram
            .then_some(("rustsram", "RustSRAM", choices.rustsram)),
    )
    .chain(
        design
            .simulation
            .is_some()
            .then_some(("rustsim", "RustSim", choices.rustsim)),
    )
    .chain((verify == VerifyMode::Referee).then_some(("referee", "", choices.referee)));
    let resolved: Vec<(&'static str, PathBuf)> = choices
        .map(|(name, module, choice)| -> Result<_> {
            let path = if let Some(path) = choice {
                engine::resolve_tool(&base.join(path))?
            } else if name == "rusteda" && current.file_name().is_some_and(|n| n == "rusteda") {
                engine::resolve_tool(&current)?
            } else if name == "referee" {
                engine::resolve_tool(Path::new("rusteda-referee")).map_err(|_| {
                    Error::new(
                        "REFEREE_UNAVAILABLE",
                        "set tools.referee or install rusteda-referee for independent verification",
                    )
                })?
            } else {
                let local = root.map(|root| {
                    let release = root
                        .join(".work/target")
                        .join(module)
                        .join("release")
                        .join(name);
                    if release.is_file() {
                        release
                    } else {
                        root.join(".work/target")
                            .join(module)
                            .join("debug")
                            .join(name)
                    }
                });
                let local = || {
                    engine::resolve_tool(
                        local
                            .as_deref()
                            .filter(|p| p.is_file())
                            .unwrap_or_else(|| Path::new(name)),
                    )
                    .map_err(|err| {
                        let hint = if module.is_empty() {
                            String::new()
                        } else {
                            format!(
                                " (build with `./dev build {module} --release` or set tools.{name} in design.json)"
                            )
                        };
                        Error::new(err.code, format!("{}{}", err.message, hint))
                    })
                };
                if matches!(name, "rustsram" | "rustsim") {
                    let sibling = current.with_file_name(name);
                    engine::resolve_tool(&sibling)
                        .or_else(|_| engine::resolve_tool(Path::new(name)))
                        .or_else(|_| local())?
                } else {
                    local()?
                }
            };
            Ok((name, path))
        })
        .collect::<Result<_>>()?;
    std::thread::scope(|scope| -> Result<BTreeMap<&'static str, Tool>> {
        let mut handles = Vec::with_capacity(resolved.len());
        for (name, path) in resolved {
            handles.push(scope.spawn(move || -> Result<(&'static str, Tool)> {
                let (identity, stamp) = FileStamp::pin(&path, bounds)?;
                native_process::require_native(&path)?;
                stamp.verify(&path)?;
                Ok((
                    name,
                    Tool {
                        path,
                        identity,
                        stamp,
                    },
                ))
            }));
        }
        let mut tools = BTreeMap::new();
        for handle in handles {
            let (name, tool) = handle
                .join()
                .map_err(|_| Error::new("DESIGN_TOOL", "tool pinning worker panicked"))??;
            tools.insert(name, tool);
        }
        Ok(tools)
    })
}

/// Pin statically named include files as well as root synthesis inputs. Match
/// quoted directives outside comments so an include edit invalidates synthesis.
fn rtl_inputs(roots: &[PathBuf], limits: &ResourceLimits) -> Result<BTreeSet<PathBuf>> {
    let mut pending: VecDeque<_> = roots.iter().cloned().collect();
    let mut inputs = BTreeSet::new();
    let mut bytes = 0;
    while let Some(file) = pending.pop_front() {
        if !inputs.insert(file.clone()) {
            continue;
        }
        if inputs.len() > 1024 {
            return Err(Error::new(
                "DESIGN_BUDGET",
                "RTL include file count exceeds 1024",
            ));
        }
        let format = file
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        if matches!(format, "aag" | "aig" | "blif") {
            continue;
        }
        let text = read_text(&file, limits)?;
        bytes = storage::append_bytes(bytes, text.len() as u64, limits)?;
        let parent = file
            .parent()
            .ok_or_else(|| Error::new("DESIGN_RTL_INCLUDE", "RTL include has no parent"))?;
        for include in checks::rtl_includes(&text, limits)? {
            if pending.len() >= 1024 {
                return Err(Error::new(
                    "DESIGN_BUDGET",
                    "RTL include queue exceeds 1024",
                ));
            }
            pending.push_back(design::resolve(parent, Path::new(include))?);
        }
    }
    Ok(inputs)
}

fn select(steps: &mut [Step], options: &Options) -> Result<()> {
    let index = |id: &str| {
        let id = id.replace('-', "_");
        steps
            .iter()
            .position(|step| step.id == id)
            .ok_or_else(|| Error::new("DESIGN_STEP", format!("unknown or disabled step {id}")))
    };
    let from = options.from.as_deref().map(index).transpose()?.unwrap_or(0);
    let to = options
        .to
        .as_deref()
        .map(index)
        .transpose()?
        .unwrap_or(steps.len().saturating_sub(1));
    let only: BTreeSet<_> = options
        .only
        .iter()
        .map(|s| index(s))
        .collect::<Result<_>>()?;
    let skip: BTreeSet<_> = options
        .skip
        .iter()
        .map(|s| index(s))
        .collect::<Result<_>>()?;
    for (i, step) in steps.iter_mut().enumerate() {
        step.selected = (from..=to).contains(&i)
            && (only.is_empty() || only.contains(&i))
            && !skip.contains(&i);
    }
    if !steps.iter().any(|step| step.selected) {
        return Err(Error::new("DESIGN_STEP", "the step selection is empty"));
    }
    Ok(())
}
