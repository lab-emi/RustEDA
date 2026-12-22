// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Self-describing schema, starter-config generator, pipeline step catalog, and
//! human-readable `--format text` rendering for `rusteda flow`.

use crate::{
    design::{DESIGN_SCHEMA, Design, Pdk, REPORT_SCHEMA, VerifyMode},
    error::{Error, Result},
};
use serde_json::{Value, json};
use std::{
    fmt::Write as _,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
};

/// Concise `rusteda.design.v1` example shown directly in `flow --help` / `flow run --help`.
pub(crate) const DESIGN_EXAMPLE_HELP: &str = "\
Minimal rusteda.design.v1 config example (generate with `rusteda flow init-config`):
  {
    \"schema\": \"rusteda.design.v1\",
    \"design_name\": \"my_core\",
    \"top_module\": \"my_core\",
    \"rtl_files\": [\"rtl/my_core.sv\"],
    \"pdk\": \"ihp-sg13g2\",
    \"clock_port\": \"clk\",
    \"clock_period_ns\": 10.0,
    \"reset_port\": \"rst_n\",
    \"lint\": true,
    \"lec\": true,
    \"device\": \"auto\"
  }

Quick start:
  rusteda flow schema
  rusteda flow init-config --name my_core --pdk ihp-sg13g2 --rtl rtl/my_core.sv --out design.json
  rusteda flow plan --config design.json --format text
  rusteda flow run --config design.json --output flow_out --device auto --format text";

/// Complete, machine- and human-readable `rusteda.design.v1` schema descriptor.
pub(crate) fn schema_document() -> Value {
    json!({
        "schema": REPORT_SCHEMA,
        "ok": true,
        "config_schema": DESIGN_SCHEMA,
        "pdks": [
            {"name": "ihp-sg13g2", "aliases": ["ihp"], "default_scl": "sg13g2_stdcell"},
            {"name": "sky130A", "aliases": ["sky130"], "default_scl": "sky130_fd_sc_hd"},
            {"name": "gf180mcuD", "aliases": ["gf180"], "default_scl": "gf180mcu_fd_sc_mcu7t5v0"}
        ],
        "devices": ["cpu", "gpu", "auto", "metal", "cuda"],
        "required_fields": {
            "schema": "Literal string \"rusteda.design.v1\"",
            "design_name": "Identifier naming the design (e.g. \"rv32_core\")",
            "rtl_files": "Non-empty array (1..=128) of Verilog/SystemVerilog source paths relative to config file",
            "pdk": "Target PDK: \"ihp-sg13g2\" (alias \"ihp\"), \"sky130A\" (\"sky130\"), or \"gf180mcuD\" (\"gf180\")",
            "clock_period_ns": "Positive finite clock period in nanoseconds (e.g. 10.0)",
            "clock_port_or_sdc": "Either \"clock_port\" (identifier) or \"sdc\" (path to SDC file) is required"
        },
        "optional_fields": {
            "top_module": "Top RTL module identifier (alias: \"top\"; defaults to design_name)",
            "scl": "Standard-cell library name (defaults to PDK default_scl)",
            "pdk_root": "Path to PDK installation root (defaults to $PDK_ROOT or ~/pdks)",
            "sdc": "Path to custom SDC constraints file",
            "reset_port": "Primary reset port identifier",
            "reset_ports": "Array of additional reset port identifiers",
            "die_area": "[x0, y0, x1, y1] die rectangle in microns",
            "core_area": "[x0, y0, x1, y1] core rectangle in microns (must fit inside die_area)",
            "core_utilization": "Target utilization fraction (0..=1) or percent (1..=100)",
            "device": "Default compute accelerator: \"auto\" (default), \"cpu\", \"gpu\", \"metal\", \"cuda\"",
            "threads": "CPU worker thread count (1..=1024; default 2)",
            "verify_mode": "\"native\" (default) or \"referee\"",
            "lint": "Enable RTL lint with --lint or true. Disabling it leaves verification incomplete.",
            "lec": "Enable mapped and routed equivalence checks with --lec or true. Both default to disabled.",
            "infer_sram": "Boolean: infer SRAMs in RustSys and compile macros with RustSRAM (default false)",
            "resize": "Boolean: run RustROAD physical timing repair/resizer (default false)",
            "close_antenna": "Boolean: run antenna-repair closure after routing (default true)",
            "layout_render": "Boolean: export headless PNG layout preview via RustLayout (default false)",
            "simulation": "Optional object { testbench, top, sdf, sdf_corner, sdf_scope, vcd, vcd_scope }",
            "macro_place": "Optional object { enabled, halo_um, channel_um, peripheral_weight, seed, max_clusters }",
            "pdn": "Optional object { spec, validate_ir }",
            "macros": "Up to 256 masters with {abstract} or {master, lef, gds, liberty, optional liberty_ss, liberty_ff, cdl}. Both accept placements and pin_buses.",
            "provisional": "Use stamped gds_preview views for unresolved macro abstracts (default false)",
            "tools": "Optional path overrides for rustsys, ruststa, rustroad, rustrcx, rustems, rustdrc, rustlvs, rustsim, rustsram, rustlayout, rusteda",
            "limits": "Optional resource/signoff limits { timeout_secs, max_wirelength_um, max_disconnected_pins, max_density_percent, max_ir_drop_percent }"
        },
        "example": {
            "schema": DESIGN_SCHEMA,
            "design_name": "rv32_alu_core",
            "top_module": "rv32_alu_core",
            "rtl_files": ["rtl/rv32_alu_core.sv"],
            "pdk": "ihp-sg13g2",
            "clock_port": "clk",
            "clock_period_ns": 10.0,
            "reset_port": "rst_n",
            "core_utilization": 0.40,
            "device": "auto",
            "threads": 4,
            "lint": true,
            "lec": true,
            "resize": false,
            "layout_render": false
        }
    })
}

