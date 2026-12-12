// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Build the physical views and bind the corresponding synthesis black boxes.

#![deny(unsafe_code)]

mod cdl;
mod gds;
mod lef;
mod liberty;

use super::{Graph, graph::SramInputs, profiles, storage};
use crate::{
    checks,
    design::{
        Pdk, REPORT_SCHEMA, ResourceLimits, read_bytes, read_text, regular, sram_instance_name,
    },
    error::{Error, Result},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const FORMAT: &str = "rustsram.infer.v1";
const SYNTHESIS: &str = "synth";
const STEP: &str = "compile_srams";
pub(super) const CORNERS: [&str; 3] = ["tt", "ss", "ff"];
pub(super) const IHP_SUPPLY_VIA: &str = "RustEDA_SRAM_Via4_YX";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    macros: Vec<InferredMemory>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InferredMemory {
    cell_name: String,
    instance_path: String,
    kind: String,
    depth: u32,
    width: u32,
    bits: u64,
    read_policy: ReadPolicy,
    has_write_mask: bool,
    mask_granularity: u32,
    pins: Vec<Pin>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ReadPolicy {
    NoChange,
    WriteFirst,
    ReadFirst,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    name: String,
    direction: String,
    width: u32,
}

#[derive(Debug, Deserialize, Serialize)]
pub(super) struct Macro {
    pub name: String,
    pub words: u32,
    pub width: u32,
    pub column_mux: u32,
    pub mask: bool,
    pub instances: Vec<String>,
    pub size_um: [f64; 2],
}

impl Macro {
    pub fn buses(&self) -> impl Iterator<Item = (&'static str, u32)> + '_ {
        [
            ("ADDR", self.words.ilog2()),
            ("DIN", self.width),
            ("DOUT", self.width),
        ]
        .into_iter()
        .chain(self.mask.then_some(("MASK", self.width)))
    }

    pub fn bus_ranges(&self) -> BTreeMap<String, [i32; 2]> {
        self.buses()
            .map(|(pin, width)| (pin.into(), [width as i32 - 1, 0]))
            .collect()
    }

    fn spec(&self, pdk: Pdk) -> String {
        let tech = match pdk {
            Pdk::Ihp => "ihp-sg13g2",
            Pdk::Sky130 => "sky130hd",
            Pdk::Gf180 => "gf180mcu-7t5v0",
        };
        let mask = if self.mask { "bit" } else { "none" };
        format!(
            "name = \"{}\"\nproduct = \"sram\"\npdk = \"{tech}\"\nwords = {}\nwidth = {}\n\
             ports = \"1rw\"\ncolumn_mux = {}\nwrite_mask = \"{mask}\"\nchip_enable = true\n",
            self.name, self.words, self.width, self.column_mux,
        )
    }
}

fn error(message: impl Into<String>) -> Error {
    Error::new("DESIGN_SRAM", message)
}

fn catalog(bytes: &[u8], bounds: &ResourceLimits) -> Result<BTreeMap<String, Macro>> {
    let manifest: Manifest = serde_json::from_slice(bytes).map_err(|e| error(e.to_string()))?;
    if manifest.format != FORMAT || manifest.macros.len() > 256 {
        return Err(error("expected a bounded rustsram.infer.v1 manifest"));
    }
    let mut masters = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for memory in manifest.macros {
        if memory.kind != "1p" {
            return Err(error(format!(
                "{}: RustSRAM flow binding requires a synchronous 1P inference (got {})",
                memory.instance_path, memory.kind
            )));
        }
        if !matches!(memory.read_policy, ReadPolicy::NoChange)
            && !(matches!(memory.read_policy, ReadPolicy::WriteFirst) && !memory.has_write_mask)
        {
            return Err(error(format!(
                "{}: this RTL requires read data from a write cycle; RustSRAM 1RW holds its output during a write",
                memory.instance_path
            )));
        }
        if memory.depth < 2
            || !memory.depth.is_power_of_two()
            || !(1..=256).contains(&memory.width)
            || u64::from(memory.depth) * u64::from(memory.width) != memory.bits
            || memory.bits > 4 * 1024 * 1024
            || memory.cell_name != format!("rustsram_1p_{}x{}", memory.depth, memory.width)
            || memory.mask_granularity == 0
            || !memory.width.is_multiple_of(memory.mask_granularity)
            || !memory.has_write_mask && memory.mask_granularity != memory.width
            || !sram_instance_name(&memory.instance_path)
            || !seen.insert(memory.instance_path.clone())
        {
            return Err(error(format!(
                "invalid SRAM geometry or instance {}",
                memory.instance_path
            )));
        }
        let expected = [
            ("clk", 1),
            ("en", 1),
            ("we", 1),
            ("wmask", memory.width),
            ("addr", memory.depth.ilog2()),
            ("din", memory.width),
            ("dout", memory.width),
        ];
        if memory.pins.len() != expected.len()
            || !expected.iter().all(|&(name, width)| {
                let direction = if name == "dout" { "output" } else { "input" };
                memory
                    .pins
                    .iter()
                    .any(|p| p.name == name && p.width == width && p.direction == direction)
            })
        {
            return Err(error(format!(
                "unexpected interface for {}",
                memory.cell_name
            )));
        }
        // Four words per row when that leaves at least one 16-row bitcell block.
        let column_mux = [4, 2, 1]
            .into_iter()
            .find(|mux| memory.depth / mux >= 16)
            .unwrap_or(1);
        let macro_ = masters
            .entry(memory.cell_name.clone())
            .or_insert_with(|| Macro {
                name: memory.cell_name,
                words: memory.depth,
                width: memory.width,
                column_mux,
                mask: false,
                instances: Vec::new(),
                size_um: [0.0; 2],
            });
        macro_.mask |= memory.has_write_mask;
        macro_.instances.push(memory.instance_path);
    }
    bounds.records(seen.len(), "inferred SRAM instances")?;
    if masters.len() > 16 {
        return Err(error(
            "at most 16 distinct inferred SRAM masters are supported",
        ));
    }
    Ok(masters)
}

pub(super) fn pdk_inputs(root: &Path, pdk: Pdk) -> Result<Vec<PathBuf>> {
    let (library, kit) = match pdk {
        Pdk::Ihp => (
            "sg13g2_stdcell",
            Some("libs.ref/sg13g2_sram/gds/RM_IHPSG13_1P_64x64_c2_bm_bist.gds"),
        ),
        Pdk::Sky130 => ("sky130_fd_sc_hd", None),
        Pdk::Gf180 => (
            "gf180mcu_fd_sc_mcu7t5v0",
            Some("libs.ref/gf180mcu_fd_ip_sram/gds/gf180mcu_fd_ip_sram__sram64x8m8wm1.gds"),
        ),
    };
    // The compiler's builtin tech owns its PDK filenames even when the design
    // uses a different standard-cell library. Missing kit files are reported
    // by the compiler only if synthesis finds a macro to build.
    ["lef", "gds", "cdl", "spice"]
        .into_iter()
        .map(|ext| root.join(format!("libs.ref/{library}/{ext}/{library}.{ext}")))
        .chain(kit.map(|path| root.join(path)))
        .filter(|p| p.is_file())
        .map(|p| regular(&p))
        .collect()
}

pub(super) fn compiled(g: &Graph) -> Result<Vec<Macro>> {
    if !g.design.infer_sram {
        return Ok(Vec::new());
    }
    let path = g.path(STEP, "inventory.json");
    serde_json::from_slice(&read_bytes(&path, g.limits.resources.max_text_bytes)?)
        .map_err(|e| error(format!("{}: {e}", path.display())))
}

pub(super) fn command_inputs(g: &Graph, kind: SramInputs) -> Result<Vec<String>> {
    let macros = compiled(g)?;
    if macros.is_empty() {
        return Ok(Vec::new());
    }
    let lib = |corner| g.path(STEP, &format!("views/sram-{corner}.lib"));
    let display = |path: PathBuf| path.display().to_string();
    Ok(match kind {
        SramInputs::StaImport => CORNERS
            .into_iter()
            .flat_map(|corner| {
                [
                    "--lib".into(),
                    display(lib(corner)),
                    "--corner".into(),
                    corner.into(),
                ]
            })
            .collect(),
        SramInputs::LibertyTt => vec!["--lib".into(), display(lib("tt"))],
        SramInputs::Resize => CORNERS
            .into_iter()
            .flat_map(|corner| {
                [
                    "--lib".into(),
                    format!("{corner}={}", lib(corner).display()),
                ]
            })
            .collect(),
        SramInputs::Lvs => vec![
            "--cell-cdl".into(),
            display(g.path(STEP, "views/cells.cdl")),
        ],
        SramInputs::Simulation => macros
            .iter()
            .map(|m| display(g.path(STEP, &format!("views/{0}/{0}.v", m.name))))
            .collect(),
        SramInputs::MacroLef => macros
            .iter()
            .flat_map(|m| {
                [
                    "--macro-lef".into(),
                    display(g.path(STEP, &format!("views/{0}/{0}.lef", m.name))),
                ]
            })
            .collect(),
    })
}

fn copy(source: &Path, destination: &Path, max_bytes: u64) -> Result<()> {
    if !storage::ensure_kind(source, false)? {
        return Err(error(format!(
            "missing generated view {}",
            source.display()
        )));
    }
    storage::write(destination, &read_bytes(source, max_bytes)?, max_bytes)
}

fn checked_command(report: &Value, command: &str, rev: &str) -> Result<()> {
    if report["schema"] != REPORT_SCHEMA
        || report["ok"] != true
        || report["command"] != command
        || report["new_rev"] != rev
    {
        return Err(error(format!("unexpected {command} receipt")));
    }
    Ok(())
}

pub(super) fn lec_models(
    g: &Graph,
    work: &Path,
    mut invoke: impl FnMut(Vec<String>) -> Result<()>,
) -> Result<Value> {
    let dir = work.join("models");
    fs::create_dir(&dir)?;
    let macros = compiled(g)?;
    for m in &macros {
        let model = g.path(STEP, &format!("views/{0}/{0}.v", m.name));
        let output = dir.join(format!("{}.v", m.name));
        invoke(vec![
            "synth".into(),
            "--top".into(),
            m.name.clone(),
            "--threads".into(),
            g.threads.to_string(),
            "--lib".into(),
            g.assets.liberty["tt"].display().to_string(),
            "--effort".into(),
            "low".into(),
            "--goal".into(),
            "area".into(),
            "--print".into(),
            "none".into(),
            "--out".into(),
            output.display().to_string(),
            "--".into(),
            model.display().to_string(),
        ])?;
        if !storage::ensure_kind(&output, false)? {
            return Err(error(format!("missing mapped LEC model for {}", m.name)));
        }
    }
    let names: Vec<_> = macros.iter().map(|m| &m.name).collect();
    storage::json(
        &dir.join("index.json"),
        &names,
        g.limits.resources.max_text_bytes,
    )?;
    Ok(json!({"macro_models": names.len()}))
}

pub(super) fn lec_gate(g: &Graph, input: &Path, output: &Path) -> Result<()> {
    let bounds = &g.limits.resources;
    let macros = compiled(g)?;
    if macros.is_empty() {
        return copy(input, output, bounds.max_text_bytes);
    }
    let models = macros
        .into_iter()
        .map(|m| {
            let path = g.path("lec_models", &format!("models/{}.v", m.name));
            Ok((m.name, read_text(&path, bounds)?))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    let gate = checks::expand_sram_models(&read_text(input, bounds)?, &models, bounds)?;
    storage::write(output, gate.as_bytes(), bounds.max_text_bytes)
}

pub(super) fn compile(
    g: &Graph,
    work: &Path,
    mut invoke: impl FnMut(Vec<String>) -> Result<Value>,
) -> Result<Value> {
    let bounds = &g.limits.resources;
    let manifest = read_bytes(
        &g.path(SYNTHESIS, "sram/manifest.json"),
        bounds.max_text_bytes,
    )?;
    let mut macros = catalog(&manifest, bounds)?;
    if macros
        .keys()
        .any(|name| g.design.macros.iter().any(|spec| &spec.master == name))
    {
        return Err(error("manual and inferred SRAMs share a macro master name"));
    }
    bounds.records(macros.len() + g.design.macros.len(), "macro masters")?;
    let dir = work.join("views");
    fs::create_dir(&dir)?;
    let base_lef = g.path("prepare_inputs", "cells.lef");
    let mut macro_lefs = Vec::new();
    // Manual bodies are merged at streamout, independently of inferred SRAM generation.
    let cell_gds = g.assets.cell_gds.clone();
    let mut gds_files = Vec::new();
    let mut cdl_files = Vec::new();
    for (index, m) in macros.values_mut().enumerate() {
        let output = dir.join(&m.name);
        fs::create_dir(&output)?;
        let spec = output.join("spec.toml");
        storage::write(
            &spec,
            m.spec(g.design.pdk).as_bytes(),
            bounds.max_text_bytes,
        )?;
        let ws = work.join(format!("workspace-{}", index + 1));
        let ws_arg = ws.display().to_string();
        let init = invoke(vec!["init".into(), "--workspace".into(), ws_arg.clone()])?;
        checked_command(&init, "rustsram init", "rev0")?;
        let mut compile_args = Vec::new();
        if g.device != rusteda_compute::device::DeviceChoice::Auto {
            compile_args.push("--device".into());
            compile_args.push(g.device.name().into());
        }
        compile_args.extend([
            "compile".into(),
            "--workspace".into(),
            ws_arg,
            "--base-rev".into(),
            "rev0".into(),
            "--spec".into(),
            spec.display().to_string(),
            "--pdk-root".into(),
            g.assets.root.display().to_string(),
        ]);
        let compiled = invoke(compile_args)?;
        checked_command(&compiled, "rustsram compile", "rev1")?;
        if compiled["base_rev"] != "rev0" || compiled["macro"] != m.name {
            return Err(error(format!("compile receipt did not name {}", m.name)));
        }
        let revision = ws
            .join("revisions/rev0001")
            .join(format!("views-{}", m.name));
        for (key, ext) in [
            ("lef", "lef"),
            ("gds", "gds"),
            ("cdl", "cdl"),
            ("verilog", "v"),
        ] {
            let filename = format!("{}.{ext}", m.name);
            if compiled["views"][key] != filename {
                return Err(error(format!("unexpected {key} view for {}", m.name)));
            }
            copy(
                &revision.join(&filename),
                &output.join(&filename),
                bounds.max_file_bytes,
            )?;
        }
        let lef_path = output.join(format!("{}.lef", m.name));
        let lef_source = read_text(&lef_path, bounds)?;
        let parsed_lef = checks::lef::parse(&lef_source, bounds)?;
        let cell = parsed_lef
            .masters
            .get(&m.name)
            .ok_or_else(|| error("missing compiled LEF master"))?;
        m.size_um = cell
            .size
            .ok_or_else(|| error("compiled LEF lacks a size"))?;
        let signal_pins = ["CLK", "CE", "WE"].into_iter().map(str::to_owned).chain(
            m.buses()
                .flat_map(|(name, width)| (0..width).map(move |bit| format!("{name}[{bit}]"))),
        );
        for pin in signal_pins {
            if !cell.pins.iter().any(|entry| entry.name == pin) {
                return Err(error(format!("compiled LEF lacks {}.{pin}", m.name)));
            }
        }
        macro_lefs.push(lef::single_supply_component(&lef_source, &m.name, bounds)?);
        gds_files.push((m.name.clone(), output.join(format!("{}.gds", m.name))));
        cdl_files.push((m.name.clone(), output.join(format!("{}.cdl", m.name))));
    }
    if macros.is_empty() {
        copy(&cell_gds, &work.join("cells.gds"), bounds.max_file_bytes)?;
        copy(&base_lef, &work.join("cells.lef"), bounds.max_text_bytes)?;
        copy(
            &g.path(SYNTHESIS, "mapped.v"),
            &work.join("mapped.v"),
            bounds.max_text_bytes,
        )?;
        storage::write(&dir.join("cells.cdl"), b".END\n", bounds.max_text_bytes)?;
    } else {
        let raw = read_text(&g.path(SYNTHESIS, "raw.v"), bounds)?;
        let bindings = macros
            .values()
            .flat_map(|m| {
                m.instances
                    .iter()
                    .map(|instance| (instance.as_str(), (m.name.as_str(), m.mask)))
            })
            .collect();
        let scl = g.design.scl();
        let cell = format!("{scl}__or2_1");
        let gate = match g.design.pdk {
            Pdk::Ihp => ("sg13g2_or2_1", "A", "B", "X"),
            Pdk::Sky130 => (cell.as_str(), "A", "B", "X"),
            Pdk::Gf180 => (cell.as_str(), "A1", "A2", "Z"),
        };
        let bound = checks::bind_sram_ports(&raw, &bindings, gate, bounds)?;
        let mapped = checks::sanitize(
            &bound,
            bounds,
            &g.profile.buffer,
            &g.profile.high,
            &g.profile.low,
            &g.macros.analog,
        )?;
        storage::write(
            &work.join("mapped.v"),
            mapped.as_bytes(),
            bounds.max_text_bytes,
        )?;
        let mut lef_texts = Vec::with_capacity(1 + macro_lefs.len());
        lef_texts.push(read_text(&base_lef, bounds)?);
        lef_texts.extend(macro_lefs);
        let merged_lef = profiles::combine_lef_texts(&lef_texts, bounds)?;
        storage::write(
            &work.join("cells.lef"),
            merged_lef.as_bytes(),
            bounds.max_text_bytes,
        )?;
        gds::bundle(&cell_gds, &gds_files, &work.join("cells.gds"), bounds)?;
        cdl::bundle(&cdl_files, &dir.join("cells.cdl"), bounds)?;
        liberty::write(g, &macros, &dir)?;
    }
    let inventory: Vec<_> = macros.values().collect();
    if g.design.pdk == Pdk::Ihp {
        let path = work.join("tech.lef");
        if inventory.is_empty() {
            copy(&g.assets.tech_lef, &path, bounds.max_text_bytes)?;
        } else {
            write_ihp_tech_lef(&g.assets.tech_lef, &path, bounds)?;
        }
    }
    storage::json(
        &work.join("inventory.json"),
        &inventory,
        bounds.max_text_bytes,
    )?;
    Ok(json!({
        "manifest_format": FORMAT,
        "macro_instances": inventory.iter().map(|m| m.instances.len()).sum::<usize>(),
        "macro_masters": inventory.len(),
        "characterization_mode": if inventory.is_empty() { "none" } else { "conservative_estimate" },
        "macros": inventory,
    }))
}

fn write_ihp_tech_lef(source: &Path, output: &Path, bounds: &ResourceLimits) -> Result<()> {
    let tech = read_text(source, bounds)?;
    let (body, end) = tech
        .rsplit_once("END LIBRARY")
        .ok_or_else(|| error("IHP tech LEF lacks END LIBRARY"))?;
    // RustSRAM's vertical Metal4 PG rails are 200 nm wide. Use the
    // manufacturer's Via4 cut with 5 nm side and 50 nm end enclosure
    // (the SRAM kit's Metal4 rule), and a horizontal Metal5 landing.
    let lef = format!(
        "{body}\nVIA {IHP_SUPPLY_VIA}\n  RESISTANCE 20.00 ;\n  LAYER Metal4 ;\n\
         \x20 RECT -0.100 -0.145 0.100 0.145 ;\n  LAYER Via4 ;\n\
         \x20 RECT -0.095 -0.095 0.095 0.095 ;\n  LAYER Metal5 ;\n\
         \x20 RECT -0.145 -0.100 0.145 0.100 ;\nEND {IHP_SUPPLY_VIA}\nEND LIBRARY{end}"
    );
    storage::write(output, lef.as_bytes(), bounds.max_text_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory(name: &str) -> Value {
        let pins: Vec<_> = [
            ("clk", 1), ("en", 1), ("we", 1), ("wmask", 8), ("addr", 6), ("din", 8), ("dout", 8),
        ]
        .into_iter()
        .map(|(pin, width)| json!({
            "name": pin, "width": width, "direction": if pin == "dout" { "output" } else { "input" },
        }))
        .collect();
        json!({
            "cell_name":"rustsram_1p_64x8", "instance_path":name, "kind":"1p", "depth":64,
            "width":8, "bits":512, "read_policy":"no_change", "has_write_mask":false,
            "mask_granularity":8, "pins":pins,
        })
    }

    fn parse(rows: Vec<Value>) -> Result<BTreeMap<String, Macro>> {
        let manifest = json!({"format":FORMAT, "macros":rows});
        catalog(
            &serde_json::to_vec(&manifest).unwrap(),
            &ResourceLimits::default(),
        )
    }

    #[test]
    fn inferred_interface_is_checked_and_geometries_share_a_compiled_view() {
        assert!(parse(vec![]).unwrap().is_empty());
        let mut masked = memory("u1.mem");
        masked["has_write_mask"] = json!(true);
        masked["mask_granularity"] = json!(1);
        let result = parse(vec![memory("u0.mem"), masked]).unwrap();
        let m = &result["rustsram_1p_64x8"];
        assert_eq!(m.instances, ["u0.mem", "u1.mem"]);
        assert_eq!(m.column_mux, 4);
        assert_eq!(m.bus_ranges()["MASK"], [7, 0]);
        for (pdk, name) in [
            (Pdk::Ihp, "ihp-sg13g2"),
            (Pdk::Sky130, "sky130hd"),
            (Pdk::Gf180, "gf180mcu-7t5v0"),
        ] {
            let spec = m.spec(pdk);
            assert!(spec.contains(&format!("pdk = \"{name}\"")));
            assert!(spec.contains("words = 64\nwidth = 8\nports = \"1rw\""));
            assert!(spec.contains("write_mask = \"bit\""));
        }
        let mut wrong_width = memory("mem");
        wrong_width["pins"][4]["width"] = json!(10);
        assert!(parse(vec![wrong_width]).is_err());
        assert!(parse(vec![memory("mem"), memory("mem")]).is_err());
    }

    #[test]
    fn rejects_read_during_write_that_the_physical_port_cannot_reproduce() {
        let mut row = memory("mem");
        row["read_policy"] = json!("read_first");
        assert_eq!(parse(vec![row.clone()]).unwrap_err().code, "DESIGN_SRAM");
        row["read_policy"] = json!("write_first");
        assert!(parse(vec![row.clone()]).is_ok());
        row["has_write_mask"] = json!(true);
        row["mask_granularity"] = json!(1);
        assert!(parse(vec![row]).is_err());
    }
}
