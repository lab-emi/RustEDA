// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{MAX_BYTES, UNTIMED, estimate::Tech, invalid, storage};
use crate::error::Result;
use rusteda_ams_contract::{ArtifactRef, MacroAbstractDoc};
use std::{collections::BTreeMap, path::Path};

fn artifact(root: &Path, path: String, bytes: &[u8]) -> Result<ArtifactRef> {
    storage::write(&root.join(&path), bytes, MAX_BYTES)?;
    Ok(ArtifactRef {
        path,
        sha256: storage::sha(bytes),
    })
}

pub(super) fn sdc(doc: &MacroAbstractDoc) -> String {
    let mut s = String::from("# Planning interface only. No timing arcs or exceptions inferred.\n");
    for p in &doc.interface.pins {
        if p.pin_use == "ANALOG" {
            s.push_str(&format!("# {}: {UNTIMED}\n", p.name));
        }
    }
    s
}

pub(super) fn logical(root: &Path, doc: &mut MacroAbstractDoc) -> Result<()> {
    let name = &doc.master;
    let [w, h] = doc.interface.size_dbu;
    let area = (w * h) as f64 / f64::from(doc.dbu_per_um).powi(2);
    let mut lib = format!(
        "library ({name}_tt) {{\n  delay_model : table_lookup;\n  time_unit : \"1ns\";\n  capacitive_load_unit (1,pf);\n  voltage_unit : \"1V\";\n  current_unit : \"1mA\";\n  define (boundary_status, pin, string);\n  cell ({name}) {{\n    is_macro_cell : true;\n    area : {area};\n"
    );
    let mut ports = BTreeMap::new();
    for p in &doc.interface.pins {
        let dir = p.direction.to_ascii_lowercase();
        let base = p.name.split('[').next().unwrap_or(&p.name);
        let port = ports.entry(base).or_insert((dir.clone(), 0));
        port.1 += 1;
        if matches!(p.pin_use.as_str(), "POWER" | "GROUND") {
            let kind = if p.pin_use == "POWER" {
                "primary_power"
            } else {
                "primary_ground"
            };
            lib.push_str(&format!(
                "    pg_pin ({}) {{ pg_type : {kind}; voltage_name : {}; }}\n",
                p.name, p.name
            ));
            continue;
        }
        let cap = doc.timing.pins[&p.name].cap_ff / 1000.0;
        lib.push_str(&format!(
            "    pin (\"{}\") {{\n      direction : {dir};\n      capacitance : {cap};\n",
            p.name
        ));
        if p.pin_use == "ANALOG" {
            lib.push_str(&format!(
                "      /* {UNTIMED} */\n      boundary_status : \"{UNTIMED}\";\n"
            ));
        }
        lib.push_str("    }\n");
    }
    lib.push_str("  }\n}\n");
    let ports = ports
        .iter()
        .map(|(name, (dir, width))| {
            if *width > 1 {
                format!("  {dir} [{}:0] {name}", width - 1)
            } else {
                format!("  {dir} {name}")
            }
        })
        .collect::<Vec<_>>()
        .join(",\n");
    let v = format!("(* blackbox *) module {name} (\n{ports}\n);\nendmodule\n");
    doc.views.lib.insert(
        "tt".into(),
        artifact(root, format!("views/{name}_tt.lib"), lib.as_bytes())?,
    );
    doc.views.verilog = Some(artifact(root, format!("views/{name}.v"), v.as_bytes())?);
    storage::write(
        &root.join(format!("views/{name}.sdc")),
        sdc(doc).as_bytes(),
        MAX_BYTES,
    )
}

type Rect = [i64; 4];

/// Partition a blanket obstruction into disjoint rectangles around each
/// access window. Clip to the outline, including at the four corners.
fn subtract([x, y, u, v]: Rect, hole: Rect, out: &mut Vec<Rect>) {
    let [a, b, c, d] = [
        x.max(hole[0]),
        y.max(hole[1]),
        u.min(hole[2]),
        v.min(hole[3]),
    ];
    if a >= c || b >= d {
        out.push([x, y, u, v]);
        return;
    }
    for r in [[x, y, a, v], [c, y, u, v], [a, y, c, b], [a, d, c, v]] {
        if r[0] < r[2] && r[1] < r[3] {
            out.push(r);
        }
    }
}

