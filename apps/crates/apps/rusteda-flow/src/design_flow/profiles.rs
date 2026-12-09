// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use crate::{
    checks::{self, BufferCell, CellPin, lef},
    design::{Design, Pdk, ResourceLimits, read_text, regular},
    error::{Error, Result},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Debug, Serialize)]
pub(super) struct Assets {
    pub root: PathBuf,
    pub tech_lef: PathBuf,
    pub cell_lef: PathBuf,
    pub liberty: BTreeMap<&'static str, PathBuf>,
    pub cell_gds: PathBuf,
    pub cell_cdl: PathBuf,
    pub gds_map: PathBuf,
    pub rc_rules: PathBuf,
    pub magic: PathBuf,
    pub magic_extract: Option<PathBuf>,
}

impl Assets {
    pub fn load(root: PathBuf, pdk: Pdk, scl: &str, cell_cdl: Option<PathBuf>) -> Result<Self> {
        let pdk_file = |name: &str| {
            regular(&root.join(name)).map_err(|error| Error::new("PDK_ASSET", error.message))
        };
        let reference = format!("libs.ref/{scl}");
        let (tech, map, rc, nominal, slow, fast) = match pdk {
            Pdk::Ihp => (
                format!("{reference}/lef/sg13g2_tech.lef"),
                "sg13g2",
                "openrcx/ihp-sg13g2.nom.magic.rules",
                "_typ_1p50V_25C",
                "_slow_1p35V_125C",
                "_fast_1p65V_m40C",
            ),
            Pdk::Sky130 => (
                format!("{reference}/techlef/{scl}__nom.tlef"),
                "sky130A",
                "rules.openrcx.sky130A.nom.calibre",
                "__tt_025C_1v80",
                "__ss_100C_1v60",
                "__ff_n40C_1v95",
            ),
            Pdk::Gf180 => (
                format!("{reference}/techlef/{scl}__nom.tlef"),
                "gf180mcu",
                "rules.openrcx.gf180mcuD.nom",
                "__tt_025C_5v00",
                "__ss_125C_4v50",
                "__ff_n40C_5v50",
            ),
        };
        let liberty = [("tt", nominal), ("ss", slow), ("ff", fast)]
            .into_iter()
            .map(|(corner, file)| {
                let path = root.join(format!("{reference}/lib/{scl}{file}.lib"));
                let path = if path.is_file() {
                    regular(&path)?
                } else {
                    corner_file(&root.join(format!("{reference}/lib")), pdk, corner)?
                };
                Ok((corner, path))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            tech_lef: pdk_file(&tech)?,
            cell_lef: pdk_file(&format!("{reference}/lef/{scl}.lef"))?,
            liberty,
            cell_gds: pdk_file(&format!("{reference}/gds/{scl}.gds"))?,
            cell_cdl: match cell_cdl {
                Some(path) => path,
                None => cell_netlist(&root.join(reference), pdk, scl)?,
            },
            gds_map: pdk_file(&format!("libs.tech/klayout/tech/{map}.map"))?,
            rc_rules: pdk_file(&format!("libs.tech/librelane/{rc}"))?,
            magic: pdk_file(&format!("libs.tech/magic/{}.tech", pdk.name()))?,
            magic_extract: {
                let split = format!("libs.tech/magic/{}-extract.tech", pdk.name());
                if pdk == Pdk::Ihp || root.join(&split).is_file() {
                    Some(pdk_file(&split)?)
                } else {
                    None
                }
            },
            root,
        })
    }

    pub fn inputs(&self) -> impl Iterator<Item = &Path> {
        [
            &self.tech_lef,
            &self.cell_lef,
            &self.cell_gds,
            &self.gds_map,
            &self.rc_rules,
            &self.magic,
        ]
        .into_iter()
        .chain(self.liberty.values())
        .chain(&self.magic_extract)
        .map(PathBuf::as_path)
    }
}

fn cell_netlist(reference: &Path, pdk: Pdk, scl: &str) -> Result<PathBuf> {
    let cdl_first = &["cdl", "spice", "spi", "sp", "cir"];
    let spice_first = &["spice", "spi", "sp", "cir", "cdl"];
    let order = if pdk == Pdk::Sky130 {
        // SkyWater SKY130 CDL omits antenna diode devices inside diode_2 cells
        // while the PDK SPICE library includes the exact extracted devices.
        [
            ("spice", spice_first),
            ("cdl", cdl_first),
            ("lvs", cdl_first),
            ("", cdl_first),
        ]
    } else {
        [
            ("cdl", cdl_first),
            ("spice", spice_first),
            ("lvs", cdl_first),
            ("", cdl_first),
        ]
    };
    for (directory, extensions) in order {
        for extension in extensions {
            let path = reference.join(directory).join(format!("{scl}.{extension}"));
            if path.is_file() {
                return regular(&path).map_err(|error| Error::new("PDK_ASSET", error.message));
            }
        }
    }
    Err(Error::new(
        "PDK_ASSET",
        format!(
            "no standard-cell CDL or SPICE in {}; set cell_cdl",
            reference.display()
        ),
    ))
}

