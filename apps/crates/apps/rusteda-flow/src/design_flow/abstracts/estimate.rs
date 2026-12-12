// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{Estimate, Estimator, MAX_BYTES, design, invalid, read_bytes, status, storage, views};
use crate::{design::Pdk, error::Result};
use rusteda_ams_contract::{
    AbstractObs, AbstractPin, AbstractSource, AreaEstimatorInfo, MACRO_ABSTRACT_SCHEMA,
    MacroAbstractDoc, MacroInterface, MacroTimingStub, PinTimingStub, canonical_sha256,
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs};

/// Integer DBU from the nominal technology LEFs, standard-cell sites and
/// RustROAD macro_supply profiles. Routing tracks here are on metal 3.
pub(super) struct Tech {
    pub dbu: i64,
    site: [i64; 2],
    pub pitch: i64,
    offset: i64,
    pub layers: &'static [&'static str],
    pg: usize,
    pg_pitch: i64,
    pg_offset: i64,
    pub boundary: [u16; 2],
    pub labels: [[u16; 2]; 2],
    rails: [&'static str; 2],
    device_um2: f64,
    pcell: PcellRules,
}
#[derive(Clone, Copy)]
struct PcellRules {
    poly_min_um: f64,
    cont_um: f64,
    cont_poly_um: f64,
    act_enc_cont_um: f64,
    gate_ext_um: f64,
    well_enc_um: f64,
    rhigh_ohm_sq: f64,
    r_min_w_um: f64,
    cmim_ff_um2: f64,
    cap_enc_um: f64,
}
impl Tech {
    pub fn new(pdk: Pdk) -> Self {
        match pdk {
            Pdk::Ihp => Self {
                dbu: 1000,
                site: [480, 3780],
                pitch: 420,
                offset: 0,
                layers: &[
                    "Metal1",
                    "Metal2",
                    "Metal3",
                    "Metal4",
                    "Metal5",
                    "TopMetal1",
                    "TopMetal2",
                ],
                pg: 3,
                // West-facing PG slots use the Y pitch of Metal4 (480 x 420).
                pg_pitch: 420,
                pg_offset: 0,
                boundary: [189, 4],
                labels: [[30, 25], [50, 25]],
                rails: ["VDD", "VSS"],
                device_um2: 12.0,
                pcell: PcellRules {
                    poly_min_um: 0.13,
                    cont_um: 0.16,
                    cont_poly_um: 0.11,
                    act_enc_cont_um: 0.07,
                    gate_ext_um: 0.18,
                    well_enc_um: 0.31,
                    rhigh_ohm_sq: 1360.0,
                    r_min_w_um: 0.50,
                    cmim_ff_um2: 1.5,
                    cap_enc_um: 0.60,
                },
            },
            Pdk::Sky130 => Self {
                dbu: 1000,
                site: [460, 2720],
                pitch: 680,
                offset: 340,
                layers: &["met1", "met2", "met3", "met4", "met5"],
                pg: 3,
                pg_pitch: 920,
                pg_offset: 460,
                boundary: [235, 4],
                labels: [[70, 5], [71, 5]],
                rails: ["VPWR", "VGND"],
                device_um2: 15.0,
                pcell: PcellRules {
                    poly_min_um: 0.15,
                    cont_um: 0.17,
                    cont_poly_um: 0.11,
                    act_enc_cont_um: 0.06,
                    gate_ext_um: 0.13,
                    well_enc_um: 0.18,
                    rhigh_ohm_sq: 319.8,
                    r_min_w_um: 0.35,
                    cmim_ff_um2: 2.0,
                    cap_enc_um: 0.50,
                },
            },
            Pdk::Gf180 => Self {
                dbu: 2000,
                site: [1120, 7840],
                pitch: 1120,
                offset: 0,
                layers: &["Metal1", "Metal2", "Metal3", "Metal4", "Metal5"],
                pg: 2,
                pg_pitch: 1120,
                pg_offset: 0,
                boundary: [0, 0],
                labels: [[42, 10], [42, 10]],
                rails: ["VDD", "VSS"],
                device_um2: 24.0,
                pcell: PcellRules {
                    poly_min_um: 0.28,
                    cont_um: 0.22,
                    cont_poly_um: 0.15,
                    act_enc_cont_um: 0.07,
                    gate_ext_um: 0.22,
                    well_enc_um: 0.43,
                    rhigh_ohm_sq: 1000.0,
                    r_min_w_um: 0.80,
                    cmim_ff_um2: 1.5,
                    cap_enc_um: 0.80,
                },
            },
        }
    }
}

