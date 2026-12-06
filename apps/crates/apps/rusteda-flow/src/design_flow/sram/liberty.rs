// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{CORNERS, Graph, Macro, error, storage};
use crate::{design::read_text, error::Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::Path,
};

pub(super) fn write(g: &Graph, macros: &BTreeMap<String, Macro>, dir: &Path) -> Result<()> {
    let bounds = &g.limits.resources;
    let widths: BTreeSet<_> = macros
        .values()
        .flat_map(|m| m.buses().map(|(_, width)| width))
        .collect();
    for (corner, scale) in CORNERS.into_iter().zip([1.0, 1.4, 0.8]) {
        let library = read_text(&g.assets.liberty[corner], bounds)?;
        let scalar = |name| {
            library
                .lines()
                .find_map(|line| {
                    let (key, value) = line.split_once(':')?;
                    (key.trim() == name)
                        .then(|| {
                            value
                                .trim()
                                .trim_end_matches(';')
                                .trim()
                                .parse::<f64>()
                                .ok()
                        })
                        .flatten()
                })
                .filter(|value| value.is_finite())
                .ok_or_else(|| error(format!("PDK Liberty lacks {name} for {corner}")))
        };
        let voltage = scalar("nom_voltage")?;
        let temp = scalar("nom_temperature")?;
        let mut lib = format!(
            "/* Flow estimate for uncharacterized SRAMs. Time: ns, load: pF, energy: pJ. */\n\
            library (rusteda_sram_{corner}) {{\n\
            delay_model : table_lookup;\n\
            time_unit : \"1ns\";\nvoltage_unit : \"1V\";\ncurrent_unit : \"1mA\";\n\
            capacitive_load_unit (1, pf);\nleakage_power_unit : \"1nW\";\n\
            nom_process : 1;\nnom_voltage : {voltage};\nnom_temperature : {temp};\n\
            input_threshold_pct_rise : 50;\ninput_threshold_pct_fall : 50;\n\
            output_threshold_pct_rise : 50;\noutput_threshold_pct_fall : 50;\n\
            slew_lower_threshold_pct_rise : 20;\nslew_upper_threshold_pct_rise : 80;\n\
            slew_lower_threshold_pct_fall : 20;\nslew_upper_threshold_pct_fall : 80;\n\
            default_max_transition : 2.0;\n\
            lu_table_template (sram_delay) {{ variable_1 : input_net_transition;\n\
              variable_2 : total_output_net_capacitance; index_1 (\"0.02, 2.0\"); index_2 (\"0.001, 0.25\"); }}\n\
            lu_table_template (sram_constraint) {{ variable_1 : related_pin_transition;\n\
              variable_2 : constrained_pin_transition; index_1 (\"0.02, 2.0\"); index_2 (\"0.02, 2.0\"); }}\n"
        );
        for width in &widths {
            writeln!(lib, "  type (sram_bus_{width}) {{ base_type : array; data_type : bit; bit_width : {width}; bit_from : {}; bit_to : 0; downto : true; }}", width - 1).unwrap();
        }
        let header = lib.clone();
        for m in macros.values() {
            let mut cell = String::new();
            let geometry = f64::from(m.words.ilog2().saturating_sub(6)) * 0.25
                + f64::from(m.width.ilog2().saturating_sub(3)) * 0.15;
            let delay = (2.5 + geometry) * scale;
            let setup = (0.50 + geometry * 0.10) * scale;
            let hold = 0.05 * scale;
            let energy = f64::from(m.words) * f64::from(m.width) * voltage.powi(2) * 0.001;
            let leakage = f64::from(m.words) * f64::from(m.width) * 0.04;
            let [w, h] = m.size_um;
            writeln!(cell, "  cell ({}) {{ is_macro_cell : true; area : {:.6}; cell_leakage_power : {leakage:.6};", m.name, w * h).unwrap();
            writeln!(cell, "    pin (CLK) {{ direction : input; clock : true; capacitance : 0.025; internal_power () {{ rise_power (scalar) {{ values ({energy:.6}); }} fall_power (scalar) {{ values (0); }} }} }}").unwrap();
            for name in ["CE", "WE"] {
                input(&mut cell, name, setup, hold);
            }
            for (name, width) in m.buses() {
                let direction = if name == "DOUT" { "output" } else { "input" };
                writeln!(
                    cell,
                    "    bus ({name}) {{ bus_type : sram_bus_{width}; direction : {direction};"
                )
                .unwrap();
                for bit in (0..width).rev() {
                    let pin = format!("\"{name}[{bit}]\"");
                    if name == "DOUT" {
                        output(&mut cell, &pin, delay, scale);
                    } else {
                        input(&mut cell, &pin, setup, hold);
                    }
                }
                cell.push_str("    }\n");
            }
            cell.push_str("  }\n");
            storage::write(
                &dir.join(&m.name).join(format!("{}-{corner}.lib", m.name)),
                format!("{header}{cell}}}\n").as_bytes(),
                bounds.max_text_bytes,
            )?;
            lib.push_str(&cell);
        }
        lib.push_str("}\n");
        storage::write(
            &dir.join(format!("sram-{corner}.lib")),
            lib.as_bytes(),
            bounds.max_text_bytes,
        )?;
    }
    Ok(())
}

fn input(lib: &mut String, pin: &str, setup: f64, hold: f64) {
    writeln!(
        lib,
        "      pin ({pin}) {{ direction : input; capacitance : 0.015;"
    )
    .unwrap();
    for (kind, margin) in [("setup_rising", setup), ("hold_rising", hold)] {
        writeln!(
            lib,
            "        timing () {{ related_pin : \"CLK\"; timing_type : {kind};"
        )
        .unwrap();
        for transition in ["rise_constraint", "fall_constraint"] {
            writeln!(lib, "          {transition} (sram_constraint) {{ values (\"{margin:.5}, {:.5}\", \"{:.5}, {:.5}\"); }}", margin * 1.3, margin * 1.2, margin * 1.5).unwrap();
        }
        lib.push_str("        }\n");
    }
    lib.push_str("      }\n");
}

fn output(lib: &mut String, pin: &str, delay: f64, scale: f64) {
    writeln!(lib, "      pin ({pin}) {{ direction : output; max_capacitance : 0.25;\n        timing () {{ related_pin : \"CLK\"; timing_type : rising_edge; timing_sense : non_unate;").unwrap();
    for (kind, value) in [
        ("cell_rise", delay),
        ("cell_fall", delay),
        ("rise_transition", scale * 0.35),
        ("fall_transition", scale * 0.35),
    ] {
        writeln!(
            lib,
            "          {kind} (sram_delay) {{ values (\"{value:.5}, {:.5}\", \"{:.5}, {:.5}\"); }}",
            value * 1.4,
            value * 1.25,
            value * 1.6
        )
        .unwrap();
    }
    lib.push_str("        }\n      }\n");
}