/// Pin the standard-cell netlist and every SPICE include read by RustLVS.
pub(super) fn cell_netlist_inputs(
    root: &Path,
    bounds: &ResourceLimits,
) -> Result<BTreeSet<PathBuf>> {
    let mut inputs = BTreeSet::from([root.to_path_buf()]);
    let mut pending = vec![root.to_path_buf()];
    let mut total_bytes = 0;
    while let Some(path) = pending.pop() {
        let text = read_text(&path, bounds)?;
        total_bytes = super::storage::append_bytes(total_bytes, text.len() as u64, bounds)?;
        let mut lines = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with(['*', ';', '$']))
            .peekable();
        while let Some(line) = lines.next() {
            let (keyword, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            if keyword.eq_ignore_ascii_case(".end") {
                break;
            }
            if !keyword.eq_ignore_ascii_case(".include") && !keyword.eq_ignore_ascii_case(".inc") {
                continue;
            }
            let mut statement = spice_argument(rest).to_owned();
            while let Some(continuation) = lines.next_if(|line| line.starts_with('+')) {
                statement.push(' ');
                statement.push_str(spice_argument(continuation[1..].trim_start()));
            }
            let statement = statement.trim();
            let name = match statement.as_bytes().first() {
                Some(quote @ (b'\'' | b'"')) => statement[1..]
                    .split_once(char::from(*quote))
                    .map(|(name, _)| name),
                Some(_) => statement.split_whitespace().next(),
                None => None,
            };
            let name = name.filter(|name| !name.is_empty()).ok_or_else(|| {
                Error::new(
                    "PDK_ASSET",
                    format!("invalid SPICE include in {}", path.display()),
                )
            })?;
            let include = regular(&path.with_file_name(name))
                .map_err(|error| Error::new("PDK_ASSET", error.message))?;
            if inputs.insert(include.clone()) {
                if inputs.len() > 511 {
                    return Err(Error::new("DESIGN_BUDGET", "too many LVS netlist inputs"));
                }
                pending.push(include);
            }
        }
    }
    Ok(inputs)
}

fn spice_argument(text: &str) -> &str {
    let text = text.trim();
    let mut quote = None;
    for (index, c) in text.char_indices() {
        match (quote, c) {
            (Some(end), c) if c == end => quote = None,
            (None, '\'' | '"') => quote = Some(c),
            (None, ';' | '*' | '$')
                if index == 0 || text.as_bytes()[index - 1].is_ascii_whitespace() =>
            {
                return &text[..index];
            }
            _ => {}
        }
    }
    text
}

fn corner_file(directory: &Path, pdk: Pdk, corner: &str) -> Result<PathBuf> {
    let pattern = match (pdk, corner) {
        (Pdk::Ihp, "tt") => "_typ_",
        (Pdk::Ihp, "ss") => "_slow_",
        (Pdk::Ihp, _) => "_fast_",
        (_, "tt") => "__tt_",
        (_, "ss") => "__ss_",
        _ => "__ff_",
    };
    let entries = std::fs::read_dir(directory)
        .map_err(|e| Error::new("PDK_ASSET", format!("{}: {e}", directory.display())))?;
    let mut candidates = Vec::new();
    for (i, entry) in entries.enumerate() {
        if i >= 4096 {
            return Err(Error::new(
                "PDK_ASSET",
                "Liberty candidate count exceeds discovery limit",
            ));
        }
        let entry = entry?;
        if let Some(name) = entry.file_name().to_str()
            && name.ends_with(".lib")
            && name.contains(pattern)
            && !name.contains("ccs")
        {
            candidates.push(entry.path());
        }
    }
    candidates.sort();
    candidates
        .first()
        .ok_or_else(|| {
            Error::new(
                "PDK_ASSET",
                format!("no {corner} Liberty file in {}", directory.display()),
            )
        })
        .and_then(|path| regular(path))
}

pub(super) struct Technology {
    pub dbu: u32,
    pub grid: f64,
    pub site: String,
    pub size: [f64; 2],
    pub gds_layers: Vec<String>,
}

impl Technology {
    pub fn load(assets: &Assets, profile: &Profile, limits: &ResourceLimits) -> Result<Self> {
        let tech = lef::parse(&read_text(&assets.tech_lef, limits)?, limits)?;
        let cells = lef::parse(&read_text(&assets.cell_lef, limits)?, limits)?;
        let site = cells
            .masters
            .get(&profile.buffer.cell)
            .and_then(|cell| cell.site.clone())
            .ok_or_else(|| {
                Error::new(
                    "PDK_CELL_ROLE",
                    format!("{} has no placement site", profile.buffer.cell),
                )
            })?;
        let size = tech
            .sites
            .get(&site)
            .or_else(|| cells.sites.get(&site))
            .copied()
            .ok_or_else(|| {
                Error::new(
                    "PDK_CELL_ROLE",
                    format!("LEF has no site definition for {site}"),
                )
            })?;
        for (name, pin) in [
            (&profile.high.cell, &profile.high.pin),
            (&profile.low.cell, &profile.low.pin),
            (&profile.buffer.cell, &profile.buffer.input),
            (&profile.buffer.cell, &profile.buffer.output),
        ] {
            if !cells
                .masters
                .get(name)
                .is_some_and(|cell| cell.pins.iter().any(|entry| &entry.name == pin))
            {
                return Err(Error::new(
                    "PDK_CELL_ROLE",
                    format!("LEF is missing {name}/{pin}"),
                ));
            }
        }
        let dbu = tech
            .dbu
            .or(cells.dbu)
            .ok_or_else(|| Error::new("PDK_ASSET", "technology LEF lacks DBU units"))?;
        let grid = tech
            .grid
            .or(cells.grid)
            .filter(|v| *v > 0.0)
            .unwrap_or(1.0 / f64::from(dbu));
        let mut gds_layers = tech.routing_layers;
        gds_layers.extend(
            tech.cut_layers
                .into_iter()
                .filter(|n| profile.cuts.contains(&n.as_str())),
        );
        Ok(Self {
            dbu,
            grid,
            site,
            size,
            gds_layers,
        })
    }
}