/// Ordered catalog of native RTL-to-GDS pipeline stages.
pub(crate) fn steps_document() -> Value {
    json!({
        "schema": REPORT_SCHEMA,
        "ok": true,
        "steps": [
            {"id": "prepare_inputs",   "engine": "rusteda",    "enabled": "always",             "description": "Stage PDK Liberty/LEF/GDS/CDL collateral and synthesized SDC"},
            {"id": "lint",             "engine": "rustsys",    "enabled": "opt-in (lint=true)", "description": "Static RTL lint checks on Verilog/SystemVerilog sources"},
            {"id": "synth",            "engine": "rustsys",    "enabled": "always",             "description": "RTL elaboration, optimization, technology mapping, optional SRAM inference"},
            {"id": "compile_srams",    "engine": "rustsram",   "enabled": "opt-in (infer_sram)","description": "Compile inferred SRAM macros into LEF/GDS/Liberty/CDL/Verilog views"},
            {"id": "lec",              "engine": "rustsys",    "enabled": "opt-in (lec=true)",  "description": "Formal logical equivalence check between RTL and mapped gate netlist"},
            {"id": "floorplan",        "engine": "rustroad",   "enabled": "always",             "description": "Import PDK LEF + mapped netlist and build die/core floorplan"},
            {"id": "macro_place",      "engine": "rustroad",   "enabled": "opt-in (macro_place)","description": "Place hard macros / compiled SRAM macros with halos and channels"},
            {"id": "pdn",              "engine": "rustroad",   "enabled": "opt-in (pdn.spec)",  "description": "Generate declarative power delivery network and verify IR drop"},
            {"id": "place",            "engine": "rustroad",   "enabled": "always",             "description": "Global placement and standard-cell legalization"},
            {"id": "cts",              "engine": "rustroad",   "enabled": "always",             "description": "Clock tree synthesis and re-legalization"},
            {"id": "route",            "engine": "rustroad",   "enabled": "always",             "description": "Global and detailed obstacle-aware routing"},
            {"id": "close_antenna",    "engine": "rustroad",   "enabled": "default (close_antenna)","description": "Post-route antenna check and diode/layer-hop closure"},
            {"id": "resize",           "engine": "rustroad",   "enabled": "opt-in (resize=true)","description": "Physical timing repair (gate sizing & buffering)"},
            {"id": "lec_routed",       "engine": "rustsys",    "enabled": "opt-in (lec=true)",  "description": "Check RTL equivalence against the routed netlist"},
            {"id": "extract",          "engine": "rustroad",   "enabled": "always",             "description": "Extract nominal route parasitics into SPEF"},
            {"id": "sta",              "engine": "ruststa",    "enabled": "always",             "description": "Multi-corner static timing analysis (setup/hold/DRV) with SPEF"},
            {"id": "gds_bundle",       "engine": "rustroad",   "enabled": "manual macros",      "description": "Bundle standard cells and macro bodies for streamout"},
            {"id": "export_gds",       "engine": "rustroad",   "enabled": "always",             "description": "Stream out final GDSII layout merging standard cells and macros"},
            {"id": "drc",              "engine": "rustroad",   "enabled": "always",             "description": "Validate native route geometry"},
            {"id": "drc_main",         "engine": "rustdrc",    "enabled": "always",             "description": "Check main deck rules on final GDSII"},
            {"id": "drc_antenna",      "engine": "rustdrc",    "enabled": "always",             "description": "Check process antenna rules on final GDSII"},
            {"id": "lvs",              "engine": "rustlvs",    "enabled": "always",             "description": "Layout-versus-schematic netlist isomorphism verification"},
            {"id": "layout_render",    "engine": "rustlayout", "enabled": "opt-in (layout_render)","description": "Headless PNG rendering of final GDSII with DRC/IR overlays"},
            {"id": "sim",              "engine": "rustsim",    "enabled": "opt-in (simulation)", "description": "Gate-level / SDF-backannotated functional simulation"},
            {"id": "report_manufacturability","engine": "rusteda",    "enabled": "always",             "description": "Report failures, missing checks, partial coverage and skipped checks"}
        ]
    })
}

