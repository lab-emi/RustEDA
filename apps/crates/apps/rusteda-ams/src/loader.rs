// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

//! Analog SPICE/OSDI/PDK and digital Verilog/Liberty/SDF loaders for `rusteda-ams`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use rustsim_engine::{Annotation, ResourceLimits as SimLimits, compile as compile_digital};
use rustsim_ir::verilog::{Design, Reader};
use rustsim_ir::{Bit, Error as SimIrError, Library, Value, parse_liberty};
use rustsim_sdf::Corner;
use rustspice_core::{ResourceLimits as SpiceLimits, compile_netlist, parse_netlist_source_at};
use rustspice_solver::{IntegrationMethod, TranOptions};

use crate::config::{AmsError, AmsRunConfig, RunOverrides, resolve_path};

pub(crate) fn build_tran_options(
    config: &AmsRunConfig,
    crossing_tol_fs: u64,
) -> Result<TranOptions, AmsError> {
    let method = match config.analog.method.as_deref() {
        None => IntegrationMethod::Trapezoidal,
        Some(m) if m.eq_ignore_ascii_case("trapezoidal") || m.eq_ignore_ascii_case("trap") => {
            IntegrationMethod::Trapezoidal
        }
        Some(m) if m.eq_ignore_ascii_case("bdf2") || m.eq_ignore_ascii_case("gear") => {
            IntegrationMethod::Bdf2
        }
        Some(m) if m.eq_ignore_ascii_case("bdf1") || m.eq_ignore_ascii_case("euler") => {
            IntegrationMethod::Bdf1
        }
        Some(other) => {
            return Err(AmsError::invalid_input(format!(
                "unsupported analog.method `{other}` (expected trapezoidal, bdf2, or bdf1)"
            )));
        }
    };
    let tight = crossing_tol_fs <= 100;
    let defaults = TranOptions::default();
    Ok(TranOptions {
        method,
        reltol: config
            .analog
            .reltol
            .unwrap_or(if tight { 1e-7 } else { 1e-4 }),
        vntol: config
            .analog
            .vntol
            .unwrap_or(if tight { 1e-10 } else { 1e-7 }),
        trtol: config.analog.trtol.unwrap_or(if tight { 1.0 } else { 3.0 }),
        ..defaults
    })
}

pub(crate) fn load_analog_topology(
    config: &AmsRunConfig,
    config_dir: &Path,
    overrides: &RunOverrides,
) -> Result<(std::path::PathBuf, rustspice_core::CompiledTopology), AmsError> {
    let netlist_path = resolve_path(config_dir, &config.analog.netlist);
    let raw_src = fs::read_to_string(&netlist_path).map_err(|e| {
        AmsError::io(format!(
            "cannot read analog netlist `{}`: {e}",
            netlist_path.display()
        ))
    })?;

    let mut merged_params = config.analog.params.clone();
    for (k, v) in &overrides.params {
        merged_params.insert(k.clone(), v.clone());
    }
    let mut prelude_cards: Vec<String> = Vec::new();
    if let Some(ref pdk) = config.analog.pdk {
        prelude_cards.extend(discover_pdk_prelude_cards(
            pdk,
            config.analog.corner.as_deref(),
        ));
    }
    for inc in &config.analog.includes {
        let abs = resolve_path(config_dir, inc);
        prelude_cards.push(format!(".include \"{}\"", abs.display()));
    }
    let patched_src = inject_prelude_and_params(&raw_src, &prelude_cards, &merged_params);

    let osdi_paths: Vec<std::path::PathBuf> = config
        .analog
        .osdi
        .iter()
        .map(|p| resolve_path(config_dir, p))
        .collect();
    let limits = SpiceLimits::default();
    let netlist = parse_netlist_source_at(&patched_src, &netlist_path, &limits, &osdi_paths)
        .map_err(|e| AmsError::analog(e.to_string()))?;
    netlist
        .validate_finite()
        .map_err(|e| AmsError::analog(e.to_string()))?;
    let topo = compile_netlist(&netlist).map_err(|e| AmsError::analog(e.to_string()))?;
    Ok((netlist_path, topo))
}