pub(super) struct Profile {
    pub buffer: BufferCell,
    pub high: CellPin,
    pub low: CellPin,
    pub ir_tech: &'static str,
    pub voltage: f64,
    pub cuts: &'static [&'static str],
    pub physical: Value,
    pub routing: Value,
    pub io_pitch_um: f64,
}

impl Profile {
    pub fn new(design: &Design, threads: usize, bounds: &ResourceLimits) -> Self {
        match design.pdk {
            Pdk::Ihp => Self::ihp(design, threads, bounds),
            Pdk::Sky130 => Self::sky130(design, threads, bounds),
            Pdk::Gf180 => Self::gf180(design, threads, bounds),
        }
    }

    fn ihp(design: &Design, threads: usize, bounds: &ResourceLimits) -> Self {
        let buffer = buffer("sg13g2_buf_1", "A", "X");
        let high = pin("sg13g2_tiehi", "L_HI");
        let low = pin("sg13g2_tielo", "L_LO");
        let cuts = &["Via1", "Via2", "Via3", "Via4", "TopVia1", "TopVia2"];
        let strap_width = match (design.die_area, design.core_area) {
            (Some(die), Some(core)) if core[0] - die[0] >= 15.0 => 6000,
            _ => 2500,
        };
        let mut physical = json!({
            "power_pin": "VDD", "ground_pin": "VSS", "body_power_pins": ["VDD!"], "body_ground_pins": ["VSS!"],
            "rail_layer": "Metal1", "strap_layer": "Metal2", "via": "Via1_XX", "io_layer": "Metal3",
            "io_width": 300, "io_spacing": 840, "strap_width": strap_width, "strap_spacing": 600,
            "supply_left_inset": 840,
            "filler_cells": ["sg13g2_fill_8", "sg13g2_fill_4", "sg13g2_fill_2", "sg13g2_fill_1"],
            "macro_supply": {"collection_layer": "Metal5", "pin_layer": "Metal4",
                "pin_via": "Via4_XX", "via_stack": ["Via2_XX", "Via3_XX", "Via4_XX"], "wire_width": 1000}
        });
        let allow_spacing = design
            .core_utilization
            .is_none_or(|u| if u <= 1.0 { u <= 0.55 } else { u <= 55.0 });
        if allow_spacing {
            physical["cell_spacing_sites"] = json!(1);
        }
        let mut routing = routing(
            &[
                ("Metal1", 180),
                ("Metal2", 210),
                ("Metal3", 210),
                ("Metal4", 210),
                ("Metal5", 210),
                ("TopMetal1", 1640),
                ("TopMetal2", 2000),
            ],
            &[
                ("Via1_XX", 220),
                ("Via2_XX", 220),
                ("Via3_XX", 220),
                ("Via4_XX", 220),
                ("TopVia1EWNS", 420),
                ("TopVia2EWNS", 1060),
            ],
            "Metal2",
            "Metal2",
            420,
            13440,
            2520,
            bounds,
        );
        if let Some(layers) = routing["layers"].as_array_mut() {
            for layer in layers {
                if matches!(
                    layer["name"].as_str(),
                    Some("Metal2" | "Metal3" | "Metal4" | "Metal5")
                ) {
                    layer["wide_spacing"] =
                        json!({"width": 390, "parallel_run": 1000, "spacing": 240});
                }
            }
        }
        routing["track_router"]["max_routing_layer"] = json!("Metal5");
        routing["track_router"]["global_iterations"] = json!(20);
        routing["track_router"]["capacity_percent"] = json!(80);
        routing["track_router"]["guide_margin"] = json!(1);
        routing["track_router"]["expand_margin"] = json!(4);
        routing["track_router"]["wrong_way_factor"] = json!(6);
        routing["track_router"]["repair_heuristic_weight"] = json!(2);
        routing["track_router"]["qor"]["bend_cost"] = json!(100);
        routing["track_router"]["qor"]["small_net_terminals"] = json!(10);
        routing["track_router"]["qor"]["small_net_weight"] = json!(2);
        routing["limits"]["max_hard_search_expansions"] = json!(40000);
        routing["limits"]["max_target_segments"] = json!(32768);
        routing["limits"]["eager_repair_expansions"] = json!(40000);
        routing["limits"]["eager_repair_max_victims"] = json!(8);
        routing["limits"]["scouts"] = json!({
            "wide_hard_expansions": 60000,
            "soft_expansions": 24000,
            "reuse_expansions": 4000,
            "fast_expansions": 16000,
            "owner_first_expansions": 4000,
            "owner_progress_expansions": 12000,
            "first_pass_expansions": 8000
        });
        routing["track_router"]["tracks"] =
            json!([{"layer":"Metal2","offset":0}, {"layer":"Metal4","offset":0}]);
        let mut physical = physical_roles(
            physical,
            design,
            threads,
            bounds,
            &buffer,
            &high,
            &low,
            "sg13g2_buf_4",
            "CLK",
        );
        physical["max_tie_fanout"] = json!(8);
        physical["clock"]["max_fanout"] = json!(8);
        physical["clock"]["level_cells"] = json!(["sg13g2_buf_4", "sg13g2_buf_8"]);
        physical["placer"]["electrostatic"]["target_density_milli"] = json!(480);
        physical["placer"]["electrostatic"]["pin_density_sites_milli"] = json!(1500);
        Self {
            physical,
            routing,
            buffer,
            high,
            low,
            voltage: 1.5,
            cuts,
            io_pitch_um: 1.14,
            ir_tech: include_str!(
                "../../../../../../modules/RustROAD/fixtures/pdk/ihp-ir-tech.json"
            ),
        }
    }