/// Parameters for `rusteda flow init-config`.
#[derive(Debug)]
pub(crate) struct InitConfigArgs {
    pub name: String,
    pub top: Option<String>,
    pub pdk: Pdk,
    pub pdk_root: Option<PathBuf>,
    pub rtl: Vec<PathBuf>,
    pub clock_port: String,
    pub clock_period_ns: f64,
    pub reset_port: Option<String>,
    pub utilization: Option<f64>,
    pub resize: bool,
    pub lint: bool,
    pub lec: bool,
    pub infer_sram: bool,
    pub layout_render: bool,
    pub device: Option<String>,
    pub out: Option<PathBuf>,
}

/// Rewrites a user-supplied path so it resolves to the same file when interpreted relative
/// to `config_dir` (the parent directory of `--out`).
fn rebase_path_for_config(path: &Path, config_dir: &Path) -> PathBuf {
    use std::path::Component;
    if path.is_absolute() || config_dir.as_os_str().is_empty() {
        return path.to_path_buf();
    }
    let cwd = match std::env::current_dir() {
        Ok(dir) => dir,
        Err(_) => return path.to_path_buf(),
    };
    let abs_target = cwd.join(path);
    let abs_base = cwd.join(config_dir);
    let norm = |p: &Path| -> Vec<std::ffi::OsString> {
        let mut out = Vec::new();
        for c in p.components() {
            match c {
                Component::CurDir => {}
                Component::ParentDir => {
                    out.pop();
                }
                Component::Normal(s) => out.push(s.to_os_string()),
                Component::RootDir | Component::Prefix(_) => {}
            }
        }
        out
    };
    let target_parts = norm(&abs_target);
    let base_parts = norm(&abs_base);
    let mut common = 0;
    while common < target_parts.len()
        && common < base_parts.len()
        && target_parts[common] == base_parts[common]
    {
        common += 1;
    }
    let mut rel = PathBuf::new();
    for _ in common..base_parts.len() {
        rel.push("..");
    }
    for part in &target_parts[common..] {
        rel.push(part);
    }
    if rel.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        rel
    }
}

