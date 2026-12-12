// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Revisioned bi-directional ECO sync coordinator (`.rusteda/sync-lock.json`, `rusteda.sync.v1`).
//!
//! Covers all three mixed-signal re-sync flows without any background daemon:
//! - Case A: `RustSchem -> RustLayout` (`elec_rev` vs `synced_elec_rev`)
//! - Case B: `RustLayout -> RustSchem` (back-annotation + Tier 3 `extracted` view unlock)
//! - Case C: `RustSchem / RustLayout <-> RustROAD` (`interface_rev` vs `body_rev`, proving
//!   0 P&R re-runs on conforming body-only macro updates and 0 edits to `design.json`).
#![deny(unsafe_code)]

use super::{Options, native_process, run as run_design_flow, storage};
use crate::{
    cli::OutputFormat,
    design::{Design, read_bytes},
    engine,
    error::{Error, Result},
    process::ProcessLimits,
};
use clap::{Parser, ValueEnum};
use rusteda_ams_contract::{
    AbstractSync, AbstractTier, LayoutSync, MacroAbstractDoc, PnrSync, RtlSync, SYNC_SCHEMA,
    SchemSync, SyncEdgeStatus, SyncLockDoc, canonical_sha256,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};

const MAX_BYTES: u64 = 16 << 20;
const PNR_STAGES: [&str; 7] = [
    "floorplan",
    "macro_place",
    "place",
    "cts",
    "resize",
    "route",
    "close_antenna",
];
const BODY_STAGES: [&str; 7] = [
    "gds_bundle",
    "export_gds",
    "drc_main",
    "drc_antenna",
    "check_latchup",
    "lvs",
    "report_manufacturability",
];

fn err(msg: impl Into<String>) -> Error {
    Error::new("SYNC_ERROR", msg)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "snake_case")]
enum Target {
    All,
    Layout,
    Schem,
    Road,
}

#[derive(Debug, Parser)]
#[command(
    name = "rusteda sync",
    about = "Inspect, plan and apply hash-based mixed-signal ECO synchronization"
)]
struct Cli {
    /// Optional primary target file (`.rschem` or `design.json`).
    source: Option<PathBuf>,
    /// Sync target domain (`all`, `layout`, `schem`, `road`).
    #[arg(long, value_enum, default_value_t = Target::All)]
    target: Target,
    /// Path to `.rusteda/sync-lock.json` ledger (auto-derived if omitted).
    #[arg(long)]
    ledger: Option<PathBuf>,
    /// Block name in the sync ledger (inferred when omitted).
    #[arg(long)]
    block: Option<String>,
    /// Schematic `.rschem` file for the block.
    #[arg(long)]
    schem: Option<PathBuf>,
    /// RTL source file for the block.
    #[arg(long)]
    rtl: Option<PathBuf>,
    /// Layout `.rlayout` or `.gds` file for the block.
    #[arg(long)]
    layout: Option<PathBuf>,
    /// Macro `abstract.json` path (repeatable).
    #[arg(long = "abstract")]
    abstracts: Vec<PathBuf>,
    /// Top-level `rusteda.design.v1` configuration file for `RustROAD` sync.
    #[arg(long)]
    design: Option<PathBuf>,
    /// Output directory for `rusteda flow` execution during `--target road --apply`.
    #[arg(long, short = 'o')]
    output: Option<PathBuf>,
    /// Permit provisional virtual-macro preview streamout during `--target road --apply`.
    #[arg(long)]
    provisional: bool,
    /// Apply planned synchronization steps and atomically update `.rusteda/sync-lock.json`.
    #[arg(long, conflicts_with = "dry_run")]
    apply: bool,
    /// Compute live revisions, edges and planned actions without writing or running engines.
    #[arg(long)]
    dry_run: bool,
    /// Optional explicit `rustlayout` binary path.
    #[arg(long)]
    rustlayout: Option<PathBuf>,
    /// Optional explicit `rustschem` binary path.
    #[arg(long)]
    rustschem: Option<PathBuf>,
    /// Output format (`json` or `text`).
    #[arg(long, global = true, value_enum, default_value_t = OutputFormat::Json)]
    format: OutputFormat,
}