    fn sky130(design: &Design, threads: usize, bounds: &ResourceLimits) -> Self {
        let scl = design.scl();
        let master = |role: &str| format!("{scl}__{role}");
        let buffer = buffer(master("buf_1"), "A", "X");
        let high = pin(master("conb_1"), "HI");
        let low = pin(master("conb_1"), "LO");
        let cuts = &["mcon", "via", "via2", "via3", "via4"];
        let sky_large = design.die_area.is_some_and(|die| die[2] - die[0] >= 150.0);
        let (tap_gap, tap_phase) = if sky_large {
            (24840, 12420)
        } else {
            (11500, 5520)
        };
        let physical = json!({
            "power_pin":"VPWR", "ground_pin":"VGND", "body_power_pins":["VPB","vccd1"], "body_ground_pins":["VNB","vssd1"],
            "rail_layer":"met1", "strap_layer":"met4", "via":"M1M2_PR",
            "rail_via_stack":["M1M2_PR","M2M3_PR","M3M4_PR"], "io_layer":"met3",
            "io_width":400, "io_spacing":800, "strap_width":1600, "strap_spacing":1000,
            "supply_left_inset":680, "cell_spacing_sites":2,
            "filler_cells":[master("fill_8"),master("fill_4"),master("fill_2"),master("fill_1")],
            "tap":{"cell":master("tapvpwrvgnd_1"),"max_gap":tap_gap,"well_layer":"nwell","substrate_layer":"pwell",
                "pattern":{"kind":"staggered","phase":tap_phase,"unpaired":"both"}},
            "constant_cells":[{"cell":master("conb_1"),"high":["HI"],"low":["LO"]}],
            "macro_supply":{"collection_layer":"met5","pin_layer":"met4","pin_via":"M4M5_PR",
                "via_stack":["M4M5_PR"],"wire_width":1600,"wire_spacing":1600,"nearest_spine":true}
        });
        let clk_cell = if sky_large {
            master("clkbuf_4")
        } else {
            master("clkbuf_1")
        };
        let mut physical = physical_roles(
            physical, design, threads, bounds, &buffer, &high, &low, &clk_cell, "CLK",
        );
        if sky_large {
            physical["clock"]["max_fanout"] = json!(16);
            physical["clock"]["level_cells"] = json!([master("clkbuf_4"), master("clkbuf_8")]);
        } else {
            physical["placer"] = json!({"retarget_isolated":true,"local_detail":true,"electrostatic":{
                "target_density_milli": 500, "max_iterations": 100, "max_evaluations": 256,
                "max_backtracks": 4, "workers":threads.min(4), "spacing_aware_density":true
            }});
        }
        // A conb pin at the top or bottom of a cell may be inaccessible after
        // tie fanout cloning. The qualified rail-fed inverter keeps the route local.
        physical["tie_high"] =
            json!({"cell":master("inv_1"),"pin":"Y","rail_input":{"pin":"A","supply":"ground"}});
        physical["tie_low"] =
            json!({"cell":master("inv_1"),"pin":"Y","rail_input":{"pin":"A","supply":"power"}});
        let mut routing = routing(
            &[
                ("li1", 170),
                ("met1", 140),
                ("met2", 140),
                ("met3", 300),
                ("met4", 300),
                ("met5", 1600),
            ],
            &[
                ("L1M1_PR", 190),
                ("M1M2_PR", 170),
                ("M2M3_PR", 200),
                ("M3M4_PR", 200),
                ("M4M5_PR", 800),
            ],
            "met2",
            "met1",
            680,
            10880,
            if sky_large { 3400 } else { 1360 },
            bounds,
        );
        if let Some(layers) = routing["layers"].as_array_mut() {
            for layer in layers {
                match layer["name"].as_str() {
                    Some("met1" | "met2") => {
                        layer["wide_spacing"] =
                            json!({"width": 3000, "parallel_run": 0, "spacing": 280});
                    }
                    Some("met3" | "met4") => {
                        layer["wide_spacing"] =
                            json!({"width": 3000, "parallel_run": 0, "spacing": 400});
                    }
                    _ => {}
                }
            }
        }
        routing["track_router"]["max_routing_layer"] = json!("met5");
        if sky_large {
            routing["track_router"]["global_iterations"] = json!(20);
            routing["track_router"]["capacity_percent"] = json!(80);
            routing["track_router"]["guide_margin"] = json!(1);
            routing["track_router"]["expand_margin"] = json!(4);
            routing["track_router"]["wrong_way_factor"] = json!(6);
            routing["track_router"]["repair_heuristic_weight"] = json!(2);
            routing["track_router"]["qor"]["bend_cost"] = json!(100);
            routing["track_router"]["qor"]["small_net_terminals"] = json!(10);
            routing["track_router"]["qor"]["small_net_weight"] = json!(2);
            routing["track_router"]["qor"]["net_aware_access"] = json!(false);
            routing["track_router"]["instance_index"] = json!("fine_template_layers");
            routing["track_router"]["qor"]["layer_cost_milli"] = json!({"met5": 1500});
            routing["track_router"]["qor"]["via_cost_milli"] = json!({"met5": 1500});
            routing["limits"]["max_hard_search_expansions"] = json!(40000);
            routing["limits"]["max_active_nodes"] = json!(400000);
            routing["limits"]["max_target_segments"] = json!(65536);
            routing["limits"]["eager_repair_expansions"] = json!(40000);
            routing["limits"]["eager_repair_max_victims"] = json!(8);
            routing["limits"]["scouts"] = json!({
                "wide_hard_expansions": 60000,
                "soft_expansions": 40000,
                "reuse_expansions": 8000,
                "fast_expansions": 24000,
                "owner_first_expansions": 8000,
                "owner_progress_expansions": 24000,
                "first_pass_expansions": 6000
            });
            routing["track_router"]["max_ripups_per_net"] = json!(256);
            routing["track_router"]["max_repair_rounds"] = json!(2000000);
            routing["track_router"]["max_history_entries"] = json!(4000000);
            physical["placer"]["detailed_passes"] = json!(0);
            physical["placer"]["electrostatic"]["target_density_milli"] = json!(400);
            physical["placer"]["electrostatic"]["pin_density_sites_milli"] = json!(2500);
        }
        Self {
            physical,
            routing,
            buffer,
            high,
            low,
            voltage: 1.8,
            cuts,
            io_pitch_um: 1.20,
            ir_tech: include_str!(
                "../../../../../../modules/RustROAD/fixtures/pdk/sky130-ir-tech.json"
            ),
        }
    }

