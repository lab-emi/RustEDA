// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use crate::{
    design::{ResourceLimits, read_bytes},
    error::Result,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

fn records(mut input: &[u8]) -> impl Iterator<Item = Result<&[u8]>> {
    std::iter::from_fn(move || {
        if input.is_empty() {
            return None;
        }
        if let [a, b, _, _, ..] = input {
            let len = usize::from(u16::from_be_bytes([*a, *b]));
            if len >= 4 && len.is_multiple_of(2) && len <= input.len() {
                let (record, rest) = input.split_at(len);
                input = rest;
                return Some(Ok(record));
            }
        }
        input = &[];
        Some(Err(super::error("invalid GDS record in SRAM bundle")))
    })
}

fn name(record: &[u8]) -> Result<&str> {
    let payload = &record[4..];
    let payload = payload.strip_suffix(&[0]).unwrap_or(payload);
    if !(1..=512).contains(&payload.len()) || !payload.iter().all(u8::is_ascii_graphic) {
        return Err(super::error("invalid SRAM GDS structure name"));
    }
    std::str::from_utf8(payload).map_err(|e| super::error(e.to_string()))
}

struct Library<'a> {
    units: &'a [u8],
    start_cells: usize,
    end_cells: usize,
    names: BTreeSet<&'a str>,
}

fn library<'a>(input: &'a [u8], bounds: &ResourceLimits) -> Result<Library<'a>> {
    let mut offset = 0;
    let mut units = &[][..];
    let mut start_cells = 0;
    let mut names = BTreeSet::new();
    let mut cell = None;
    let mut in_cell = false;
    for (index, record) in records(input).enumerate() {
        let record = record?;
        if index >= bounds.max_tokens {
            return Err(super::error("SRAM GDS record budget exceeded"));
        }
        match record[2] {
            3 if units.is_empty() && record.len() == 20 => units = record,
            5 if !in_cell && !units.is_empty() => {
                if start_cells == 0 {
                    start_cells = offset;
                }
                in_cell = true;
            }
            6 if in_cell && cell.is_none() => cell = Some(name(record)?),
            7 if in_cell && cell.is_some() => {
                if !names.insert(cell.take().expect("structure has a name")) {
                    return Err(super::error("duplicate GDS structure in SRAM bundle input"));
                }
                in_cell = false;
            }
            4 if !in_cell
                && !names.is_empty()
                && input[offset + record.len()..].iter().all(|&b| b == 0) =>
            {
                return Ok(Library {
                    units,
                    start_cells,
                    end_cells: offset,
                    names,
                });
            }
            3..=7 => return Err(super::error("malformed GDS library in SRAM bundle")),
            _ => {}
        }
        offset += record.len();
    }
    Err(super::error("incomplete GDS library in SRAM bundle"))
}

fn text_string(record: &[u8]) -> Result<&str> {
    let payload = &record[4..];
    let payload = payload.strip_suffix(&[0]).unwrap_or(payload);
    if payload.len() > 512 || !payload.iter().all(u8::is_ascii) {
        return Err(super::error("invalid SRAM GDS text label"));
    }
    std::str::from_utf8(payload).map_err(|e| super::error(e.to_string()))
}

fn is_supply_label(label: &str) -> bool {
    matches!(
        label.trim().to_ascii_uppercase().as_str(),
        "VDD"
            | "VSS"
            | "VDD!"
            | "VSS!"
            | "VPWR"
            | "VGND"
            | "VPB"
            | "VNB"
            | "VNW"
            | "VPW"
            | "VCCD1"
            | "VSSD1"
    )
}

fn push_string_record(gds: &mut Vec<u8>, header: &[u8], value: &str) -> Result<()> {
    if value.len() > 512 {
        return Err(super::error("SRAM GDS string record exceeds 512 bytes"));
    }
    let size = (4 + value.len().next_multiple_of(2)) as u16;
    gds.extend_from_slice(&size.to_be_bytes());
    gds.extend_from_slice(header);
    gds.extend_from_slice(value.as_bytes());
    if !value.len().is_multiple_of(2) {
        gds.push(0);
    }
    Ok(())
}