/// Builds, validates, and optionally writes a starter `rusteda.design.v1` JSON config.
pub(crate) fn init_config(args: InitConfigArgs) -> Result<Value> {
    let config_dir = args
        .out
        .as_deref()
        .and_then(Path::parent)
        .filter(|p| !p.as_os_str().is_empty());
    let rtl_files = match config_dir {
        Some(dir) => args
            .rtl
            .iter()
            .map(|p| rebase_path_for_config(p, dir))
            .collect(),
        None => args.rtl,
    };
    let pdk_root = match (args.pdk_root, config_dir) {
        (Some(path), Some(dir)) => Some(rebase_path_for_config(&path, dir)),
        (path, _) => path,
    };
    let design = Design {
        schema: DESIGN_SCHEMA.to_owned(),
        design_name: args.name.clone(),
        top_module: args.top.or(Some(args.name)),
        rtl_files,
        pdk: args.pdk,
        scl: None,
        pdk_root,
        cell_cdl: None,
        sdc: None,
        clock_port: Some(args.clock_port),
        clock_period_ns: args.clock_period_ns,
        reset_port: args.reset_port,
        reset_ports: Vec::new(),
        die_area: None,
        core_area: None,
        core_utilization: args.utilization,
        macros: Vec::new(),
        provisional: false,
        verify_mode: VerifyMode::Native,
        threads: None,
        device: args.device,
        tools: None,
        limits: None,
        resize: args.resize,
        close_antenna: true,
        layout_render: args.layout_render,
        infer_sram: args.infer_sram,
        sram_placements: Default::default(),
        lint: args.lint,
        lec: args.lec,
        simulation: None,
        macro_place: None,
        pdn: None,
    };
    design.validate_config()?;
    let config_value = serde_json::to_value(&design)?;
    if let Some(out) = args.out {
        write_config_file(&out, &config_value)?;
        Ok(json!({
            "schema": REPORT_SCHEMA,
            "ok": true,
            "path": out,
            "config": config_value,
        }))
    } else {
        Ok(config_value)
    }
}

fn write_config_file(path: &Path, value: &Value) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    fs::write(path, text)
        .map_err(|e| Error::new("DESIGN_WRITE", format!("{}: {e}", path.display())))
}