    fn gf180(design: &Design, threads: usize, bounds: &ResourceLimits) -> Self {
        let scl = design.scl();
        let master = |role: &str| format!("{scl}__{role}");
        let buffer = buffer(master("buf_1"), "I", "Z");
        let high = pin(master("tieh"), "Z");
        let low = pin(master("tiel"), "ZN");
        let cuts = &["Via1", "Via2", "Via3", "Via4"];
        let physical = json!({
            "power_pin":"VDD", "ground_pin":"VSS", "body_power_pins":["VNW"], "body_ground_pins":["VPW"],
            "rail_layer":"Metal1", "strap_layer":"Metal5", "via":"Via1_HV",
            "rail_via_stack":["Via1_HV","Via2_VH","Via3_HV","Via4_VV"], "io_layer":"Metal3",
            "io_width":1680, "io_spacing":1680, "strap_width":3200, "strap_spacing":3400,
            "supply_left_inset":5600,
            "filler_cells":[master("fill_64"),master("fill_32"),master("fill_16"),master("fill_8"),
                master("fill_4"),master("fill_2"),master("fill_1")],
            "tap":{"cell":master("filltie"),"max_gap":56000,"well_layer":"Nwell","substrate_layer":"Pwell"},
            "macro_supply":{"collection_layer":"Metal4","pin_layer":"Metal3","pin_via":"Via3_HH",
                "via_stack":["Via4_HV"],"wire_width":2000}
        });
        let mut routing = routing(
            &[
                ("Metal1", 460),
                ("Metal2", 560),
                ("Metal3", 560),
                ("Metal4", 560),
                ("Metal5", 920),
            ],
            &[
                ("Via1_HV", 520),
                ("Via2_HV", 520),
                ("Via3_HV", 520),
                ("Via4_HV", 520),
            ],
            "Metal2",
            "Metal2",
            1120,
            31360,
            6720,
            bounds,
        );
        routing["track_router"]["tracks"] =
            json!([{"layer":"Metal2","offset":560},{"layer":"Metal4","offset":560}]);
        Self {
            physical: physical_roles(
                physical,
                design,
                threads,
                bounds,
                &buffer,
                &high,
                &low,
                &master("clkbuf_1"),
                "CLK",
            ),
            routing,
            buffer,
            high,
            low,
            voltage: 5.0,
            cuts,
            io_pitch_um: 1.68,
            ir_tech: include_str!(
                "../../../../../../modules/RustROAD/fixtures/pdk/gf180-ir-tech.json"
            ),
        }
    }
}

fn pin(cell: impl Into<String>, pin: &str) -> CellPin {
    CellPin {
        cell: cell.into(),
        pin: pin.into(),
    }
}

fn buffer(cell: impl Into<String>, input: &str, output: &str) -> BufferCell {
    BufferCell {
        cell: cell.into(),
        input: input.into(),
        output: output.into(),
    }
}