pub(super) fn bundle(
    base: &Path,
    macros: &[(String, PathBuf)],
    output: &Path,
    bounds: &ResourceLimits,
) -> Result<()> {
    let bytes = read_bytes(base, bounds.max_file_bytes)?;
    let base = library(&bytes, bounds)?;
    let mut used: BTreeSet<String> = base.names.iter().map(|name| (*name).into()).collect();
    for (top, _) in macros {
        if !used.insert(top.clone()) {
            return Err(super::error(format!(
                "SRAM GDS master {top} already exists"
            )));
        }
    }
    let mut gds = bytes[..base.end_cells].to_vec();
    let mut next = 0;
    for (macro_index, (top, path)) in macros.iter().enumerate() {
        let top = top.as_str();
        let bytes = read_bytes(path, bounds.max_file_bytes)?;
        let macro_ = library(&bytes, bounds)?;
        if macro_.units != base.units || !macro_.names.contains(top) {
            return Err(super::error(format!("GDS units or top differ for {top}")));
        }
        // RustSRAM ships standalone GDS files containing its own versions of
        // library cells. Preserve them in a separate namespace and retain the
        // public macro name, so top-level standard cells keep the PDK geometry.
        // Also namespace non-supply child TEXT labels so lower-level macro
        // pin labels (such as ADDR[0]) cannot claim top-level port names in
        // case-insensitive layout extraction.
        let mut names = BTreeMap::new();
        names.insert(top, top.to_owned());
        for name in macro_.names.into_iter().filter(|&name| name != top) {
            let mut candidate = format!("RustEDA_SRAM_{next}");
            while !used.insert(candidate.clone()) {
                next += 1;
                candidate = format!("RustEDA_SRAM_{next}");
            }
            names.insert(name, candidate);
            next += 1;
        }
        let mut in_text = false;
        for record in records(&bytes[macro_.start_cells..macro_.end_cells]) {
            let record = record?;
            match record[2] {
                12 => {
                    in_text = true;
                    gds.extend_from_slice(record);
                }
                17 => {
                    in_text = false;
                    gds.extend_from_slice(record);
                }
                6 | 18 => {
                    let old = name(record)?;
                    let new = names.get(old).ok_or_else(|| {
                        super::error(format!("{top} refers to missing GDS structure {old}"))
                    })?;
                    push_string_record(&mut gds, &record[2..4], new)?;
                }
                25 if in_text => {
                    let raw = text_string(record)?;
                    if raw.is_empty() || is_supply_label(raw) {
                        gds.extend_from_slice(record);
                    } else {
                        let namespaced = format!("RustEDA_SRAM_L{macro_index}_{raw}");
                        push_string_record(&mut gds, &record[2..4], &namespaced)?;
                    }
                }
                _ => gds.extend_from_slice(record),
            }
            if gds.len() as u64 + 4 > bounds.max_file_bytes {
                return Err(super::error("combined SRAM GDS exceeds the file budget"));
            }
        }
    }
    gds.extend_from_slice(&[0, 4, 4, 0]);
    super::storage::write(output, &gds, bounds.max_file_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(kind: u8, dtype: u8, payload: &[u8]) -> Vec<u8> {
        let len = (4 + payload.len().next_multiple_of(2)) as u16;
        let mut out = Vec::with_capacity(usize::from(len));
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&[kind, dtype]);
        out.extend_from_slice(payload);
        if !payload.len().is_multiple_of(2) {
            out.push(0);
        }
        out
    }

    fn text_el(label: &str) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(rec(12, 0, &[]));
        out.extend(rec(25, 6, label.as_bytes()));
        out.extend(rec(17, 0, &[]));
        out
    }

    fn gds_lib(cells: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(rec(0, 2, &[0, 5])); // HEADER
        out.extend(rec(1, 2, &[0; 24])); // BGNLIB
        out.extend(rec(2, 6, b"LIB")); // LIBNAME
        out.extend(rec(
            3,
            5,
            &[
                0x3e, 0x41, 0x89, 0x37, 0x4b, 0xc6, 0xa7, 0xf0, 0x39, 0x44, 0xb8, 0x2f, 0xa0, 0x9b,
                0x5a, 0x54,
            ],
        )); // UNITS
        for (name, body) in cells {
            out.extend(rec(5, 2, &[0; 24])); // BGNSTR
            out.extend(rec(6, 6, name.as_bytes())); // STRNAME
            out.extend(body);
            out.extend(rec(7, 0, &[])); // ENDSTR
        }
        out.extend(rec(4, 0, &[])); // ENDLIB
        out
    }

    #[test]
    fn bundle_namespaces_signal_text_labels_and_preserves_supply_labels() {
        let dir = tempfile::tempdir().unwrap();
        let base_path = dir.path().join("base.gds");
        let macro_path = dir.path().join("macro.gds");
        let out_path = dir.path().join("out.gds");
        std::fs::write(&base_path, gds_lib(&[("std_inv", text_el("A"))])).unwrap();
        let mut macro_body = Vec::new();
        macro_body.extend(text_el("VDD"));
        macro_body.extend(text_el("VSS"));
        macro_body.extend(text_el("ADDR[0]"));
        macro_body.extend(text_el("CLK"));
        std::fs::write(
            &macro_path,
            gds_lib(&[("subcell", text_el("D")), ("rustsram_1p_64x8", macro_body)]),
        )
        .unwrap();
        bundle(
            &base_path,
            &[("rustsram_1p_64x8".into(), macro_path)],
            &out_path,
            &ResourceLimits::default(),
        )
        .unwrap();
        let merged = std::fs::read(&out_path).unwrap();
        let mut labels = Vec::new();
        for r in records(&merged) {
            let r = r.unwrap();
            if r[2] == 25 {
                labels.push(text_string(r).unwrap().to_owned());
            }
        }
        assert_eq!(
            labels,
            vec![
                "A",
                "RustEDA_SRAM_L0_D",
                "VDD",
                "VSS",
                "RustEDA_SRAM_L0_ADDR[0]",
                "RustEDA_SRAM_L0_CLK",
            ]
        );
    }
}