/// Renders a concise, human-readable text view of any `rusteda flow` JSON document.
pub(crate) fn format_text(value: &Value) -> String {
    let mut out = String::new();
    // 1. Bare error envelope (only when there is no step table to display)
    if value.get("ok").and_then(Value::as_bool) == Some(false)
        && value.get("steps").is_none()
        && let Some(err) = value.get("error")
    {
        let code = err.get("code").and_then(Value::as_str).unwrap_or("ERROR");
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("command failed");
        let _ = writeln!(out, "error[{code}]: {msg}");
        return out;
    }

    // 2. `flow schema`
    if value.get("config_schema").is_some() {
        let _ = writeln!(
            out,
            "RustEDA Design Flow Config Schema (rusteda.design.v1)\n"
        );
        let _ = writeln!(out, "Supported PDKs:");
        if let Some(pdks) = value.get("pdks").and_then(Value::as_array) {
            for pdk in pdks {
                let name = pdk.get("name").and_then(Value::as_str).unwrap_or("");
                let scl = pdk.get("default_scl").and_then(Value::as_str).unwrap_or("");
                let _ = writeln!(out, "  - {name:<12} (default_scl: {scl})");
            }
        }
        let _ = writeln!(out, "\nRequired fields:");
        if let Some(req) = value.get("required_fields").and_then(Value::as_object) {
            for (k, v) in req {
                let _ = writeln!(out, "  - {k:<18} {}", v.as_str().unwrap_or(""));
            }
        }
        let _ = writeln!(out, "\nOptional fields:");
        if let Some(opt) = value.get("optional_fields").and_then(Value::as_object) {
            for (k, v) in opt {
                let _ = writeln!(out, "  - {k:<18} {}", v.as_str().unwrap_or(""));
            }
        }
        if let Some(ex) = value.get("example")
            && let Ok(pretty) = serde_json::to_string_pretty(ex)
        {
            let _ = writeln!(out, "\nExample design.json:\n{pretty}");
        }
        return out;
    }

    // 3. `flow steps` catalog
    if let Some(steps) = value.get("steps").and_then(Value::as_array)
        && steps.first().and_then(|s| s.get("engine")).is_some()
    {
        let _ = writeln!(
            out,
            "{:<18} {:<11} {:<24} Description",
            "Step", "Engine", "Activation"
        );
        let _ = writeln!(out, "{}", "-".repeat(86));
        for s in steps {
            let id = s.get("id").and_then(Value::as_str).unwrap_or("");
            let eng = s.get("engine").and_then(Value::as_str).unwrap_or("");
            let act = s.get("enabled").and_then(Value::as_str).unwrap_or("");
            let desc = s.get("description").and_then(Value::as_str).unwrap_or("");
            let _ = writeln!(out, "{id:<18} {eng:<11} {act:<24} {desc}");
        }
        return out;
    }

    // 4. `flow run --config` / `flow plan --config`
    if let Some(steps) = value.get("steps").and_then(Value::as_array) {
        let ok = value.get("ok").and_then(Value::as_bool).unwrap_or(true);
        let design = value
            .get("design")
            .and_then(|d| d.get("design_name").or_else(|| d.as_str().map(|_| d)))
            .and_then(Value::as_str)
            .or_else(|| value.get("design_name").and_then(Value::as_str))
            .unwrap_or("design");
        let pdk = value
            .get("pdk")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let device = value
            .get("device")
            .and_then(Value::as_str)
            .unwrap_or("auto");
        let elapsed = value.get("elapsed_seconds").and_then(Value::as_f64);
        let aggregate = &value["manufacturability"];
        let status_label = match aggregate["verdict"].as_str() {
            Some("passed") if ok => "PASS",
            Some("partial")
                if !steps
                    .iter()
                    .any(|row| matches!(row["status"].as_str(), Some("failed" | "blocked"))) =>
            {
                "PARTIAL"
            }
            None if ok => "SELECTED STEPS COMPLETED",
            _ => "FAIL",
        };
        if let Some(secs) = elapsed {
            let _ = writeln!(
                out,
                "RustEDA Flow [{status_label}] design={design} pdk={pdk} device={device} elapsed={secs:.2}s"
            );
        } else {
            let _ = writeln!(
                out,
                "RustEDA Flow Plan design={design} pdk={pdk} device={device} steps={}",
                steps.len()
            );
        }
        let _ = writeln!(out, "{:<20} {:<12} {:>9}  Detail", "Step", "Status", "Time");
        let _ = writeln!(out, "{}", "-".repeat(72));
        let mut failed_steps: Vec<String> = Vec::new();
        for s in steps {
            let id = s
                .get("step")
                .or_else(|| s.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("?");
            let st = s.get("status").and_then(Value::as_str).unwrap_or_else(|| {
                if s.get("selected").and_then(Value::as_bool) == Some(false) {
                    "unselected"
                } else {
                    "planned"
                }
            });
            let secs = s.get("elapsed_seconds").and_then(Value::as_f64);
            let time_str = secs.map_or_else(|| "-".to_owned(), |t| format!("{t:.2}s"));
            let detail = s
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(Value::as_str)
                .or_else(|| {
                    s.get("evidence")
                        .and_then(|e| e.get("error"))
                        .and_then(|e| e.get("message"))
                        .and_then(Value::as_str)
                })
                .or_else(|| {
                    s.get("evidence")
                        .and_then(|e| e.get("verdict"))
                        .and_then(Value::as_str)
                })
                .or_else(|| s.get("action").and_then(Value::as_str))
                .unwrap_or("");
            if matches!(st, "failed" | "blocked") {
                failed_steps.push(format!("{id} ({st})"));
            }
            let _ = writeln!(out, "{id:<20} {st:<12} {time_str:>9}  {detail}");
        }
        if let Some(skipped) = aggregate["metrics"]["skipped_checks"].as_array()
            && !skipped.is_empty()
        {
            let names = skipped
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(out, "Skipped checks: {names}");
        }
        if let Some(output) = value.get("output").and_then(Value::as_str) {
            let _ = writeln!(out, "\nOutput:  {output}");
            let receipt = Path::new(output).join("flow-receipt.json");
            if receipt.is_file() {
                let _ = writeln!(out, "Receipt: {}", receipt.display());
            }
            let report = Path::new(output).join("manufacturability.md");
            if !aggregate.is_null() && report.is_file() {
                let _ = writeln!(out, "Report:  {}", report.display());
            }
        }
        if !failed_steps.is_empty() {
            let _ = writeln!(out, "Failed/blocked steps: {}", failed_steps.join(", "));
        }
        if !ok && let Some(err) = value.get("error") {
            let code = err.get("code").and_then(Value::as_str).unwrap_or("ERROR");
            let msg = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("flow failed");
            let _ = writeln!(out, "error[{code}]: {msg}");
        }
        return out;
    }

    // 5. `flow init-config --out`
    if let Some(path) = value.get("path").and_then(Value::as_str)
        && value.get("config").is_some()
    {
        let _ = writeln!(out, "Wrote rusteda.design.v1 config -> {path}");
        return out;
    }

    // Fallback: pretty JSON
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string()) + "\n"
}