/// Insert optional `.lib`/`.include` cards right after the SPICE title line and `.param K=V`
/// overrides strictly before `.end` so they override deck defaults cleanly.
pub(crate) fn inject_prelude_and_params(
    src: &str,
    prelude_cards: &[String],
    params: &BTreeMap<String, String>,
) -> String {
    if prelude_cards.is_empty() && params.is_empty() {
        return src.to_string();
    }
    let mut param_line = String::new();
    if !params.is_empty() {
        param_line.push_str(".param");
        for (k, v) in params {
            param_line.push(' ');
            param_line.push_str(k);
            param_line.push('=');
            param_line.push_str(v);
        }
    }
    let mut out =
        String::with_capacity(src.len() + param_line.len() + prelude_cards.len() * 64 + 32);
    let mut inserted_params = false;
    let mut lines = src.lines();
    if let Some(title) = lines.next() {
        out.push_str(title);
        out.push('\n');
    } else {
        out.push_str("* rusteda-ams\n");
    }
    for card in prelude_cards {
        out.push_str(card);
        out.push('\n');
    }
    for line in lines {
        if !inserted_params && !param_line.is_empty() && line.trim().eq_ignore_ascii_case(".end") {
            out.push_str(&param_line);
            out.push('\n');
            inserted_params = true;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !inserted_params && !param_line.is_empty() {
        out.push_str(&param_line);
        out.push('\n');
    }
    out
}

/// Discover a PDK's ngspice compact-model corner library from environment variables (`PDK_ROOT`,
/// `IHP_PDK_ROOT`, `HOME/pdks`) without hardcoding any machine-specific absolute path.
fn sorted_subdirs(dir: &Path) -> Vec<std::path::PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<std::path::PathBuf> = entries
        .filter_map(|e| e.ok().map(|de| de.path()))
        .filter(|p| p.is_dir())
        .collect();
    out.sort();
    out
}

pub(crate) fn discover_pdk_prelude_cards(pdk: &str, corner: Option<&str>) -> Vec<String> {
    let mut roots: Vec<std::path::PathBuf> = Vec::new();
    for env_key in [
        "PDK_ROOT",
        "IHP_PDK_ROOT",
        "SKY130_PDK_ROOT",
        "GF180_PDK_ROOT",
    ] {
        if let Ok(v) = std::env::var(env_key)
            && !v.is_empty()
        {
            roots.push(std::path::PathBuf::from(v));
        }
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        roots.push(std::path::PathBuf::from(home).join("pdks"));
    }
    discover_pdk_prelude_cards_in(&roots, pdk, corner)
}

pub(crate) fn discover_pdk_prelude_cards_in(
    roots: &[std::path::PathBuf],
    pdk: &str,
    corner: Option<&str>,
) -> Vec<String> {
    let corner_norm = corner.unwrap_or("tt").to_ascii_lowercase();
    let pdk_low = pdk.to_ascii_lowercase();
    if pdk_low.contains("ihp") || pdk_low.contains("sg13g2") {
        let section = match corner_norm.as_str() {
            "ff" => "mos_ff",
            "ss" => "mos_ss",
            "sf" => "mos_sf",
            "fs" => "mos_fs",
            _ => "mos_tt",
        };
        let rels = [
            "ihp-sg13g2/libs.tech/ngspice/models/cornerMOSlv.lib",
            "IHP-Open-PDK/ihp-sg13g2/libs.tech/ngspice/models/cornerMOSlv.lib",
            "libs.tech/ngspice/models/cornerMOSlv.lib",
        ];
        for root in roots {
            for rel in rels {
                let cand = root.join(rel);
                if cand.is_file() {
                    return vec![format!(".lib \"{}\" {section}", cand.display())];
                }
            }
            for rev_dir in sorted_subdirs(&root.join("ihp-open-pdk")) {
                for sub in [
                    "root/ihp-sg13g2/libs.tech/ngspice/models/cornerMOSlv.lib",
                    "ihp-sg13g2/libs.tech/ngspice/models/cornerMOSlv.lib",
                ] {
                    let cand = rev_dir.join(sub);
                    if cand.is_file() {
                        return vec![format!(".lib \"{}\" {section}", cand.display())];
                    }
                }
            }
        }
    } else if pdk_low.contains("sky130") {
        let rels = [
            "sky130A/libs.tech/ngspice/sky130.lib.spice",
            "libs.tech/ngspice/sky130.lib.spice",
        ];
        for root in roots {
            for rel in rels {
                let cand = root.join(rel);
                if cand.is_file() {
                    return vec![
                        format!(".lib \"{}\" {corner_norm}", cand.display()),
                        ".options scale=1u".to_string(),
                    ];
                }
            }
            for rev_dir in sorted_subdirs(&root.join("sky130")) {
                for ver_dir in sorted_subdirs(&rev_dir.join("root/ciel/sky130/versions")) {
                    let cand = ver_dir.join("sky130A/libs.tech/ngspice/sky130.lib.spice");
                    if cand.is_file() {
                        return vec![
                            format!(".lib \"{}\" {corner_norm}", cand.display()),
                            ".options scale=1u".to_string(),
                        ];
                    }
                }
            }
        }
    } else if pdk_low.contains("gf180") {
        let section = match corner_norm.as_str() {
            "ff" => "ff",
            "ss" => "ss",
            "sf" => "sf",
            "fs" => "fs",
            _ => "typical",
        };
        let dirs = [
            "gf180mcuD/libs.tech/ngspice",
            "gf180mcuC/libs.tech/ngspice",
            "libs.tech/ngspice",
        ];
        for root in roots {
            for rel in dirs {
                let dir = root.join(rel);
                let lib = dir.join("sm141064.spice");
                let design = dir.join("design.spice");
                if lib.is_file() && design.is_file() {
                    return vec![
                        format!(".include \"{}\"", design.display()),
                        format!(".lib \"{}\" {section}", lib.display()),
                    ];
                }
            }
            for rev_dir in sorted_subdirs(&root.join("gf180mcu")) {
                let dir = rev_dir.join("root/share/pdk/gf180mcuD/libs.tech/ngspice");
                let lib = dir.join("sm141064.spice");
                let design = dir.join("design.spice");
                if lib.is_file() && design.is_file() {
                    return vec![
                        format!(".include \"{}\"", design.display()),
                        format!(".lib \"{}\" {section}", lib.display()),
                    ];
                }
            }
        }
    }
    Vec::new()
}

pub(crate) fn load_digital_simulation(
    config: &AmsRunConfig,
    config_dir: &Path,
    threads: usize,
) -> Result<rustsim_engine::Simulation, AmsError> {
    let mut design = Design::default();
    let mut reader = Reader {
        defines: config.digital.defines.clone(),
    };
    let include_dirs: Vec<std::path::PathBuf> = config
        .digital
        .includes
        .iter()
        .map(|p| resolve_path(config_dir, p))
        .collect();

    for src in &config.digital.sources {
        let path = resolve_path(config_dir, src);
        let text = fs::read_to_string(&path).map_err(|e| {
            AmsError::io(format!(
                "cannot read Verilog source `{}`: {e}",
                path.display()
            ))
        })?;
        reader
            .read_with(&text, &mut design, |inc| {
                if let Some(parent) = path.parent() {
                    let cand = parent.join(inc);
                    if cand.is_file() {
                        return fs::read_to_string(&cand)
                            .map_err(|e| SimIrError::input(format!("{}: {e}", cand.display())));
                    }
                }
                for dir in &include_dirs {
                    let cand = dir.join(inc);
                    if cand.is_file() {
                        return fs::read_to_string(&cand)
                            .map_err(|e| SimIrError::input(format!("{}: {e}", cand.display())));
                    }
                }
                Err(SimIrError::input(format!("include not found: {inc}")))
            })
            .map_err(|e| AmsError::digital(format!("{}: {e}", path.display())))?;
    }

    let mut library = Library::new();
    for lib_rel in &config.digital.libs {
        let path = resolve_path(config_dir, lib_rel);
        let text = fs::read_to_string(&path)
            .map_err(|e| AmsError::io(format!("cannot read Liberty `{}`: {e}", path.display())))?;
        let parsed = parse_liberty(&text)
            .map_err(|e| AmsError::digital(format!("{}: {e}", path.display())))?;
        library.extend(parsed);
    }

    let corner = match config.digital.sdf_corner.as_deref() {
        None | Some("typ") => Corner::Typ,
        Some("min") => Corner::Min,
        Some("max") => Corner::Max,
        Some(other) => {
            return Err(AmsError::invalid_input(format!(
                "unknown sdf_corner `{other}` (expected min, typ, or max)"
            )));
        }
    };

    let mut annotations = Vec::new();
    if let Some(ref sdf_rel) = config.digital.sdf {
        let sdf_path = resolve_path(config_dir, sdf_rel);
        let sdf_text = fs::read_to_string(&sdf_path)
            .map_err(|e| AmsError::io(format!("cannot read SDF `{}`: {e}", sdf_path.display())))?;
        let sdf = rustsim_sdf::parse(&sdf_text)
            .map_err(|e| AmsError::digital(format!("{}: {e}", sdf_path.display())))?;
        let scope: Vec<String> = config
            .digital
            .sdf_scope
            .as_deref()
            .map(|s| {
                s.split(['.', '/'])
                    .filter(|seg| !seg.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        annotations.push(Annotation { sdf, scope, corner });
    }

    let mut sim = compile_digital(
        &design,
        &library,
        &config.digital.top,
        &annotations,
        corner,
        SimLimits::default(),
    )
    .map_err(|e| AmsError::digital(e.to_string()))?;
    sim.set_threads(threads);
    Ok(sim)
}

pub(crate) fn parse_digital_value(raw: &str, width: usize) -> Result<Value, AmsError> {
    let trimmed = raw.trim();
    if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        let v = u64::from_str_radix(hex, 16)
            .map_err(|_| AmsError::invalid_input(format!("invalid hex digital value `{raw}`")))?;
        return Ok(Value::from_u64(width, v));
    }
    if trimmed
        .bytes()
        .all(|b| matches!(b, b'0' | b'1' | b'x' | b'X' | b'z' | b'Z' | b'_'))
        && (trimmed.len() == width || trimmed.chars().any(|c| matches!(c, 'x' | 'X' | 'z' | 'Z')))
    {
        let clean: String = trimmed
            .chars()
            .filter(|&c| c != '_')
            .map(|c| c.to_ascii_lowercase())
            .collect();
        let padded = if clean.len() < width {
            let pad = match clean.chars().next() {
                Some('x') => 'x',
                Some('z') => 'z',
                _ => '0',
            };
            format!("{}{clean}", pad.to_string().repeat(width - clean.len()))
        } else if clean.len() > width {
            clean[clean.len() - width..].to_string()
        } else {
            clean
        };
        let mut val = Value::fill(width, Bit::Zero);
        for (idx, ch) in padded.chars().rev().enumerate() {
            let bit = match ch {
                '0' => Bit::Zero,
                '1' => Bit::One,
                'x' => Bit::X,
                'z' => Bit::Z,
                _ => {
                    return Err(AmsError::invalid_input(format!(
                        "invalid 4-state digit `{ch}` in `{raw}`"
                    )));
                }
            };
            val.set_bit(idx, bit);
        }
        return Ok(val);
    }
    let v = trimmed
        .parse::<u64>()
        .map_err(|_| AmsError::invalid_input(format!("invalid digital value `{raw}`")))?;
    Ok(Value::from_u64(width, v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_versioned_prelude_cards_for_all_three_pdks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();

        let ihp = root.join("ihp-open-pdk/rev1/root/ihp-sg13g2/libs.tech/ngspice/models");
        fs::create_dir_all(&ihp).unwrap();
        fs::write(ihp.join("cornerMOSlv.lib"), "* ihp\n").unwrap();

        let sky = root.join("sky130/rev1/root/ciel/sky130/versions/v1/sky130A/libs.tech/ngspice");
        fs::create_dir_all(&sky).unwrap();
        fs::write(sky.join("sky130.lib.spice"), "* sky\n").unwrap();

        let gf = root.join("gf180mcu/rev1/root/share/pdk/gf180mcuD/libs.tech/ngspice");
        fs::create_dir_all(&gf).unwrap();
        fs::write(gf.join("design.spice"), "* gf design\n").unwrap();
        fs::write(gf.join("sm141064.spice"), "* gf mos\n").unwrap();

        let roots = [root.to_path_buf()];
        let c_ihp = discover_pdk_prelude_cards_in(&roots, "ihp-sg13g2", Some("ss"));
        assert_eq!(c_ihp.len(), 1);
        assert!(c_ihp[0].ends_with(" mos_ss"));

        let c_sky = discover_pdk_prelude_cards_in(&roots, "sky130A", Some("tt"));
        assert_eq!(c_sky.len(), 2);
        assert!(c_sky[0].ends_with(" tt"));
        assert_eq!(c_sky[1], ".options scale=1u");

        let c_gf = discover_pdk_prelude_cards_in(&roots, "gf180mcuD", Some("tt"));
        assert_eq!(c_gf.len(), 2);
        assert!(c_gf[0].contains("design.spice"));
        assert!(c_gf[1].ends_with(" typical"));
    }

    #[test]
    fn injects_prelude_after_title_and_params_before_end() {
        let src = "* Title line\nR1 a 0 1k\n.end\n";
        let prelude = vec![".lib \"a.lib\" tt".to_string()];
        let params = BTreeMap::from([("VIN".to_string(), "0.6".to_string())]);
        let patched = inject_prelude_and_params(src, &prelude, &params);
        let lines: Vec<&str> = patched.lines().collect();
        assert_eq!(lines[0], "* Title line");
        assert_eq!(lines[1], ".lib \"a.lib\" tt");
        assert!(lines.contains(&".param VIN=0.6"));
        assert_eq!(*lines.last().unwrap(), ".end");
    }

    #[test]
    fn parses_hex_decimal_and_four_state_digital_values() {
        assert_eq!(
            parse_digital_value("0xA5", 8).unwrap().binary_digits(),
            "10100101"
        );
        assert_eq!(
            parse_digital_value("1x0z", 4).unwrap().binary_digits(),
            "1x0z"
        );
        assert_eq!(parse_digital_value("z", 4).unwrap().binary_digits(), "zzzz");
        assert_eq!(
            parse_digital_value("42", 6).unwrap().binary_digits(),
            "101010"
        );
        assert!(parse_digital_value("not_a_num", 4).is_err());
    }
}