fn parse_si_f64(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return n.is_finite().then_some(n);
    }
    let s = v.as_str()?.trim();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    let (num_str, scale) = if let Some(rest) = lower.strip_suffix("meg") {
        (rest, 1e6)
    } else if let Some(rest) = lower.strip_suffix("ff") {
        (rest, 1e-15)
    } else if let Some(rest) = lower.strip_suffix("pf") {
        (rest, 1e-12)
    } else if let Some(rest) = lower.strip_suffix("nf") {
        (rest, 1e-9)
    } else if let Some(rest) = lower.strip_suffix("um") {
        (rest, 1e-6)
    } else if let Some(rest) = lower.strip_suffix("nm") {
        (rest, 1e-9)
    } else {
        match lower.as_bytes().last().copied() {
            Some(b'f') => (&lower[..lower.len() - 1], 1e-15),
            Some(b'p') => (&lower[..lower.len() - 1], 1e-12),
            Some(b'n') => (&lower[..lower.len() - 1], 1e-9),
            Some(b'u') => (&lower[..lower.len() - 1], 1e-6),
            Some(b'm') => (&lower[..lower.len() - 1], 1e-3),
            Some(b'k') => (&lower[..lower.len() - 1], 1e3),
            Some(b'g') => (&lower[..lower.len() - 1], 1e9),
            _ => (lower.as_str(), 1.0),
        }
    };
    let n: f64 = num_str.trim().parse().ok()?;
    let val = n * scale;
    val.is_finite().then_some(val)
}

fn param_f64(device: &Value, keys: &[&str]) -> Option<f64> {
    for &k in keys {
        if let Some(v) = device.get(k).and_then(parse_si_f64) {
            return Some(v);
        }
        if let Some(v) = device
            .get("params")
            .and_then(|p| p.get(k))
            .and_then(parse_si_f64)
        {
            return Some(v);
        }
    }
    None
}