/// Prints a concise stderr note when optional verification stages (`lint`, `lec`, `simulation`)
/// were disabled in a `flow run --config` execution.
pub(crate) fn emit_disabled_stages_note(config_path: &Path, lint_cli: bool, lec_cli: bool) {
    let Ok(design) = Design::load(config_path) else {
        return;
    };
    let mut disabled = Vec::new();
    if !(design.lint || lint_cli) {
        disabled.push("lint (enable with --lint or \"lint\": true)");
    }
    if !(design.lec || lec_cli) {
        disabled.push("lec (enable with --lec or \"lec\": true)");
    }
    if design.simulation.is_none() {
        disabled.push("simulation (configure \"simulation\": { ... })");
    }
    if !disabled.is_empty() {
        let mut stderr = std::io::stderr().lock();
        let _ = writeln!(
            stderr,
            "note: optional verification stages disabled: {}",
            disabled.join(", ")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_distinguishes_selected_steps_partial_coverage_and_failure() {
        let mut run = json!({"steps":[], "elapsed_seconds":0.0, "ok":true});
        assert!(!format_text(&run).contains("[PASS]"));
        run["manufacturability"] = json!({"verdict":"passed"});
        assert!(format_text(&run).contains("[PASS]"));
        run["ok"] = json!(false);
        run["manufacturability"] =
            json!({"verdict":"partial","metrics":{"skipped_checks":["lec","lec_routed"]}});
        let text = format_text(&run);
        assert!(text.contains("[PARTIAL]") && text.contains("Skipped checks: lec, lec_routed"));
        run["steps"] = json!([{"step":"sim","status":"failed"}]);
        assert!(format_text(&run).contains("[FAIL]"));
    }
}