#[allow(clippy::too_many_arguments)]
fn physical_roles(
    mut physical: Value,
    design: &Design,
    threads: usize,
    bounds: &ResourceLimits,
    buffer: &BufferCell,
    high: &CellPin,
    low: &CellPin,
    clock_buffer: &str,
    clock_pin: &str,
) -> Value {
    physical["power_net"] = json!("VDD");
    physical["ground_net"] = json!("VSS");
    physical["tie_high"] = json!({"cell":high.cell,"pin":high.pin});
    physical["tie_low"] = json!({"cell":low.cell,"pin":low.pin});
    physical["port_buffer"] =
        json!({"cell":buffer.cell,"input_pin":buffer.input,"output_pin":buffer.output});
    physical["alternating_rows"] = json!(true);
    physical["max_tie_fanout"] = json!(1);
    physical["max_added_cells"] = json!(bounds.max_records.min(250_000));
    physical["io_min_area"] = json!(true);
    physical["placer"] = json!({"retarget_isolated":true,"local_detail":true,"optimize_io":true,"detailed_passes":1,"electrostatic":{
        "target_density_milli": 400, "pin_density_sites_milli": 2000, "max_iterations": 90, "max_evaluations": 240,
        "max_backtracks": 4, "workers":threads.clamp(1, 12), "spacing_aware_density":true
    }});
    physical["clock"] = json!({
        "port":"clk","cell":clock_buffer,"input_pin":buffer.input,"output_pin":buffer.output,
        "sink_pin":clock_pin,"extra_sink_pins":["CLKN","CLK_N"],
        "max_fanout":8,"max_buffers": bounds.max_records.min(4096),
        "max_work": 1_000_000, "clustering":"hilbert","seed_from_placement":true
    });
    if design.macros.is_empty()
        && !design.infer_sram
        && let Some(obj) = physical.as_object_mut()
    {
        obj.remove("macro_supply");
    }
    physical
}

#[allow(clippy::too_many_arguments)]
fn routing(
    layers: &[(&str, i64)],
    vias: &[(&str, i64)],
    access: &str,
    minimum: &str,
    grid: i64,
    gcell: i64,
    via_cost: u64,
    bounds: &ResourceLimits,
) -> Value {
    let layers: Vec<_> = layers
        .iter()
        .map(|&(name, spacing)| json!({"name":name,"spacing":spacing}))
        .collect();
    let vias: Vec<_> = vias
        .iter()
        .map(|&(name, spacing)| json!({"name":name,"cut_spacing":spacing}))
        .collect();
    json!({
        "grid_step":grid,"access_layer":access,"layers":layers,"vias":vias,
        "lef_rules":true,"max_skew_ns":1.0,
        "limits": {
            "max_axis":1048576,"max_grid_nodes":128000000,"max_obstacles":8000000,"max_bin_entries":48000000,
            "max_segments":8000000,"max_expansions": bounds.max_route_expansions,
            "max_search_expansions": bounds.max_route_expansions.min(2_000_000),
            "max_comparisons": (bounds.max_route_expansions as u64 * 250).max(1_000_000_000), "max_heap":2000000
        },
        "track_router":{
            "gcell":gcell,"via_cost":via_cost,"memory_mib":bounds.memory_mib,"min_routing_layer":minimum,
            "heuristic_weight":2,"own_pin_index":"layer_ranges","instance_index":"template_layers",
            "area_stacks":true, "qor": {"prim_order":true,"drop_portals":true,"net_aware_access":true,"def_tracks":true,
                "path_aware_access":true,"notch_bridge":true,"strict_wide_cycles":true,"dedupe_vias":true}
        }
    })
}

/// Keep original PDK geometry and macro bodies, with one LEF library header.
pub(super) fn combine_lef(paths: &[PathBuf], limits: &ResourceLimits) -> Result<String> {
    let texts: Vec<_> = paths
        .iter()
        .map(|path| read_text(path, limits))
        .collect::<Result<_>>()?;
    combine_lef_texts(&texts, limits)
}

pub(super) fn combine_lef_texts(texts: &[String], limits: &ResourceLimits) -> Result<String> {
    let mut output = String::new();
    for (i, text) in texts.iter().enumerate() {
        let text = if i == 0 {
            text.as_str()
        } else {
            let first_macro = text
                .lines()
                .find(|line| line.trim_start().starts_with("MACRO "))
                .ok_or_else(|| Error::new("MACRO_LEF", "no MACRO declaration in combined LEF"))?;
            let start = text
                .find(first_macro)
                .ok_or_else(|| Error::new("MACRO_LEF", "could not locate macro declaration"))?;
            &text[start..]
        };
        for line in text.lines() {
            if !line.trim().eq_ignore_ascii_case("END LIBRARY") {
                if (output.len() + line.len() + 1) as u64 > limits.max_text_bytes {
                    return Err(Error::new(
                        "DESIGN_BUDGET",
                        "combined LEF exceeds text budget",
                    ));
                }
                output.push_str(line);
                output.push('\n');
            }
        }
    }
    output.push_str("END LIBRARY\n");
    lef::parse(&output, limits)?;
    Ok(output)
}

