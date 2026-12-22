// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

pub use crate::design_flow::abstracts::run_abstract;
pub use crate::design_flow::sync::run_sync;

use crate::{
    checks::{self, CellSource},
    design::{Pdk, REPORT_SCHEMA, ResourceLimits, VerifyMode},
    design_flow,
    error::{Error, Result},
    exec, flow, schema_cli,
};
use clap::{ArgAction, Parser, Subcommand, ValueEnum};
use rusteda_compute::device::{DEVICE_ENV_VAR, DeviceChoice};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum DeviceArg {
    /// Use the CPU.
    Cpu,
    /// Require GPU acceleration (Apple Metal or NVIDIA CUDA).
    Gpu,
    /// Task- and hardware-aware CPU/GPU selection across each engine stage.
    Auto,
    /// Require Apple Silicon Metal GPU execution.
    Metal,
    /// Require NVIDIA CUDA GPU execution.
    Cuda,
}

impl From<DeviceArg> for DeviceChoice {
    fn from(value: DeviceArg) -> Self {
        match value {
            DeviceArg::Cpu => Self::Cpu,
            DeviceArg::Gpu => Self::Gpu,
            DeviceArg::Auto => Self::Auto,
            DeviceArg::Metal => Self::Metal,
            DeviceArg::Cuda => Self::Cuda,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum OutputFormat {
    Json,
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ProgressArg {
    Auto,
    Always,
    Never,
    Live,
    Log,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ColorArg {
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum PdkArg {
    #[value(name = "ihp-sg13g2", alias = "ihp", alias = "sg13g2")]
    IhpSg13g2,
    #[value(name = "sky130A", alias = "sky130a", alias = "sky130")]
    Sky130A,
    #[value(
        name = "gf180mcuD",
        alias = "gf180mcud",
        alias = "gf180mcu-d",
        alias = "gf180"
    )]
    Gf180mcuD,
}

impl From<PdkArg> for Pdk {
    fn from(value: PdkArg) -> Self {
        match value {
            PdkArg::IhpSg13g2 => Self::Ihp,
            PdkArg::Sky130A => Self::Sky130,
            PdkArg::Gf180mcuD => Self::Gf180,
        }
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "rusteda flow",
    version,
    about = "Daemonless RTL-to-GDS ASIC flows across the full RustEDA suite",
    after_help = schema_cli::DESIGN_EXAMPLE_HELP
)]
struct Cli {
    /// Workspace or flow output directory.
    #[arg(long, short = 'w', global = true)]
    workspace: Option<PathBuf>,
    /// Compute accelerator propagated to child engines (`auto` default, `cpu`, `gpu`, `metal`, `cuda`).
    #[arg(long, global = true, value_enum, env = DEVICE_ENV_VAR)]
    device: Option<DeviceArg>,
    /// CPU worker thread count for flow stages.
    #[arg(long, global = true)]
    threads: Option<usize>,
    /// Output format (`json` default for machine receipts, `text` for human summary tables).
    #[arg(long, global = true, value_enum, default_value_t = OutputFormat::Json)]
    format: OutputFormat,
    /// Progress output mode (`auto`, `always`, `never`, `live`, `log`, `off`).
    #[arg(long, global = true, value_enum, default_value_t = ProgressArg::Auto)]
    progress: ProgressArg,
    /// Color policy (`auto`, `always`, `never`).
    #[arg(long, global = true, value_enum, default_value_t = ColorArg::Auto)]
    color: ColorArg,
    /// Suppress non-essential stderr notes.
    #[arg(short = 'q', long, global = true)]
    quiet: bool,
    /// Emit verbose diagnostics to stderr.
    #[arg(short = 'v', long, global = true)]
    verbose: bool,
    #[command(subcommand)]
    command: Action,
}

#[derive(Debug, clap::Args)]
struct ExecArguments {
    /// The step-graph manifest to execute (`rusteda.ihp-flow.v1` or `rusteda.native-flow.v1`).
    #[arg(long)]
    manifest: PathBuf,
    /// Base directory of relative pinned inputs [default: the manifest's directory].
    #[arg(long)]
    project: Option<PathBuf>,
    /// New or empty directory for the run (`--workspace` is accepted as well).
    #[arg(long)]
    output: Option<PathBuf>,
    /// Must be `empty`: a run never continues another one.
    #[arg(long, required_unless_present = "dry_run")]
    base_rev: Option<String>,
    /// The PDK the manifest must be for: a family (`ihp`, `sky130`, `gf180`) or the manifest's
    /// own `pdk` name [default: the manifest's PDK].
    #[arg(long, value_parser = pdk_argument)]
    pdk: Option<String>,
    /// When given, must be the pinned `rustroad` tool.
    #[arg(long)]
    rustroad: Option<PathBuf>,
    /// When given, must be the pinned `gnu_time` tool.
    #[arg(long)]
    gnu_time: Option<PathBuf>,
    /// Run the serial prefix that ends with this step.
    #[arg(long)]
    stop_after: Option<String>,
    /// Worker identity (64 hex digits) [default: RUSTEDA_WORKER_ID].
    #[arg(long)]
    worker_id: Option<String>,
    /// Ownership directory the run creates [default: RUSTEDA_OWNERSHIP].
    #[arg(long)]
    ownership: Option<PathBuf>,
    /// Write progress events as JSON lines to a new file, or to standard output with `-`.
    #[arg(long)]
    events: Option<PathBuf>,
    /// Validate and print the resolved step graph; create and run nothing.
    #[arg(long)]
    dry_run: bool,
}

#[derive(Debug, clap::Args)]
struct RunArguments {
    /// Strict rusteda.design.v1 input for the native RTL-to-GDS flow.
    #[arg(long, conflicts_with = "base_rev")]
    config: Option<PathBuf>,
    /// Expected HEAD revision for the revisioned workspace flow.
    #[arg(long, required_unless_present = "config")]
    base_rev: Option<String>,
    /// Stop the revisioned workspace flow after this step ID.
    #[arg(long, requires = "base_rev")]
    until: Option<String>,
    /// Re-run previously failed steps in a revisioned workspace flow.
    #[arg(long, requires = "base_rev")]
    retry_failed: bool,
    /// Directory for design artifacts and reusable step receipts.
    #[arg(long, requires = "config")]
    output: Option<PathBuf>,
    /// Start execution from this design flow step ID (reusing cached upstream receipts).
    #[arg(long, requires = "config")]
    from: Option<String>,
    /// Stop execution after this design flow step ID.
    #[arg(long, requires = "config")]
    to: Option<String>,
    /// Skip one or more design flow step IDs (repeatable).
    #[arg(long, requires = "config")]
    skip: Vec<String>,
    /// Run only these design flow step IDs (repeatable).
    #[arg(long, requires = "config")]
    only: Vec<String>,
    /// Verification mode (`native` uses RustEDA engines; `referee` compares against external tools).
    #[arg(long, value_enum, requires = "config")]
    verify: Option<VerifyMode>,
    /// Infer synchronous SRAMs and compile their physical macro views.
    #[arg(long, requires = "config")]
    infer_sram: bool,
    /// Enable RTL lint stage (`rustsys lint`) even if omitted from design.json.
    #[arg(long, requires = "config")]
    lint: bool,
    /// Enable formal RTL-vs-gate equivalence check (`rustsys lec`) even if omitted from design.json.
    #[arg(long, requires = "config")]
    lec: bool,
    /// Permit explicitly stamped preview streamout for unresolved virtual macros.
    #[arg(long, requires = "config")]
    provisional: bool,
    /// Print the design graph and resolved commands without creating the output directory.
    #[arg(long, requires = "config")]
    dry_run: bool,
}

#[derive(Debug, Subcommand)]
enum NativeCheck {
    /// Detect floating inputs, undriven nets, disconnected outputs, and multiple drivers.
    CheckDisconnectedPins {
        #[arg(long, visible_alias = "input")]
        netlist: PathBuf,
        #[arg(long, visible_alias = "cell-lef")]
        lef: Vec<PathBuf>,
        #[arg(long, visible_alias = "lib")]
        liberty: Vec<PathBuf>,
        #[arg(long, default_value_t = 0)]
        max_disconnected_pins: usize,
    },
    /// Measure pin HPWL, routed centerlines, and vias.
    ReportWirelength {
        #[arg(long, visible_alias = "input")]
        def: PathBuf,
        #[arg(long, visible_alias = "cell-lef")]
        lef: Vec<PathBuf>,
        #[arg(long)]
        max_wirelength_um: Option<f64>,
    },
    /// Count instances by master and classify their cell area.
    ReportCellFrequency {
        #[arg(long, required_unless_present = "netlist", conflicts_with = "netlist")]
        def: Option<PathBuf>,
        #[arg(long)]
        netlist: Option<PathBuf>,
        #[arg(long, visible_alias = "cell-lef")]
        lef: Vec<PathBuf>,
        #[arg(long, visible_alias = "lib")]
        liberty: Vec<PathBuf>,
    },
    /// Find continuous assign statements in a structural Verilog file.
    CheckNetlistAssigns {
        #[arg(long, visible_alias = "input")]
        netlist: PathBuf,
        #[arg(long)]
        allow_const: bool,
    },
    /// Verify a native IR drop or PDN connectivity report.
    CheckPowerGrid {
        #[arg(long, visible_alias = "input")]
        report: PathBuf,
    },
    /// Aggregate design flow evidence into JSON and Markdown.
    ReportManufacturability {
        #[arg(long, visible_alias = "input")]
        receipts: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long, value_enum, default_value = "native")]
        verify: VerifyMode,
    },
}

/// `--pdk`: a PDK name of `[A-Za-z0-9_.-]{1,64}`.
fn pdk_argument(text: &str) -> std::result::Result<String, String> {
    if exec::manifest::pdk_name(text) {
        Ok(text.to_owned())
    } else {
        Err("a PDK name of 1 to 64 letters, digits, '_', '.' or '-'".into())
    }
}

#[derive(Debug, Subcommand)]
enum Action {
    /// Print the `rusteda.design.v1` JSON schema, supported PDKs, and a working example.
    Schema,
    /// Generate a validated starter `rusteda.design.v1` JSON config file.
    InitConfig {
        /// Design name identifier (e.g. `rv32_core`).
        #[arg(long, visible_alias = "design")]
        name: String,
        /// Top RTL module name (defaults to `--name`).
        #[arg(long)]
        top: Option<String>,
        /// Target PDK (`ihp-sg13g2`, `sky130A`, `gf180mcuD`).
        #[arg(long, value_enum, ignore_case = true, default_value_t = PdkArg::IhpSg13g2)]
        pdk: PdkArg,
        /// Optional path to PDK installation root (defaults to `$PDK_ROOT` or `~/pdks`).
        #[arg(long)]
        pdk_root: Option<PathBuf>,
        /// RTL Verilog/SystemVerilog source file(s) (repeatable).
        #[arg(long, required = true, num_args = 1.., action = ArgAction::Append)]
        rtl: Vec<PathBuf>,
        /// Primary clock port name.
        #[arg(long, visible_alias = "clock", default_value = "clk")]
        clock_port: String,
        /// Target clock period in nanoseconds.
        #[arg(long, visible_alias = "period-ns", default_value_t = 10.0)]
        clock_period_ns: f64,
        /// Optional primary reset port name (must be a scalar top-level input; omit if none).
        #[arg(long)]
        reset_port: Option<String>,
        /// Optional core utilization fraction (0..1) or percent (1..100).
        #[arg(long)]
        utilization: Option<f64>,
        /// Enable RustROAD timing repair (gate sizing and buffering) in this config.
        #[arg(long)]
        resize: bool,
        /// Enable RTL lint stage in the generated config.
        #[arg(long)]
        lint: bool,
        /// Enable formal LEC stage in the generated config.
        #[arg(long)]
        lec: bool,
        /// Enable SRAM inference and RustSRAM compilation in the generated config.
        #[arg(long)]
        infer_sram: bool,
        /// Enable headless GDSII PNG rendering via RustLayout in the generated config.
        #[arg(long)]
        layout_render: bool,
        /// Output config file path (omit to print to stdout; relative RTL paths are rebased automatically).
        #[arg(long, visible_alias = "output")]
        out: Option<PathBuf>,
    },
    /// List all RTL-to-GDS pipeline stages, backing engines, and activation flags.
    Steps,
    /// Capture configuration/inputs and create rev0; existing HEAD is never reset.
    Init {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        base_rev: String,
    },
    /// Show the bounded sequence and unsupported capabilities.
    #[command(after_help = schema_cli::DESIGN_EXAMPLE_HELP)]
    Plan {
        #[arg(long, conflicts_with = "config")]
        rev: Option<String>,
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long, requires = "config")]
        output: Option<PathBuf>,
        #[arg(long, value_enum, requires = "config")]
        verify: Option<VerifyMode>,
        /// Infer synchronous SRAMs and compile their physical macro views.
        #[arg(long, requires = "config")]
        infer_sram: bool,
        /// Enable RTL lint stage.
        #[arg(long, requires = "config")]
        lint: bool,
        /// Enable formal LEC stage.
        #[arg(long, requires = "config")]
        lec: bool,
    },
    /// Compile the native RTL-to-GDS graph for a rusteda.design.v1 input.
    DesignPlan {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long)]
        infer_sram: bool,
    },
    /// Inspect configured executable paths and input identity, without executing tools.
    Doctor {
        #[arg(long, default_value = "HEAD")]
        rev: String,
    },
    /// Run pending steps with immutable checkpoints; completed steps are validated and reused.
    #[command(after_help = schema_cli::DESIGN_EXAMPLE_HELP)]
    Run(Box<RunArguments>),
    /// Run one native design check.
    Check {
        #[command(subcommand)]
        kind: NativeCheck,
    },
    /// Claim an external task and release the workspace lock while it executes.
    Prepare {
        #[arg(long)]
        base_rev: String,
        #[arg(long)]
        retry_failed: bool,
    },
    /// Inspect the active revision-bound worker request.
    Worker {
        #[arg(long, default_value = "HEAD")]
        rev: String,
    },
    /// Verify a worker receipt and commit its completed or failed result.
    Finish {
        #[arg(long)]
        base_rev: String,
        #[arg(long)]
        receipt: PathBuf,
    },
    /// Query results, scope, diagnostics and evidence locations (workspace or `--output` flow directory).
    Report {
        #[arg(long, default_value = "HEAD")]
        rev: String,
        /// Design flow output directory (alternative to `-w`/`--workspace`).
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Alias for report.
    Status {
        #[arg(long, default_value = "HEAD")]
        rev: String,
        /// Design flow output directory (alternative to `-w`/`--workspace`).
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Execute a hash-pinned step-graph manifest as a foreground worker (or plan it).
    /// A repeated option takes its last value, so a wrapper can append overrides.
    #[command(args_override_self = true)]
    Exec(Box<ExecArguments>),
    /// State of an executor output directory, running or finished.
    ExecStatus {
        /// The run's output directory (`--workspace` is accepted as well).
        #[arg(long)]
        output: Option<PathBuf>,
        /// Manifest of the run, to list its pending steps.
        #[arg(long)]
        manifest: Option<PathBuf>,
    },
    /// Unified Layout+EM co-simulation extraction (`rusteda.rf-partition.v1`).
    RfExtract {
        /// Schematic `.rschem` file.
        #[arg(long)]
        schematic: PathBuf,
        /// Layout `.rlayout` file.
        #[arg(long)]
        layout: PathBuf,
        /// Partition contract JSON (`rusteda.rf-partition.v1`).
        #[arg(long)]
        partition: PathBuf,
        /// Output directory for active PEX, stitched netlists, and `partition_receipt.json`.
        #[arg(long)]
        output: PathBuf,
        /// Optional content-addressed EM cache directory.
        #[arg(long)]
        cache_dir: Option<PathBuf>,
        /// Layout database units per micron [default: 1000].
        #[arg(long, default_value_t = 1000)]
        dbu_per_micron: i64,
        /// Include drawn dummy metal fill instead of enforcing `noMetFiller` exclusions.
        #[arg(long)]
        include_dummy_fill: bool,
        /// Skip the `rustschem lvs` EM blackbox check.
        #[arg(long)]
        skip_lvs: bool,
        /// Validate partition and resolved tools without running extractions.
        #[arg(long)]
        dry_run: bool,
    },
    /// Bounded projected L-BFGS + augmented-Lagrangian RFIC co-optimizer (`rusteda.rf-opt.v1`).
    RfOpt {
        /// Optimization specification JSON (`rusteda.rf-opt.v1`).
        #[arg(long)]
        spec: PathBuf,
        /// Output directory for `rf_opt_receipt.json` and reviewable edit batches.
        #[arg(long)]
        output: PathBuf,
        /// Validate specification without running the oracle.
        #[arg(long)]
        dry_run: bool,
    },
}

/// The document a command prints and, when it is not implied by `ok`, its exit code.
struct Reply {
    value: Value,
    code: Option<u8>,
    /// Progress events were written to standard output before the document.
    stream: bool,
}

impl From<Value> for Reply {
    fn from(value: Value) -> Self {
        Self {
            value,
            code: None,
            stream: false,
        }
    }
}

fn failure(error: &Error) -> Value {
    json!({"schema":"rustlane.v1","ok":false,"error":{"code":error.code,"message":error.message}})
}

fn design_reply(result: Result<Value>) -> Reply {
    Reply::from(result.unwrap_or_else(|error| {
        json!({"schema":REPORT_SCHEMA,"ok":false,"python_subprocesses":0,
            "error":{"code":error.code,"message":error.message}})
    }))
}

fn check(kind: NativeCheck) -> Result<Value> {
    fn paths(paths: &[PathBuf]) -> Vec<&Path> {
        paths.iter().map(PathBuf::as_path).collect()
    }
    let bounds = ResourceLimits::default();
    let report = match kind {
        NativeCheck::CheckDisconnectedPins {
            netlist,
            lef,
            liberty,
            max_disconnected_pins,
        } => checks::disconnected_pins(
            &netlist,
            &paths(&lef),
            &paths(&liberty),
            max_disconnected_pins,
            &bounds,
        ),
        NativeCheck::ReportWirelength {
            def,
            lef,
            max_wirelength_um,
        } => checks::wirelength(&def, &paths(&lef), max_wirelength_um, &bounds),
        NativeCheck::ReportCellFrequency {
            def,
            netlist,
            lef,
            liberty,
        } => {
            let source = def
                .as_deref()
                .map(CellSource::Def)
                .or_else(|| netlist.as_deref().map(CellSource::Netlist))
                .ok_or_else(|| Error::new("CHECK_INPUT", "pass --def or --netlist"))?;
            checks::cell_frequency(source, &paths(&lef), &paths(&liberty), &bounds)
        }
        NativeCheck::CheckNetlistAssigns {
            netlist,
            allow_const,
        } => checks::netlist_assigns(&netlist, allow_const, &bounds),
        NativeCheck::CheckPowerGrid { report } => checks::power_grid(&report, &bounds),
        NativeCheck::ReportManufacturability {
            receipts,
            output,
            verify,
        } => design_flow::report_manufacturability(&receipts, output.as_deref(), verify),
    }?;
    Ok(serde_json::to_value(report)?)
}

fn run_design(
    arguments: RunArguments,
    workspace: Option<PathBuf>,
    threads: Option<usize>,
    device: Option<DeviceChoice>,
    quiet: bool,
) -> Reply {
    let result = (|| {
        let config = arguments
            .config
            .ok_or_else(|| Error::new("DESIGN_CONFIG", "pass --config <file>"))?;
        let output = arguments.output.or(workspace);
        if output.is_none() && !arguments.dry_run {
            return Err(Error::new(
                "OUTPUT_REQUIRED",
                "pass --output <dir> or -w <dir>",
            ));
        }
        let options = design_flow::Options {
            output,
            from: arguments.from,
            to: arguments.to,
            skip: arguments.skip,
            only: arguments.only,
            verify: arguments.verify,
            threads,
            device,
            provisional: arguments.provisional,
            infer_sram: arguments.infer_sram,
            lint: arguments.lint,
            lec: arguments.lec,
        };
        let reply = if arguments.dry_run {
            design_flow::plan(&config, &options)
        } else {
            design_flow::run(&config, &options)
        };
        if !quiet && !arguments.dry_run && reply.is_ok() {
            schema_cli::emit_disabled_stages_note(&config, arguments.lint, arguments.lec);
        }
        reply
    })();
    design_reply(result)
}

/// `exec`: 0 completed, 1 a started run failed, 2 refused before any step ran,
/// 4 the output directory is not empty, 130 cancelled by a signal.
fn exec(options: &exec::Options, dry_run: bool) -> Reply {
    let refused = |error: Error| Reply {
        value: failure(&error),
        code: Some(if error.code == "REVISION_CONFLICT" {
            4
        } else {
            2
        }),
        stream: false,
    };
    if dry_run {
        return exec::plan(options).map_or_else(refused, Reply::from);
    }
    if let Err(error) = exec::handle_termination_signals() {
        return refused(error);
    }
    match exec::execute(options) {
        Ok(outcome) => Reply {
            value: outcome.value,
            code: Some(outcome.exit_code),
            stream: outcome.events_on_stdout,
        },
        Err(error) => refused(error),
    }
}

fn execute(cli: Cli) -> Result<Reply> {
    let device = cli.device.map(DeviceChoice::from);
    let threads = cli.threads;
    let quiet = cli.quiet;
    let _ = (cli.progress, cli.color, cli.verbose);
    let directory = |output: Option<PathBuf>, workspace: Option<PathBuf>| {
        output
            .or(workspace)
            .ok_or_else(|| Error::new("OUTPUT_REQUIRED", "pass --output <dir>"))
    };
    let (root, command) = match cli.command {
        Action::Schema => return Ok(Reply::from(schema_cli::schema_document())),
        Action::Steps => return Ok(Reply::from(schema_cli::steps_document())),
        Action::InitConfig {
            name,
            top,
            pdk,
            pdk_root,
            rtl,
            clock_port,
            clock_period_ns,
            reset_port,
            utilization,
            resize,
            lint,
            lec,
            infer_sram,
            layout_render,
            out,
        } => {
            return Ok(design_reply(schema_cli::init_config(
                schema_cli::InitConfigArgs {
                    name,
                    top,
                    pdk: pdk.into(),
                    pdk_root,
                    rtl,
                    clock_port,
                    clock_period_ns,
                    reset_port,
                    utilization,
                    resize,
                    lint,
                    lec,
                    infer_sram,
                    layout_render,
                    device: device.map(|d| d.name().to_owned()),
                    out,
                },
            )));
        }
        Action::Plan {
            config: Some(config),
            output,
            verify,
            infer_sram,
            lint,
            lec,
            ..
        } => {
            return Ok(design_reply(design_flow::plan(
                &config,
                &design_flow::Options {
                    output: output.or(cli.workspace),
                    verify,
                    threads,
                    device,
                    infer_sram,
                    lint,
                    lec,
                    ..Default::default()
                },
            )));
        }
        Action::DesignPlan {
            config,
            output,
            infer_sram,
        } => {
            return Ok(design_reply(design_flow::plan(
                &config,
                &design_flow::Options {
                    output: output.or(cli.workspace),
                    threads,
                    device,
                    infer_sram,
                    ..Default::default()
                },
            )));
        }
        Action::Run(arguments) if arguments.config.is_some() => {
            return Ok(run_design(
                *arguments,
                cli.workspace,
                threads,
                device,
                quiet,
            ));
        }
        Action::Check { kind } => return Ok(design_reply(check(kind))),
        Action::Exec(arguments) => {
            let ExecArguments {
                manifest,
                project,
                output,
                base_rev,
                pdk,
                rustroad,
                gnu_time,
                stop_after,
                worker_id,
                ownership,
                events,
                dry_run,
            } = *arguments;
            let options = exec::Options {
                project: project.unwrap_or_else(|| {
                    manifest
                        .parent()
                        .filter(|parent| !parent.as_os_str().is_empty())
                        .unwrap_or(std::path::Path::new("."))
                        .to_path_buf()
                }),
                manifest,
                output: directory(output, cli.workspace)?,
                base_rev: base_rev.unwrap_or_else(|| "empty".into()),
                pdk,
                rustroad,
                gnu_time,
                stop_after,
                worker_id,
                ownership,
                events,
            };
            return Ok(exec(&options, dry_run));
        }
        Action::ExecStatus { output, manifest } => {
            return exec::status(&directory(output, cli.workspace)?, manifest.as_deref())
                .map(Reply::from);
        }
        Action::RfExtract {
            schematic,
            layout,
            partition,
            output,
            cache_dir,
            dbu_per_micron,
            include_dummy_fill,
            skip_lvs,
            dry_run,
        } => {
            let opts = crate::rf_extract::RfExtractOptions {
                schematic,
                layout,
                partition,
                output,
                cache_dir,
                dbu_per_micron,
                include_dummy_fill,
                skip_lvs,
                device: device.map(|d| d.name().to_owned()),
                threads,
                dry_run,
                tools: crate::rf_extract::RfToolOverrides::default(),
            };
            return crate::rf_extract::run_rf_extract(&opts).map(Reply::from);
        }
        Action::RfOpt {
            spec,
            output,
            dry_run,
        } => {
            let opts = crate::rf_opt::RfOptOptions {
                spec,
                output,
                dry_run,
            };
            return crate::rf_opt::run_rf_opt(&opts).map(Reply::from);
        }
        Action::Report { rev, output } | Action::Status { rev, output } => {
            let target = output.or(cli.workspace).ok_or_else(|| {
                Error::new(
                    "WORKSPACE_REQUIRED",
                    "pass --output <flow-dir> or -w/--workspace <dir>",
                )
            })?;
            let flow_receipt = target.join("flow-receipt.json");
            if flow_receipt.is_file() {
                let bytes = std::fs::read(&flow_receipt)?;
                let value: Value = serde_json::from_slice(&bytes)?;
                return Ok(Reply {
                    value,
                    code: Some(0),
                    stream: false,
                });
            }
            return flow::report(&target, &rev).map(|value| Reply {
                value,
                code: Some(0),
                stream: false,
            });
        }
        command => (
            cli.workspace
                .ok_or_else(|| Error::new("WORKSPACE_REQUIRED", "pass --workspace <dir>"))?,
            command,
        ),
    };
    match command {
        Action::Init { config, base_rev } => flow::init(&root, &config, &base_rev),
        Action::Plan { rev, .. } => flow::plan(&root, rev.as_deref().unwrap_or("HEAD")),
        Action::Doctor { rev } => flow::doctor(&root, &rev),
        Action::Run(arguments) => flow::run(
            &root,
            arguments
                .base_rev
                .as_deref()
                .ok_or_else(|| Error::new("BASE_REV_REQUIRED", "pass --base-rev <rev>"))?,
            arguments.until.as_deref(),
            arguments.retry_failed,
        ),
        Action::Prepare {
            base_rev,
            retry_failed,
        } => crate::worker::prepare(&root, &base_rev, retry_failed),
        Action::Worker { rev } => crate::worker::request(&root, &rev),
        Action::Finish { base_rev, receipt } => crate::worker::finish(&root, &base_rev, &receipt),
        Action::Report { .. }
        | Action::Status { .. }
        | Action::Schema
        | Action::InitConfig { .. }
        | Action::Steps
        | Action::DesignPlan { .. }
        | Action::Check { .. }
        | Action::Exec(_)
        | Action::ExecStatus { .. }
        | Action::RfExtract { .. }
        | Action::RfOpt { .. } => Err(Error::new(
            "INTERNAL",
            "executor commands are handled above",
        )),
    }
    .map(Reply::from)
}

/// Execute the internal flow command under the unified RustEDA entrypoint.
pub fn run(args: Vec<std::ffi::OsString>) -> ExitCode {
    let cli = Cli::parse_from(args);
    let format = cli.format;
    let is_init_stdout = matches!(cli.command, Action::InitConfig { out: None, .. });
    let result = execute(cli);
    let (mut value, code) = match result {
        Ok(reply) => {
            let code = reply.code.unwrap_or(
                if is_init_stdout || reply.value.get("ok").and_then(Value::as_bool) == Some(true) {
                    0
                } else {
                    1
                },
            );
            let mut value = reply.value;
            if reply.stream {
                // The last line of an event stream is the result, marked as such.
                value["event"] = json!("result");
            }
            (value, code)
        }
        Err(error) => (
            failure(&error),
            if error.code == "REVISION_CONFLICT" {
                4
            } else {
                1
            },
        ),
    };
    if !is_init_stdout && let Some(object) = value.as_object_mut() {
        object
            .entry("schema")
            .or_insert_with(|| json!("rustlane.v1"));
    }
    let mut stdout = std::io::stdout().lock();
    if matches!(format, OutputFormat::Text) && !is_init_stdout {
        let text = schema_cli::format_text(&value);
        if stdout.write_all(text.as_bytes()).is_err() {
            return ExitCode::FAILURE;
        }
    } else if is_init_stdout {
        if serde_json::to_writer_pretty(&mut stdout, &value).is_err() || writeln!(stdout).is_err() {
            return ExitCode::FAILURE;
        }
    } else if serde_json::to_writer(&mut stdout, &value).is_err() || writeln!(stdout).is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::from(
        if value["error"]["code"] == "RSCHEM_VIRTUAL_MACRO_UNRESOLVED" {
            2
        } else {
            code
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FLOWEXEC-REQ-0032: the argument list `prepare` publishes for the native executor is a valid
    /// `exec` command line, and a wrapper's appended override wins.
    #[test]
    fn the_published_native_request_parses_as_an_exec_command() {
        let line = [
            "rusteda flow",
            "exec",
            "--project",
            "/p",
            "--manifest",
            "/p/m.json",
            "--pdk",
            "ihp",
            "--output",
            "/w/steps/rtl2gds/attempt1/output",
            "--rustroad",
            "/t/rustroad",
            "--gnu-time",
            "/t/time",
            "--base-rev",
            "empty",
            "--stop-after",
            "a",
            "--stop-after",
            "b",
        ];
        let cli = Cli::try_parse_from(line).unwrap();
        let Action::Exec(arguments) = cli.command else {
            panic!("not an exec command");
        };
        assert_eq!(arguments.manifest, PathBuf::from("/p/m.json"));
        assert_eq!(arguments.base_rev.as_deref(), Some("empty"));
        assert_eq!(arguments.stop_after.as_deref(), Some("b"));
        assert!(!arguments.dry_run);
        assert_eq!(arguments.pdk.as_deref(), Some("ihp"));
        // FLOWEXEC-REQ-0033: `--pdk` admits the other PDK families and full PDK names.
        for pdk in ["sky130", "gf180", "sky130A", "gf180mcuD", "ihp-sg13g2"] {
            let line = [
                "rusteda flow",
                "exec",
                "--manifest",
                "m",
                "--dry-run",
                "--pdk",
                pdk,
            ];
            assert!(Cli::try_parse_from(line).is_ok(), "{pdk}");
        }
        assert!(
            Cli::try_parse_from(["rusteda flow", "exec", "--manifest", "m", "--pdk", "a/b"])
                .is_err()
        );
        assert!(
            Cli::try_parse_from(["rusteda flow", "exec", "--manifest", "m", "--output", "o"])
                .is_err()
        );
        assert!(
            Cli::try_parse_from(["rusteda flow", "exec", "--manifest", "m", "--dry-run"]).is_ok()
        );
    }

    #[test]
    fn declarative_plan_accepts_verify_and_threads() {
        let cli = Cli::try_parse_from([
            "rusteda flow",
            "plan",
            "--config",
            "design.json",
            "--output",
            "out",
            "--verify",
            "native",
            "--threads",
            "4",
        ])
        .unwrap();
        let Action::Plan {
            config,
            output,
            verify,
            ..
        } = cli.command
        else {
            panic!("not a plan command");
        };
        assert_eq!(config.as_deref(), Some(Path::new("design.json")));
        assert_eq!(output.as_deref(), Some(Path::new("out")));
        assert_eq!(verify, Some(VerifyMode::Native));
        assert_eq!(cli.threads, Some(4));
    }

    #[test]
    fn init_config_resizing_is_explicit_and_preserves_legacy_defaults() {
        let generate = |flags: &[&str]| {
            let args = [
                "rusteda flow",
                "init-config",
                "--name",
                "counter",
                "--rtl",
                "counter.sv",
            ];
            let cli = Cli::try_parse_from(args.into_iter().chain(flags.iter().copied())).unwrap();
            execute(cli).unwrap().value
        };
        let mut original = generate(&[]);
        let mut enabled = generate(&["--resize"]);
        assert_eq!(enabled["resize"], true);
        assert_eq!(original["resize"], false);
        enabled["resize"] = false.into();
        assert_eq!(enabled, original);
        original.as_object_mut().unwrap().remove("resize");
        let legacy: crate::design::Design = serde_json::from_value(original).unwrap();
        assert!(!legacy.resize);
        let checked = generate(&["--resize", "--lec", "--lint"]);
        for field in ["resize", "lec", "lint"] {
            assert_eq!(checked[field], true);
        }
    }

    #[test]
    fn schema_steps_init_config_and_global_device_flags_parse() {
        let cli = Cli::try_parse_from([
            "rusteda flow",
            "--device",
            "auto",
            "--format",
            "text",
            "-w",
            "out",
            "run",
            "--config",
            "design.json",
            "--lint",
            "--lec",
        ])
        .unwrap();
        assert_eq!(cli.device, Some(DeviceArg::Auto));
        assert_eq!(cli.format, OutputFormat::Text);
        assert_eq!(cli.workspace.as_deref(), Some(Path::new("out")));

        let schema = schema_cli::schema_document();
        assert_eq!(schema["ok"], true);
        assert_eq!(schema["config_schema"], "rusteda.design.v1");

        let steps = schema_cli::steps_document();
        assert_eq!(steps["ok"], true);
        assert!(steps["steps"].as_array().unwrap().len() >= 15);

        let cfg = schema_cli::init_config(schema_cli::InitConfigArgs {
            name: "demo_core".into(),
            top: None,
            pdk: Pdk::Ihp,
            pdk_root: Some(PathBuf::from("pdks/ihp-sg13g2")),
            rtl: vec![PathBuf::from("rtl/demo.sv")],
            clock_port: "clk".into(),
            clock_period_ns: 10.0,
            reset_port: Some("rst_n".into()),
            utilization: Some(0.4),
            resize: false,
            lint: true,
            lec: true,
            infer_sram: false,
            layout_render: true,
            device: Some("auto".into()),
            out: None,
        })
        .unwrap();
        let parsed: crate::design::Design = serde_json::from_value(cfg).unwrap();
        parsed.validate_config().unwrap();
        assert_eq!(parsed.device.as_deref(), Some("auto"));
        assert_eq!(
            parsed.pdk_root.as_deref(),
            Some(Path::new("pdks/ihp-sg13g2"))
        );
        assert!(parsed.layout_render);
    }
}