fn tier_code(tier: AbstractTier) -> u8 {
    match tier {
        AbstractTier::Tier0Virtual => 0,
        AbstractTier::Tier1Contract => 1,
        AbstractTier::Tier2Draft => 2,
        AbstractTier::Tier3Signoff => 3,
    }
}

fn find_tool(explicit: Option<PathBuf>, work_rel: &str, fallback: &str) -> Option<PathBuf> {
    if let Some(path) = explicit {
        return engine::resolve_tool(&path).ok();
    }
    let local = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find_map(|dir| {
            let candidate = dir.join(work_rel);
            candidate.is_file().then_some(candidate)
        });
    engine::resolve_tool(&local.unwrap_or_else(|| PathBuf::from(fallback))).ok()
}

fn inspect_elec_rev(path: &Path, rustschem: Option<PathBuf>) -> Result<String> {
    if let Some(bin) = find_tool(
        rustschem,
        ".work/target/RustSchem/release/rustschem",
        "rustschem",
    ) {
        let temp = std::env::temp_dir().join(format!("rusteda-sync-insp-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp);
        let limits = ProcessLimits {
            timeout_secs: 30,
            memory_mib: 1024,
            max_log_bytes: 1 << 20,
        };
        let args = vec![
            "inspect".into(),
            path.display().to_string(),
            "--format".into(),
            "json".into(),
        ];
        if let Ok(run) = native_process::run(
            &bin,
            &args,
            &std::env::current_dir()?,
            &temp.join("inspect"),
            &limits,
            true,
        ) && run.success()
            && let Ok(bytes) = read_bytes(&run.stdout, 1 << 20)
            && let Ok(val) = serde_json::from_slice::<Value>(&bytes)
            && let Some(rev) = val["payload"]["elec_rev"]
                .as_str()
                .or_else(|| val["elec_rev"].as_str())
                .filter(|s| !s.is_empty())
        {
            let _ = std::fs::remove_dir_all(&temp);
            return Ok(rev.to_owned());
        }
        let _ = std::fs::remove_dir_all(&temp);
    }
    let bytes = read_bytes(path, MAX_BYTES)?;
    if let Ok(val) = serde_json::from_slice::<Value>(&bytes) {
        if let Some(rev) = val["elec_rev"]
            .as_str()
            .or_else(|| val["revs"]["elec_rev"].as_str())
            .filter(|s| !s.is_empty())
        {
            return Ok(rev.to_owned());
        }
        return Ok(canonical_sha256(&val)?);
    }
    Ok(format!("sha256:{}", storage::sha(&bytes)))
}

fn inspect_layout(path: &Path) -> Result<(String, Option<String>)> {
    let bytes = read_bytes(path, 512 << 20)?;
    if let Ok(val) = serde_json::from_slice::<Value>(&bytes) {
        let rev = val["layout_rev"]
            .as_str()
            .or_else(|| val["revision"].as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("sha256:{}", storage::sha(&bytes)));
        let synced = val["synced_elec_rev"]
            .as_str()
            .or_else(|| val["sdl"]["synced_elec_rev"].as_str())
            .or_else(|| val["source"]["elec_rev"].as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        return Ok((rev, synced));
    }
    Ok((format!("sha256:{}", storage::sha(&bytes)), None))
}

fn rel_display(base: &Path, path: &Path) -> String {
    path.strip_prefix(base)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn default_ledger_path(cli: &Cli, design_path: Option<&Path>) -> PathBuf {
    if let Some(ledger) = &cli.ledger {
        return ledger.clone();
    }
    let base = design_path
        .and_then(Path::parent)
        .or_else(|| cli.source.as_deref().and_then(Path::parent))
        .or_else(|| cli.abstracts.first().and_then(|p| p.parent()))
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    base.join(".rusteda").join("sync-lock.json")
}

fn execute(cli: Cli) -> Result<Value> {
    let mut design_path = cli.design.clone();
    let mut schem_path = cli.schem.clone();
    if let Some(src) = &cli.source {
        let is_design = src
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(".json"));
        if is_design && design_path.is_none() {
            design_path = Some(src.clone());
        } else if schem_path.is_none() {
            schem_path = Some(src.clone());
        }
    }

    let ledger_path = default_ledger_path(&cli, design_path.as_deref());
    let project_root = ledger_path
        .parent()
        .and_then(|p| {
            if p.file_name().is_some_and(|n| n == ".rusteda") {
                p.parent()
            } else {
                Some(p)
            }
        })
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .to_owned();

    let mut lock = if ledger_path.is_file() {
        SyncLockDoc::load(&ledger_path).map_err(|e| err(format!("load ledger: {e}")))?
    } else {
        SyncLockDoc {
            schema: SYNC_SCHEMA.into(),
            sync_rev: 0,
            parent_sync_rev: None,
            blocks: BTreeMap::new(),
        }
    };

    // Collect abstract manifests from CLI flags and design.json macros.
    let mut abstract_paths: Vec<PathBuf> = cli.abstracts.clone();
    if let Some(dp) = &design_path {
        let design = Design::load(dp)?;
        let dbase = dp.parent().unwrap_or(Path::new("."));
        for m in &design.macros {
            if let Some(abs_rel) = &m.abstract_manifest {
                let p = dbase.join(abs_rel);
                if !abstract_paths.contains(&p) {
                    abstract_paths.push(p);
                }
            }
        }
    }

    // Load live MacroAbstractDocs and merge into lock.blocks.
    let mut live_abstracts: BTreeMap<String, (PathBuf, MacroAbstractDoc)> = BTreeMap::new();
    for path in &abstract_paths {
        let doc: MacroAbstractDoc = serde_json::from_slice(&read_bytes(path, MAX_BYTES)?)?;
        let master = doc.master.clone();
        let entry = lock.blocks.entry(master.clone()).or_default();
        entry.abstract_ref = Some(AbstractSync {
            path: rel_display(&project_root, path),
            interface_rev: doc.revs.interface_rev.clone(),
            body_rev: doc.revs.body_rev.clone(),
            tier: tier_code(doc.derived_tier()),
        });
        if entry.schem.is_none() && !doc.source.elec_rev.is_empty() {
            entry.schem = Some(SchemSync {
                path: doc.source.schem.clone(),
                elec_rev: doc.source.elec_rev.clone(),
            });
        }
        if let Some(lrev) = &doc.source.layout_rev {
            let prev = entry.layout.as_ref();
            let prev_is_rlayout = prev.is_some_and(|l| l.path.ends_with(".rlayout"));
            let lpath = if prev_is_rlayout {
                prev.map(|l| l.path.clone()).unwrap_or_default()
            } else {
                doc.source
                    .layout
                    .clone()
                    .or_else(|| doc.views.gds_real.as_ref().map(|v| v.path.clone()))
                    .unwrap_or_default()
            };
            let synced_elec = doc
                .evidence
                .lvs
                .elec_rev
                .clone()
                .or_else(|| prev.and_then(|l| l.synced_elec_rev.clone()));
            entry.layout = Some(LayoutSync {
                path: lpath,
                layout_rev: lrev.clone(),
                synced_elec_rev: synced_elec,
            });
        }
        live_abstracts.insert(master, (path.clone(), doc));
    }

    // Apply explicit block-level CLI overrides (--schem, --rtl, --layout).
    if schem_path.is_some() || cli.rtl.is_some() || cli.layout.is_some() {
        let block_name = cli
            .block
            .clone()
            .or_else(|| {
                live_abstracts
                    .keys()
                    .next()
                    .filter(|_| live_abstracts.len() == 1)
                    .cloned()
            })
            .or_else(|| {
                schem_path
                    .as_deref()
                    .or(cli.layout.as_deref())
                    .or(cli.rtl.as_deref())
                    .and_then(Path::file_stem)
                    .and_then(|s| s.to_str())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| "top".into());
        let entry = lock.blocks.entry(block_name).or_default();
        if let Some(sp) = &schem_path {
            let elec_rev = inspect_elec_rev(sp, cli.rustschem.clone())?;
            entry.schem = Some(SchemSync {
                path: rel_display(&project_root, sp),
                elec_rev,
            });
        }
        if let Some(rp) = &cli.rtl {
            let bytes = read_bytes(rp, MAX_BYTES)?;
            entry.rtl = Some(RtlSync {
                path: rel_display(&project_root, rp),
                rtl_sources_sha256: format!("sha256:{}", storage::sha(&bytes)),
            });
        }
        if let Some(lp) = &cli.layout {
            let (layout_rev, synced_elec_rev) = inspect_layout(lp)?;
            let prev_synced = entry
                .layout
                .as_ref()
                .and_then(|l| l.synced_elec_rev.clone());
            entry.layout = Some(LayoutSync {
                path: rel_display(&project_root, lp),
                layout_rev,
                synced_elec_rev: synced_elec_rev.or(prev_synced),
            });
        }
    }

    // Evaluate all three sync edges per block.
    let mut actions = Vec::new();
    let mut block_reports = serde_json::Map::new();
    for (name, block) in &mut lock.blocks {
        block.stale.clear();
        let schem_to_layout = block.schematic_to_layout();
        let if_to_pnr = block.interface_to_pnr();
        let body_to_pnr = block.body_to_pnr();

        if schem_to_layout == SyncEdgeStatus::Behind {
            block.stale.push("layout".into());
            actions.push(json!({
                "block": name,
                "case": "A_schem_to_layout",
                "action": "sdl_sync",
                "non_destructive": true,
            }));
        }
        if let Some((_, doc)) = live_abstracts.get(name)
            && doc.derived_tier() == AbstractTier::Tier3Signoff
            && doc.views.pex_spice.is_some()
        {
            actions.push(json!({
                "block": name,
                "case": "B_layout_to_schem",
                "action": "unlock_extracted_view",
                "pex_spice": doc.views.pex_spice.as_ref().map(|v| &v.path),
            }));
        }
        let road_action = match (if_to_pnr, body_to_pnr) {
            (SyncEdgeStatus::InSync, SyncEdgeStatus::InSync) => None,
            (SyncEdgeStatus::InSync, SyncEdgeStatus::Behind)
            | (SyncEdgeStatus::InSync, SyncEdgeStatus::Absent)
                if block.pnr.is_some() =>
            {
                block.stale.push("pnr_body".into());
                Some(json!({
                    "block": name,
                    "case": "C_body_only_swap",
                    "action": "gds_merge_and_signoff_only",
                    "expected_pnr_reruns": 0,
                }))
            }
            (SyncEdgeStatus::Behind, _) | (SyncEdgeStatus::Absent, _)
                if block.abstract_ref.is_some() =>
            {
                block.stale.push("pnr_interface".into());
                Some(json!({
                    "block": name,
                    "case": "C_interface_or_initial_pnr",
                    "action": "run_pnr",
                }))
            }
            _ => None,
        };
        if let Some(act) = road_action {
            actions.push(act);
        }

        block_reports.insert(
            name.clone(),
            json!({
                "schem_to_layout": schem_to_layout,
                "interface_to_pnr": if_to_pnr,
                "body_to_pnr": body_to_pnr,
                "tier": block.abstract_ref.as_ref().map(|a| a.tier),
                "stale": block.stale,
                "conflicts": block.conflicts,
            }),
        );
    }

    let mut applied_road = Value::Null;
    let mut applied_layout = Vec::new();
    let mut design_json_edits = 0u64;
    let mut pnr_steps_executed = 0u64;
    let mut pnr_steps_cached = 0u64;
    let mut body_steps_executed = 0u64;

    if cli.apply && !cli.dry_run {
        // Case A apply: invoke `rustlayout sdl sync` for stale `.rlayout` targets if tool available.
        if matches!(cli.target, Target::All | Target::Layout)
            && let Some(bin) = find_tool(
                cli.rustlayout.clone(),
                ".work/target/RustLayout/release/rustlayout",
                "rustlayout",
            )
        {
            for (name, block) in &mut lock.blocks {
                if block.schematic_to_layout() != SyncEdgeStatus::Behind {
                    continue;
                }
                let (Some(schem), Some(layout)) = (&block.schem, &block.layout) else {
                    continue;
                };
                if !layout.path.ends_with(".rlayout") {
                    continue;
                }
                let layout_abs = project_root.join(&layout.path);
                let schem_abs = project_root.join(&schem.path);
                if !layout_abs.is_file() || !schem_abs.is_file() {
                    continue;
                }
                let mut cmd_args = vec![
                    "sdl".into(),
                    "sync".into(),
                    layout_abs.display().to_string(),
                    "--from".into(),
                    schem_abs.display().to_string(),
                    "--apply".into(),
                    "--route".into(),
                    "--format".into(),
                    "json".into(),
                ];
                if let Some((abs_path, _)) = live_abstracts.get(name) {
                    cmd_args.extend(["--contract".into(), abs_path.display().to_string()]);
                }
                let temp = std::env::temp_dir()
                    .join(format!("rusteda-sync-sdl-{}-{name}", std::process::id()));
                let _ = std::fs::create_dir_all(&temp);
                let limits = ProcessLimits {
                    timeout_secs: 120,
                    memory_mib: 4096,
                    max_log_bytes: 1 << 20,
                };
                let run = native_process::run(
                    &bin,
                    &cmd_args,
                    &std::env::current_dir()?,
                    &temp.join("sdl-sync"),
                    &limits,
                    true,
                )?;
                let _ = std::fs::remove_dir_all(&temp);
                if run.success() {
                    let (new_lrev, new_synced) = inspect_layout(&layout_abs)?;
                    if let Some(l) = &mut block.layout {
                        l.layout_rev = new_lrev;
                        l.synced_elec_rev = new_synced.or_else(|| Some(schem.elec_rev.clone()));
                    }
                    block.stale.retain(|s| s != "layout");
                    applied_layout.push(json!({"block": name, "status": "applied"}));
                } else {
                    applied_layout.push(json!({
                        "block": name,
                        "status": "failed",
                        "exit_code": run.exit_code,
                    }));
                }
            }
        }

        // Case C apply: run `rusteda flow` with 0 edits to `design.json`.
        if matches!(cli.target, Target::All | Target::Road)
            && let Some(dp) = &design_path
        {
            let before_sha = storage::sha(&read_bytes(dp, MAX_BYTES)?);
            let opts = Options {
                output: cli.output.clone(),
                provisional: cli.provisional,
                ..Default::default()
            };
            let flow_report = run_design_flow(dp, &opts)?;
            let after_sha = storage::sha(&read_bytes(dp, MAX_BYTES)?);
            if before_sha != after_sha {
                design_json_edits += 1;
            }
            if let Some(steps) = flow_report["steps"].as_array() {
                for step in steps {
                    let id = step["step"].as_str().unwrap_or_default();
                    let status = step["status"].as_str().unwrap_or_default();
                    if PNR_STAGES.contains(&id) {
                        if status == "completed" {
                            pnr_steps_executed += 1;
                        } else if status == "cached" {
                            pnr_steps_cached += 1;
                        }
                    }
                    if BODY_STAGES.contains(&id) && status == "completed" {
                        body_steps_executed += 1;
                    }
                }
            }
            let pnr_failed = flow_report["steps"].as_array().is_none_or(|steps| {
                steps.iter().any(|s| {
                    let id = s["step"].as_str().unwrap_or_default();
                    let st = s["status"].as_str().unwrap_or_default();
                    PNR_STAGES.contains(&id) && !matches!(st, "completed" | "cached" | "skipped")
                })
            });
            let unresolved_block =
                flow_report["error"]["code"] == "RSCHEM_VIRTUAL_MACRO_UNRESOLVED";
            let flow_ok = flow_report["ok"] == true
                || (cli.provisional
                    && !unresolved_block
                    && !pnr_failed
                    && (pnr_steps_executed + pnr_steps_cached) > 0);
            let next_rev = lock.sync_rev + 1;
            let ws_str = cli
                .output
                .as_deref()
                .map(|p| rel_display(&project_root, p))
                .unwrap_or_else(|| "flow".into());
            if flow_ok {
                let signoff_complete = flow_report["ok"] == true
                    && flow_report["provisional_virtual_macros"].is_null();
                for block in lock.blocks.values_mut() {
                    if let Some(abs) = &block.abstract_ref {
                        block.pnr = Some(PnrSync {
                            workspace: ws_str.clone(),
                            consumed_interface_rev: Some(abs.interface_rev.clone()),
                            consumed_body_rev: signoff_complete.then(|| abs.body_rev.clone()),
                            pnr_rev: format!("sync{next_rev}"),
                        });
                        block.stale.retain(|s| !s.starts_with("pnr"));
                    }
                }
            }
            applied_road = json!({
                "ok": flow_ok,
                "provisional": cli.provisional && flow_report["ok"] != true,
                "design_json_edits": design_json_edits,
                "pnr_steps_executed": pnr_steps_executed,
                "pnr_steps_cached": pnr_steps_cached,
                "body_steps_executed": body_steps_executed,
                "flow": flow_report,
            });
            if !flow_ok {
                return Ok(json!({
                    "schema": "rusteda.v1",
                    "ok": false,
                    "sync_rev": lock.sync_rev,
                    "ledger": rel_display(&project_root, &ledger_path),
                    "blocks": block_reports,
                    "actions": actions,
                    "design_json_edits": design_json_edits,
                    "pnr_steps_executed": pnr_steps_executed,
                    "pnr_steps_cached": pnr_steps_cached,
                    "body_steps_executed": body_steps_executed,
                    "road": applied_road,
                    "layout": applied_layout,
                }));
            }
        }

        let prev = lock.sync_rev;
        lock.parent_sync_rev = (prev > 0).then_some(prev);
        lock.sync_rev = prev + 1;
        lock.write_atomic(&ledger_path)
            .map_err(|e| err(format!("write ledger: {e}")))?;
    }

    Ok(json!({
        "schema": "rusteda.v1",
        "ok": true,
        "applied": cli.apply && !cli.dry_run,
        "sync_rev": lock.sync_rev,
        "ledger": rel_display(&project_root, &ledger_path),
        "blocks": block_reports,
        "actions": actions,
        "design_json_edits": design_json_edits,
        "pnr_steps_executed": pnr_steps_executed,
        "pnr_steps_cached": pnr_steps_cached,
        "body_steps_executed": body_steps_executed,
        "road": applied_road,
        "layout": applied_layout,
    }))
}

pub fn run_sync_value(args: Vec<std::ffi::OsString>) -> Result<Value> {
    execute(Cli::parse_from(args))
}

pub fn run_sync(args: Vec<std::ffi::OsString>) -> ExitCode {
    let cli = Cli::parse_from(args);
    let format = cli.format;
    let report = execute(cli).unwrap_or_else(|e| {
        json!({"schema": "rusteda.v1", "ok": false, "error": {"code": e.code, "message": e.message}})
    });
    let mut out = std::io::stdout().lock();
    let written = if matches!(format, OutputFormat::Text) {
        writeln!(
            out,
            "sync_rev={} ok={} actions={} pnr_executed={} pnr_cached={} body_executed={}",
            report["sync_rev"],
            report["ok"],
            report["actions"].as_array().map_or(0, Vec::len),
            report["pnr_steps_executed"],
            report["pnr_steps_cached"],
            report["body_steps_executed"],
        )
    } else {
        writeln!(out, "{report}")
    };
    if report["ok"] == true && written.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}