pub(super) fn floorplan(
    design: &Design,
    mapped: Option<&str>,
    tech: &Technology,
    profile: &Profile,
    cells: &lef::Lef,
    inferred: &[super::sram::Macro],
    limits: &ResourceLimits,
) -> Result<Value> {
    let (area, pins, instances) = mapped
        .map(|text| checks::netlist_footprint(text, &cells.masters, limits))
        .transpose()?
        .unwrap_or_default();
    let um_to_dbu = |v: f64| (v * f64::from(tech.dbu)).round() as i64;
    let [sw, sh] = tech.size;
    let dbu_sw = um_to_dbu(sw);
    let dbu_sh = um_to_dbu(sh);
    let grid = um_to_dbu(tech.grid).max(1);
    if dbu_sw < 1 || dbu_sh < 1 || dbu_sw % grid != 0 || dbu_sh % grid != 0 {
        return Err(Error::new(
            "FLOORPLAN_SITE",
            "placement site is not on the manufacturing grid",
        ));
    }
    let snap_down = |value: i64, step: i64| value.div_euclid(step) * step;
    let snap_up = |value: i64, step: i64| snap_down(value + step - 1, step);
    let mut placed = BTreeMap::new();
    let mut occupied = Vec::new();
    let mut pin_buses = BTreeMap::new();
    let mut min_right = 0.0_f64;
    let mut min_top = 0.0_f64;
    for m in &design.macros {
        let [w, h] = cells
            .masters
            .get(&m.master)
            .and_then(|c| c.size)
            .ok_or_else(|| Error::new("MACRO_LEF", format!("LEF lacks {}", m.master)))?;
        if !m.pin_buses.is_empty() {
            pin_buses.insert(m.master.clone(), m.pin_buses.clone());
        }
        for (instance, placement) in &m.placements {
            if mapped.is_some() && instances.get(instance) != Some(&m.master) {
                return Err(Error::new(
                    "MACRO_PLACEMENT",
                    format!("mapped instance {instance} is not a {}", m.master),
                ));
            }
            let [x, y] = placement.origin_um;
            occupied.push([x, y, x + w, y + h].map(um_to_dbu));
            min_right = min_right.max(x + w);
            min_top = min_top.max(y + h);
            placed.insert(
                instance.clone(),
                json!({
                    "x":um_to_dbu(x),"y":um_to_dbu(y),"orientation":placement.orientation
                }),
            );
        }
        if !design.macro_place_enabled()
            && let Some(name) = instances.iter().find_map(|(name, master)| {
                (master == &m.master && !m.placements.contains_key(name)).then_some(name)
            })
        {
            return Err(Error::new(
                "MACRO_PLACEMENT",
                format!("macro instance {name} has no placement"),
            ));
        }
    }
    let halo = macro_halo(design.pdk);
    let power_channel = match design.pdk {
        Pdk::Ihp => 4.0,
        Pdk::Sky130 => 8.0,
        Pdk::Gf180 => 14.0,
    };
    let mut macro_width = 0.0_f64;
    let mut macro_height = 0.0_f64;
    let mut macro_area = 0.0_f64;
    let mut automatic = Vec::new();
    let mut overrides = 0;
    let halo_dbu = snap_up(um_to_dbu(halo), grid);
    for m in inferred {
        let [w, h] = m.size_um;
        macro_area += w * h * m.instances.len() as f64;
        pin_buses.insert(m.name.clone(), m.bus_ranges());
        for name in &m.instances {
            if instances.get(name) != Some(&m.name) || placed.contains_key(name) {
                return Err(Error::new(
                    "MACRO_PLACEMENT",
                    format!("mapped instance {name} is not an unplaced {}", m.name),
                ));
            }
            if let Some(placement) = design.sram_placements.get(name) {
                let [x, y] = placement.origin_um;
                let rect = [x, y, x + w, y + h].map(um_to_dbu);
                if rect[0] % grid != 0 || rect[1] % grid != 0 {
                    return Err(Error::new(
                        "MACRO_PLACEMENT",
                        format!("origin of {name} is off the manufacturing grid"),
                    ));
                }
                min_right = min_right.max(x + w + halo);
                min_top = min_top.max(y + h + halo);
                overrides += 1;
                occupied.push(rect);
                placed.insert(
                    name.clone(),
                    json!({
                        "x":rect[0],"y":rect[1],"orientation":placement.orientation,"halo":halo_dbu,
                    }),
                );
            } else {
                macro_width = macro_width.max(w + 2.0 * halo);
                macro_height += h + 2.0 * halo;
                automatic.push((name, m.size_um.map(um_to_dbu)));
            }
        }
    }
    if mapped.is_some() && design.infer_sram && overrides != design.sram_placements.len() {
        return Err(Error::new(
            "MACRO_PLACEMENT",
            "one or more sram_placements entries did not name an inferred macro",
        ));
    }
    if !inferred.is_empty() {
        macro_width += 4.0 * power_channel;
    }
    // Reserve room for tap/tie cells and clock buffers, and room along the
    // perimeter for the number of I/O bits. Core rows are exact site multiples.
    // On SKY130 (`unithd` row height 2.72 um, met1/met2 track pitch 0.34 um),
    // aligning the automatic margin to 3 row heights (8.16 um = 24 * 0.34 um)
    // keeps standard-cell pin windows aligned to the routing track grid.
    let margin = match design.pdk {
        Pdk::Ihp => 8.0,
        Pdk::Sky130 => 8.16,
        Pdk::Gf180 => 14.0,
    };
    let margin_dbu = snap_up(um_to_dbu(margin), grid);
    let edge = ((area - macro_area).max(0.0) * 1.25 / design.utilization())
        .sqrt()
        .max(pins as f64 * profile.io_pitch_um / 2.8)
        .max(sh * 5.0)
        .max(sw * 24.0);
    if !edge.is_finite() || edge > 1_000_000.0 {
        return Err(Error::new(
            "FLOORPLAN_BUDGET",
            "automatic core edge exceeds 1,000,000 µm",
        ));
    }
    let explicit_die = design.die_area.map(|area| area.map(um_to_dbu));
    let core = if let Some(area) = design.core_area {
        area.map(um_to_dbu)
    } else if let Some([lx, ly, ux, uy]) = explicit_die {
        [
            lx + margin_dbu,
            ly + margin_dbu,
            ux - margin_dbu,
            uy - margin_dbu,
        ]
    } else {
        [
            margin_dbu,
            margin_dbu,
            um_to_dbu((edge + macro_width + margin).max(min_right + macro_width + margin)),
            um_to_dbu(
                (edge.max(macro_height + if inferred.is_empty() { sh } else { sh * 4.0 }) + margin)
                    .max(min_top + macro_height + margin),
            ),
        ]
    };
    let [lx, ly, ux, uy] = core;
    let core = [
        snap_up(lx, grid),
        snap_up(ly, grid),
        snap_up(lx, grid) + snap_down(ux - snap_up(lx, grid), dbu_sw),
        snap_up(ly, grid) + snap_down(uy - snap_up(ly, grid), dbu_sh),
    ];
    let die = explicit_die.unwrap_or([
        core[0] - margin_dbu,
        core[1] - margin_dbu,
        core[2] + margin_dbu,
        core[3] + margin_dbu,
    ]);
    let [lx, ly, ux, uy] = core;
    let rows = (uy - ly) / dbu_sh;
    if rows < 1
        || rows as usize > limits.max_rows
        || ux <= lx
        || die[0] > lx
        || die[1] > ly
        || die[2] < ux
        || die[3] < uy
        || die.iter().any(|v| v % grid != 0)
    {
        return Err(Error::new(
            "FLOORPLAN_BOUNDS",
            "die and core bounds must fit the manufacturing grid and contain legal rows",
        ));
    }
    // Keep an unbroken row bridge below the inferred macros and a channel
    // between their halos and the primary supply spines along the left edge.
    let channel_dbu = snap_up(um_to_dbu(power_channel), grid);
    let macro_core = [lx + channel_dbu, ly + dbu_sh * 2, ux, uy];
    for (name, size) in automatic {
        let rect = fit_macro(macro_core, size, halo_dbu, channel_dbu, grid, &occupied).ok_or_else(
            || {
                Error::new(
                    "MACRO_PLACEMENT",
                    format!("insufficient core space for {name} and its halo"),
                )
            },
        )?;
        occupied.push(rect);
        placed.insert(
            name.clone(),
            json!({
                "x":rect[0],"y":rect[1],"orientation":"N","halo":halo_dbu,
            }),
        );
    }
    let rows: Vec<_> = (0..rows)
        .map(|row| json!({"x_start":lx,"x_end":ux,"y":ly + row * dbu_sh}))
        .collect();
    let rect = |[lx, ly, ux, uy]: [i64; 4]| json!({"lx":lx,"ly":ly,"ux":ux,"uy":uy});
    Ok(json!({
        "name":design.top(), "units_per_micron":tech.dbu, "die_area":rect(die), "core_area":rect(core),
        "site":{"name":tech.site,"width":dbu_sw,"height":dbu_sh},
        "rows":rows,"pin_buses":pin_buses,"macro_placements":placed
    }))
}