fn pcell_device_area_um2(device: &Value, tech: &Tech) -> Result<f64> {
    if let Some(explicit) = device.get("area_um2").and_then(Value::as_f64) {
        if !explicit.is_finite() || explicit <= 0.0 {
            return Err(invalid("nonpositive device area_um2"));
        }
        let mult = param_f64(device, &["m", "count"]).unwrap_or(1.0).max(1.0);
        return Ok(explicit * mult);
    }
    let sym = device
        .get("symbol")
        .or_else(|| device.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let r = &tech.pcell;
    let mult = param_f64(device, &["m", "count"]).unwrap_or(1.0);
    if !mult.is_finite() || mult <= 0.0 {
        return Err(invalid("nonpositive device multiplicity"));
    }
    if sym.contains("mos") || sym.contains("fet") || param_f64(device, &["w", "W"]).is_some() {
        let w_m = param_f64(device, &["w", "W"]).unwrap_or(2.0e-6);
        let l_m = param_f64(device, &["l", "L"]).unwrap_or(r.poly_min_um * 1e-6);
        let nf = param_f64(device, &["nf", "ng", "NF", "NG"])
            .unwrap_or(1.0)
            .max(1.0);
        let w_um = (w_m * 1e6).max(0.2);
        let l_um = (l_m * 1e6).max(r.poly_min_um);
        let finger_w = (w_um / nf).max(0.2);
        let pitch_um = l_um + r.cont_um + 2.0 * r.cont_poly_um;
        let bbox_w = (nf + 2.0) * pitch_um + 2.0 * r.act_enc_cont_um + 2.0 * r.well_enc_um;
        let bbox_h = finger_w + 2.0 * r.gate_ext_um + 2.0 * r.well_enc_um;
        return Ok(bbox_w * bbox_h * mult);
    }
    if sym.contains("res") || sym.contains("rhigh") || param_f64(device, &["r", "R"]).is_some() {
        let res_ohm = param_f64(device, &["r", "R", "value"]).unwrap_or(10_000.0);
        let squares = (res_ohm / r.rhigh_ohm_sq).max(1.0);
        let total_len_um = squares * r.r_min_w_um;
        let max_strip_um = 12.0;
        let strips = (total_len_um / max_strip_um).ceil().max(1.0);
        let strip_len = (total_len_um / strips).max(1.0) + 1.0;
        let strip_w = strips * (r.r_min_w_um + 0.6) + 0.6;
        return Ok(strip_len * strip_w * mult);
    }
    if sym.contains("cap") || sym.contains("mim") || param_f64(device, &["c", "C"]).is_some() {
        let cap_f = param_f64(device, &["c", "C", "value"]).unwrap_or(100.0e-15);
        let plate_um2 = ((cap_f * 1e15) / r.cmim_ff_um2).max(1.0);
        let side = plate_um2.sqrt() + 2.0 * r.cap_enc_um;
        return Ok(side * side * mult);
    }
    Ok(tech.device_um2 * mult)
}

fn dimension(um: f64, dbu: i64, step: i64) -> Result<i64> {
    if !um.is_finite() || !(0.0..=100_000.0).contains(&um) {
        return Err(invalid("invalid micron dimension"));
    }
    Ok(((um * dbu as f64 / step as f64).ceil() as i64) * step)
}
fn size(
    args: &Estimate,
    spec: &Value,
    tech: &Tech,
    pins: usize,
) -> Result<([i64; 2], AreaEstimatorInfo)> {
    if !(0.1..=100.0).contains(&args.k_route) {
        return Err(invalid("k-route must be in 0.1..=100"));
    }
    let explicit = if let Some(text) = &args.size_um {
        let (w, h) = text
            .split_once(['x', 'X'])
            .ok_or_else(|| invalid("size must be WIDTHxHEIGHT"))?;
        Some([
            w.parse().map_err(|_| invalid("invalid width"))?,
            h.parse().map_err(|_| invalid("invalid height"))?,
        ])
    } else if let Some(size) = spec.get("size_um") {
        Some(serde_json::from_value::<[f64; 2]>(size.clone())?)
    } else {
        None
    };
    let method = args.estimator.unwrap_or(if explicit.is_some() {
        Estimator::Explicit
    } else {
        Estimator::DensityTable
    });
    let (dims, kind, confidence) = match method {
        Estimator::Explicit => (
            explicit.ok_or_else(|| invalid("explicit estimator requires --size-um or size_um"))?,
            "explicit",
            100,
        ),
        Estimator::DensityTable => {
            // Planning heuristic, deliberately low confidence. A device may
            // supply its own footprint or multiplicity in place of the mean.
            let devices = spec.get("devices").or_else(|| spec.get("instances"));
            let mut area = 0.0;
            if let Some(list) = devices {
                for device in list
                    .as_array()
                    .ok_or_else(|| invalid("expected devices array"))?
                {
                    if device
                        .get("testbench_only")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                    {
                        continue;
                    }
                    let footprint = device.get("area_um2").map_or(Ok(tech.device_um2), |x| {
                        x.as_f64().ok_or_else(|| invalid("invalid area_um2"))
                    })?;
                    let count = device.get("count").map_or(Ok(1), |x| {
                        x.as_u64().ok_or_else(|| invalid("invalid device count"))
                    })?;
                    if footprint <= 0.0 || count == 0 {
                        return Err(invalid("nonpositive device size or count"));
                    }
                    area += footprint * count as f64;
                }
            }
            let edge = (area * args.k_route)
                .sqrt()
                .max(16.0)
                .max((pins as f64 + 4.0) * 2.0 * tech.pitch as f64 / tech.dbu as f64);
            let budget = explicit.unwrap_or([0.0; 2]);
            (
                [edge.max(budget[0]), edge.max(budget[1])],
                "density_table",
                30,
            )
        }
        Estimator::PcellBbox => {
            let devices = spec.get("devices").or_else(|| spec.get("instances"));
            let mut area = 0.0;
            if let Some(list) = devices {
                for device in list
                    .as_array()
                    .ok_or_else(|| invalid("expected devices array"))?
                {
                    if device
                        .get("testbench_only")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                    {
                        continue;
                    }
                    area += pcell_device_area_um2(device, tech)?;
                }
            }
            let edge = (area * args.k_route)
                .sqrt()
                .max(16.0)
                .max((pins as f64 + 4.0) * 2.0 * tech.pitch as f64 / tech.dbu as f64);
            let budget = explicit.unwrap_or([0.0; 2]);
            ([edge.max(budget[0]), edge.max(budget[1])], "pcell_bbox", 75)
        }
    };
    if dims.iter().any(|d| *d <= 0.0) {
        return Err(invalid("empty macro outline"));
    }
    let size = [
        dimension(dims[0], tech.dbu, tech.site[0])?,
        dimension(dims[1], tech.dbu, tech.site[1])?,
    ];
    Ok((
        size,
        AreaEstimatorInfo {
            kind: kind.into(),
            k_route: args.k_route,
            confidence_pct: confidence,
        },
    ))
}

fn port_bit_indices(port: &Value) -> Result<Option<Vec<i64>>> {
    if let Some(shape) = port.get("shape") {
        if shape.as_str() == Some("scalar") {
            return Ok(None);
        }
        let packed = shape.get("packed").or_else(|| {
            (shape.get("kind").and_then(Value::as_str) == Some("packed")).then_some(shape)
        });
        if let Some(obj) = packed {
            let left = obj
                .get("left")
                .and_then(Value::as_i64)
                .ok_or_else(|| invalid("invalid packed shape left bound"))?;
            let right = obj
                .get("right")
                .and_then(Value::as_i64)
                .ok_or_else(|| invalid("invalid packed shape right bound"))?;
            let width = left.abs_diff(right).saturating_add(1);
            if !(1..=1024).contains(&width) {
                return Err(invalid("invalid packed shape width"));
            }
            let bits: Vec<i64> = if left >= right {
                (right..=left).rev().collect()
            } else {
                (left..=right).collect()
            };
            return Ok(Some(bits));
        }
        return Err(invalid("unsupported port shape"));
    }
    let width = port
        .get("bus_width")
        .or_else(|| port.get("width"))
        .map_or(Some(1), Value::as_u64)
        .filter(|n| (1..=1024).contains(n))
        .ok_or_else(|| invalid("invalid bus width"))?;
    if width == 1 {
        Ok(None)
    } else {
        Ok(Some((0..width as i64).rev().collect()))
    }
}

fn is_port_or_bit_name(name: &str) -> bool {
    if design::identifier(name) {
        return true;
    }
    let Some((base, rest)) = name.split_once('[') else {
        return false;
    };
    let Some(idx) = rest.strip_suffix(']') else {
        return false;
    };
    design::identifier(base) && !idx.is_empty() && idx.bytes().all(|b| b.is_ascii_digit())
}

fn ports(spec: &Value, t: &Tech) -> Result<(Vec<AbstractPin>, MacroTimingStub)> {
    let mut list = match spec.get("ports").or_else(|| spec.get("pins")) {
        None => Vec::new(),
        Some(v) => v
            .as_array()
            .ok_or_else(|| invalid("expected an array of ports"))?
            .clone(),
    };
    let mut declared: std::collections::BTreeMap<_, _> = list
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p["name"].as_str().map(|name| (name.to_owned(), i)))
        .collect();
    if let Some(labels) = spec["labels"].as_array() {
        for label in labels {
            let usage = match label["kind"].as_str() {
                Some("supply") => "POWER",
                Some("ground") => "GROUND",
                _ => continue,
            };
            let name = label["name"]
                .as_str()
                .ok_or_else(|| invalid("missing supply label"))?;
            if name == "0" {
                continue;
            }
            if let Some(&i) = declared.get(name) {
                if let Some(kind) = list[i]["use"].as_str()
                    && !kind.eq_ignore_ascii_case(usage)
                {
                    return Err(invalid(format!("conflicting supply label for {name}")));
                }
                list[i]["use"] = json!(usage);
            } else {
                declared.insert(name.to_owned(), list.len());
                list.push(json!({"name":name,"use":usage}));
            }
        }
    }
    let mut pins = Vec::new();
    let mut timing = MacroTimingStub {
        model: "stub".into(),
        ..Default::default()
    };
    let mut names = BTreeSet::new();
    let mut has = [false; 2];
    for (port, implicit) in list
        .into_iter()
        .map(|p| (p, false))
        .chain(t.rails.into_iter().map(|name| (json!({"name":name}), true)))
    {
        let name = port["name"]
            .as_str()
            .filter(|n| is_port_or_bit_name(n))
            .ok_or_else(|| invalid("expected a Verilog port name"))?;
        let dir = port["direction"]
            .as_str()
            .unwrap_or("inout")
            .to_ascii_uppercase();
        let kind = port
            .get("use")
            .or_else(|| port.get("pin_use"))
            .or_else(|| port.get("discipline"))
            .or_else(|| port.get("net_class"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_uppercase();
        let usage = match kind.as_str() {
            "POWER" | "SUPPLY" => "POWER",
            "GROUND" => "GROUND",
            "DIGITAL" | "DIGITAL_SIGNAL" | "LOGIC" | "SIGNAL" | "CLOCK" => "SIGNAL",
            "ANALOG" | "ELECTRICAL" | "ANALOG_SIGNAL" | "ANALOG_SHIELDED" => "ANALOG",
            "" => match name.to_ascii_uppercase().as_str() {
                "VSS" | "AVSS" | "DVSS" | "VGND" | "GND" => "GROUND",
                "VDD" | "AVDD" | "DVDD" | "VPWR" | "VCC" => "POWER",
                _ if dir == "POWER" => "POWER",
                _ => "ANALOG",
            },
            _ => return Err(invalid(format!("unsupported use for {name}"))),
        };
        let supply = matches!(usage, "POWER" | "GROUND");
        if supply {
            let i = usize::from(usage == "GROUND");
            if implicit && has[i] {
                continue;
            }
            has[i] = true;
        }
        let direction = match dir.as_str() {
            _ if supply => "INOUT",
            "INPUT" | "IN" => "INPUT",
            "OUTPUT" | "OUT" => "OUTPUT",
            "INOUT" | "IN_OUT" | "PASSIVE" => "INOUT",
            _ => return Err(invalid(format!("invalid direction for {name}"))),
        };
        let bits = port_bit_indices(&port)?;
        let width = bits.as_ref().map_or(1usize, Vec::len);
        if !names.insert(name.to_owned()) || pins.len() + width > 1024 || (supply && width != 1) {
            return Err(invalid("duplicate port, supply bus or more than 1024 pins"));
        }
        let cap = port
            .get("cap_ff")
            .or_else(|| port.get("capacitance_ff"))
            .map_or(Some(5.0), Value::as_f64)
            .filter(|v| (0.0..=1e9).contains(v))
            .ok_or_else(|| invalid("invalid pin capacitance"))?;
        let pin_names: Vec<String> = match bits {
            None => vec![name.to_owned()],
            Some(indices) => indices
                .into_iter()
                .map(|bit| format!("{name}[{bit}]"))
                .collect(),
        };
        for name in pin_names {
            if !supply {
                timing
                    .pins
                    .insert(name.clone(), PinTimingStub { cap_ff: cap });
            }
            let net_class = match usage {
                "POWER" => "power",
                "GROUND" => "ground",
                "ANALOG" => "analog_signal",
                _ => "digital_signal",
            };
            pins.push(AbstractPin {
                name,
                direction: direction.into(),
                pin_use: usage.into(),
                net_class: net_class.into(),
                layer: t.layers[if supply { t.pg } else { 2 }].into(),
                edge: String::new(),
                rects_dbu: vec![],
                locked: false,
            });
        }
    }
    Ok((pins, timing))
}

fn place(pins: &mut [AbstractPin], t: &Tech, [w, h]: [i64; 2]) -> Result<()> {
    let supply = |p: &AbstractPin| matches!(p.pin_use.as_str(), "POWER" | "GROUND");
    let rails = pins.iter().filter(|p| supply(p)).count() as i64;
    let counts = [pins.len() as i64 - rails, rails];
    let mut next = [0; 2];
    for p in pins {
        let pg = supply(p);
        let i = usize::from(pg);
        next[i] += 1;
        let (pitch, offset, half) = if pg {
            (t.pg_pitch, t.pg_offset, t.dbu)
        } else {
            (t.pitch, t.offset, t.pitch / 2)
        };
        let y = offset + ((h * next[i] / (counts[i] + 1) - offset + pitch / 2) / pitch) * pitch;
        let r = if pg {
            [0, y - half, 2 * half, y + half]
        } else {
            [w - 2 * pitch, y - half, w, y + half]
        };
        if r[1] < 0 || r[3] > h || w < 4 * t.dbu || h / (counts[i] + 1) < 2 * half + pitch {
            return Err(invalid("outline too small for separated boundary pins"));
        }
        p.edge = if pg { "W" } else { "E" }.into();
        p.rects_dbu.push(r);
    }
    Ok(())
}

pub(super) fn run(args: Estimate) -> Result<Value> {
    if !design::identifier(&args.master) {
        return Err(invalid("invalid master name"));
    }
    let pdk: Pdk = args.pdk.into();
    let t = Tech::new(pdk);
    let source = args.schem.as_ref().or(args.spec.as_ref());
    let data: Value = match source {
        Some(p) => serde_json::from_slice(&read_bytes(p, MAX_BYTES)?)?,
        None => json!({}),
    };
    if !data.is_object()
        || (args.schem.is_some()
            && !matches!(
                data["schema"].as_str(),
                Some(
                    "rustschem.sheet.v1"
                        | "rustschem.sheet.v2"
                        | "rusteda.rschem.v1"
                        | "rusteda.rschem.v2"
                )
            ))
    {
        return Err(invalid("expected a v1/v2 sheet or a JSON spec"));
    }
    let spec = data.get("sheet").unwrap_or(&data);
    if !spec.is_object() {
        return Err(invalid("expected a sheet object"));
    }
    if let Some(s) = spec["pdk"].as_str()
        && s != pdk.name()
    {
        return Err(invalid("source PDK differs from requested PDK"));
    }
    let (mut pins, mut timing) = ports(spec, &t)?;
    let (size, estimator) = size(&args, spec, &t, pins.len())?;
    place(&mut pins, &t, size)?;
    let halo = dimension(args.halo_um, t.dbu, t.dbu / 200)?;
    let elec_rev = data["elec_rev"]
        .as_str()
        .or_else(|| data["revs"]["elec_rev"].as_str())
        .or_else(|| data["revision"].as_str())
        .or_else(|| spec["elec_rev"].as_str())
        .or_else(|| spec["revs"]["elec_rev"].as_str())
        .or_else(|| spec["revision"].as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or(canonical_sha256(&data)?);
    let schem = source
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_owned();
    timing.sdc = Some(format!("views/{}.sdc", args.master));
    let interface = MacroInterface {
        size_dbu: size,
        orientations: vec!["N".into(), "FS".into()],
        halo_dbu: [halo; 4],
        pins,
        obs: t.layers[..=t.pg]
            .iter()
            .map(|l| AbstractObs {
                layer: l.to_string(),
                policy: "blanket".into(),
                rects_dbu: vec![],
            })
            .collect(),
        route_through: t.layers[t.pg + 1..].iter().map(|l| l.to_string()).collect(),
        estimator: Some(estimator),
    };
    let mut doc = MacroAbstractDoc {
        schema: MACRO_ABSTRACT_SCHEMA.into(),
        master: args.master,
        pdk: pdk.name().into(),
        dbu_per_um: t.dbu as u32,
        source: AbstractSource {
            schem,
            elec_rev,
            layout: None,
            layout_rev: None,
        },
        interface,
        timing,
        views: Default::default(),
        evidence: Default::default(),
        revs: Default::default(),
    };
    let root = &args.out_dir;
    let path = root.join("abstract.json");
    if path.exists() {
        let old = super::load(&path)?;
        if old.views.gds_real.is_some()
            || old.interface.pins.iter().any(|pin| pin.locked)
            || old.master != doc.master
        {
            return Err(invalid(
                "refusing to replace a different, locked or physical macro",
            ));
        }
    }
    fs::create_dir_all(root.join("views"))?;
    views::logical(root, &mut doc)?;
    views::physical(root, &mut doc)?;
    doc.refresh_revs();
    storage::json(&path, &doc, MAX_BYTES)?;
    status(&path)
}