fn lef(doc: &MacroAbstractDoc, t: &Tech) -> Result<String> {
    let [w, h] = doc.interface.size_dbu;
    let um = |x: i64| format!("{:.4}", x as f64 / t.dbu as f64);
    let rectangle = |r: Rect| format!("      RECT {} ;\n", r.map(um).join(" "));
    let name = &doc.master;
    let mut s = format!(
        "VERSION 5.8 ;\nBUSBITCHARS \"[]\" ;\nDIVIDERCHAR \"/\" ;\nMACRO {name}\n  CLASS BLOCK ;\n  ORIGIN 0 0 ;\n  SIZE {} BY {} ;\n  SYMMETRY X Y ;\n",
        um(w),
        um(h)
    );
    let mut holes = Vec::new();
    for p in &doc.interface.pins {
        s.push_str(&format!(
            "  PIN {}\n    DIRECTION {} ;\n    USE {} ;\n    PORT\n      LAYER {} ;\n",
            p.name, p.direction, p.pin_use, p.layer
        ));
        for &r in &p.rects_dbu {
            s.push_str(&rectangle(r));
            let clearance = 2 * t.pitch;
            holes.push([
                r[0] - clearance,
                r[1] - clearance,
                r[2] + clearance,
                r[3] + clearance,
            ]);
        }
        s.push_str(&format!("    END\n  END {}\n", p.name));
    }
    if holes.len() > 4096 {
        return Err(invalid("too many pin shapes"));
    }
    // Clear all obstructed layers at a pin for via stacks and escape routes.
    let mut blocks = vec![[0, 0, w, h]];
    let mut work = 0;
    for hole in holes {
        let mut next = Vec::new();
        work += blocks.len();
        if work > 8_000_000 {
            return Err(invalid("excessive pin cutout work"));
        }
        for r in blocks {
            subtract(r, hole, &mut next);
        }
        blocks = next;
    }
    if !blocks.is_empty() {
        s.push_str("  OBS\n");
        for obs in &doc.interface.obs {
            s.push_str(&format!("    LAYER {} ;\n", obs.layer));
            for &r in &blocks {
                s.push_str(&rectangle(r));
            }
        }
        s.push_str("  END\n");
    }
    s.push_str(&format!("END {name}\nEND LIBRARY\n"));
    Ok(s)
}

pub(super) fn physical(root: &Path, doc: &mut MacroAbstractDoc) -> Result<()> {
    let t = Tech::new(serde_json::from_value(serde_json::Value::String(
        doc.pdk.clone(),
    ))?);
    if i64::from(doc.dbu_per_um) != t.dbu {
        return Err(invalid("macro DBU does not match PDK"));
    }
    let name = &doc.master;
    let lef = lef(doc, &t)?;
    let preview = gds(doc, &t)?;
    doc.views.lef = Some(artifact(root, format!("views/{name}.lef"), lef.as_bytes())?);
    doc.views.gds_preview = Some(artifact(
        root,
        format!("views/{name}_preview.gds"),
        &preview,
    )?);
    Ok(())
}

// Minimal GDSII stream. The boundary and annotations are the only elements.
// No fabricated conductor shapes, polygons on drawing layers or device cells.
fn record(out: &mut Vec<u8>, kind: u16, bytes: &[u8]) {
    let n = bytes.len().next_multiple_of(2);
    out.extend_from_slice(&((4 + n) as u16).to_be_bytes());
    out.extend_from_slice(&kind.to_be_bytes());
    out.extend_from_slice(bytes);
    if n != bytes.len() {
        out.push(0)
    }
}

fn real8(mut x: f64) -> [u8; 8] {
    let mut exponent = 64;
    while x < 1.0 / 16.0 {
        x *= 16.0;
        exponent -= 1;
    }
    let mut b = ((x * (1u64 << 56) as f64).round() as u64).to_be_bytes();
    b[0] = exponent;
    b
}
fn gds(doc: &MacroAbstractDoc, t: &Tech) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut put = |kind, bytes: &[u8]| record(&mut out, kind, bytes);
    let [w, h] = doc.interface.size_dbu;
    // All three reference GDS libraries use a 1 nm stream unit,
    // including GF180 whose LEF/DEF precision is 0.5 nm.
    let scale = t.dbu / 1000;
    let xy = |pts: &[i64]| -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        for &x in pts {
            bytes.extend_from_slice(
                &i32::try_from(x / scale)
                    .map_err(|_| invalid("preview coordinate overflow"))?
                    .to_be_bytes(),
            );
        }
        Ok(bytes)
    };
    put(0x0002, &600u16.to_be_bytes());
    let dates = [2000u16, 1, 1, 0, 0, 0]
        .repeat(2)
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect::<Vec<_>>();
    put(0x0102, &dates);
    put(0x0206, b"VIRTUAL_PREVIEW");
    put(0x0305, &[real8(0.001), real8(1e-9)].concat());
    put(0x0502, &dates);
    put(0x0606, doc.master.as_bytes());
    put(0x0800, &[]);
    put(0x0d02, &t.boundary[0].to_be_bytes());
    put(0x0e02, &t.boundary[1].to_be_bytes());
    put(0x1003, &xy(&[0, 0, w, 0, w, h, 0, h, 0, 0])?);
    put(0x1100, &[]);
    for p in &doc.interface.pins {
        let [layer, kind] = t.labels[usize::from(matches!(p.pin_use.as_str(), "POWER" | "GROUND"))];
        for &[x, y, u, v] in &p.rects_dbu {
            put(0x0c00, &[]);
            put(0x0d02, &layer.to_be_bytes());
            put(0x1602, &kind.to_be_bytes());
            put(0x1003, &xy(&[x.midpoint(u), y.midpoint(v)])?);
            put(0x1906, p.name.as_bytes());
            put(0x1100, &[]);
        }
    }
    put(0x0700, &[]);
    put(0x0400, &[]);
    Ok(out)
}