pub(super) fn macro_halo(pdk: Pdk) -> f64 {
    match pdk {
        Pdk::Ihp | Pdk::Sky130 => 8.0,
        Pdk::Gf180 => 14.0,
    }
}

fn fit_macro(
    [lx, ly, ux, uy]: [i64; 4],
    [width, height]: [i64; 2],
    halo: i64,
    channel: i64,
    grid: i64,
    occupied: &[[i64; 4]],
) -> Option<[i64; 4]> {
    let snap = |value: i64| (value + grid - 1).div_euclid(grid) * grid;
    let gap = 2 * halo + channel;
    let rows: BTreeSet<_> = std::iter::once(ly + halo)
        .chain(occupied.iter().map(|rect| rect[3] + gap))
        .map(snap)
        .filter(|&y| y >= ly + halo && y + height + halo <= uy)
        .collect();
    for y in rows {
        let mut x = snap(lx + halo);
        let mut obstacles: Vec<_> = occupied
            .iter()
            .filter(|rect| y < rect[3] + gap && y + height + gap > rect[1])
            .collect();
        obstacles.sort_unstable_by_key(|rect| rect[0]);
        for rect in obstacles {
            if x + width + gap <= rect[0] {
                break;
            }
            x = x.max(snap(rect[2] + gap));
        }
        if x + width + halo <= ux {
            return Some([x, y, x + width, y + height]);
        }
    }
    None
}
