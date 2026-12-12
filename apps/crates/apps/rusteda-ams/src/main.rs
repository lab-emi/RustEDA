// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

//! CLI entrypoint for `rusteda-ams` (native RustSpice + RustSim mixed-signal co-simulator).

#![deny(unsafe_code)]

use std::collections::BTreeMap;
use std::io::{Write, stderr, stdout};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{ArgAction, Parser, Subcommand, ValueEnum};
use rusteda_ams::{AmsError, AmsRunConfig, RunOverrides, run_cosim};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
enum OutputFormat {
    #[default]
    Text,
    Json,
}

#[derive(Debug, Parser)]
#[command(
    name = "rusteda-ams",
    version,
    about = "Native RustEDA lock-step mixed-signal co-simulator (RustSpice + RustSim)"
)]
struct Cli {
    /// Output format (`text` or `json`).
    #[arg(long, global = true, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,

    /// Worker thread budget (`1` = single-threaded, `0` = all logical cores).
    #[arg(long, global = true)]
    threads: Option<usize>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Execute a `rusteda.ams-run.v1` mixed-signal co-simulation manifest.
    Run {
        /// Path to the `rusteda.ams-run.v1` JSON manifest.
        config: PathBuf,
        /// Directory where `mixed_dataset.json` and `analog.raw` are written.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Override an analog SPICE `.param` value (`KEY=VALUE`, repeatable).
        #[arg(long = "param", action = ArgAction::Append)]
        params: Vec<String>,
        /// Override simulation stop time in femtoseconds.
        #[arg(long)]
        stop_time_fs: Option<u64>,
        /// Override A2D crossing localization tolerance in femtoseconds.
        #[arg(long)]
        crossing_tol_fs: Option<u64>,
        /// Write a digital VCD trace file.
        #[arg(long)]
        vcd: Option<PathBuf>,
        /// Skip writing `analog.raw` (useful for high-speed parameter sweeps).
        #[arg(long)]
        no_raw: bool,
        /// Include elapsed wall-clock milliseconds in the JSON receipt.
        #[arg(long)]
        measure_wall: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let format = cli.format;
    if let Some(t) = cli.threads
        && t > 0
    {
        let _ = rayon::ThreadPoolBuilder::new()
            .num_threads(t)
            .build_global();
    }

    match run_cli(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if format == OutputFormat::Json {
                let payload = serde_json::json!({
                    "schema": "rusteda.v1",
                    "tool": "rusteda-ams",
                    "status": "error",
                    "code": err.code,
                    "message": err.message,
                });
                let mut out = stdout().lock();
                let _ = writeln!(out, "{payload}");
            } else {
                let mut err_out = stderr().lock();
                let _ = writeln!(err_out, "error: {err}");
            }
            ExitCode::from(2)
        }
    }
}

fn run_cli(cli: Cli) -> Result<(), AmsError> {
    match cli.command {
        Command::Run {
            config,
            out,
            params,
            stop_time_fs,
            crossing_tol_fs,
            vcd,
            no_raw,
            measure_wall,
        } => {
            let parsed = AmsRunConfig::load(&config)?;
            let mut param_map = BTreeMap::new();
            for kv in params {
                let (k, v) = kv.split_once('=').ok_or_else(|| {
                    AmsError::invalid_input(format!("invalid --param `{kv}` (expected KEY=VALUE)"))
                })?;
                if k.trim().is_empty() || v.trim().is_empty() {
                    return Err(AmsError::invalid_input(format!(
                        "invalid --param `{kv}` (empty key or value)"
                    )));
                }
                param_map.insert(k.trim().to_string(), v.trim().to_string());
            }
            let config_dir = config
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let overrides = RunOverrides {
                threads: cli.threads,
                params: param_map,
                stop_time_fs,
                crossing_tol_fs,
                vcd_override: vcd,
                write_raw: !no_raw,
                measure_wall,
            };
            let result = run_cosim(&parsed, config_dir, out.as_deref(), &overrides)?;

            let mut w = stdout().lock();
            if cli.format == OutputFormat::Json {
                let payload = serde_json::json!({
                    "schema": "rusteda.v1",
                    "tool": "rusteda-ams",
                    "command": "run",
                    "status": "ok",
                    "name": result.dataset.name,
                    "stop_time_fs": result.dataset.stop_time_fs,
                    "digest_sha256": result.dataset.digest_sha256,
                    "stats": result.dataset.stats,
                    "diagnostics": result.dataset.diagnostics,
                    "bridge_events": result.dataset.bridge_events,
                    "wall_ms": result.dataset.wall_ms,
                });
                let encoded = serde_json::to_string_pretty(&payload)
                    .map_err(|e| AmsError::io(e.to_string()))?;
                writeln!(w, "{encoded}").map_err(|e| AmsError::io(e.to_string()))?;
            } else {
                writeln!(
                    w,
                    "rusteda-ams `{}` ok: steps={}/{}, crossings={}, digital_events={}, digest={}",
                    result.dataset.name,
                    result.dataset.stats.accepted_steps,
                    result.dataset.stats.rejected_steps,
                    result.dataset.stats.crossing_count,
                    result.dataset.stats.digital_events,
                    result.dataset.digest_sha256
                )
                .map_err(|e| AmsError::io(e.to_string()))?;
            }
            Ok(())
        }
    }
}
