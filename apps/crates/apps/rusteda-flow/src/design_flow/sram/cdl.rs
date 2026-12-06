// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use crate::{
    design::{ResourceLimits, read_text},
    error::Result,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub(super) fn bundle(
    macros: &[(String, PathBuf)],
    output: &Path,
    bounds: &ResourceLimits,
) -> Result<()> {
    let mut cdl = String::new();
    for (index, (top, path)) in macros.iter().enumerate() {
        let source = read_text(path, bounds)?;
        let mut names = BTreeMap::new();
        for line in source.lines() {
            let mut words = line.split_whitespace();
            if words
                .next()
                .is_some_and(|word| word.eq_ignore_ascii_case(".subckt"))
            {
                let name = words
                    .next()
                    .ok_or_else(|| super::error("missing CDL subcircuit name"))?;
                let rewritten = if name == *top {
                    name.to_owned()
                } else {
                    format!("rusteda_sram_{index}_{}", names.len())
                };
                if names.insert(name.to_ascii_lowercase(), rewritten).is_some() {
                    return Err(super::error(format!("duplicate CDL subcircuit {name}")));
                }
            }
        }
        if !names.contains_key(&top.to_ascii_lowercase()) {
            return Err(super::error(format!("missing CDL definition of {top}")));
        }
        append(&mut cdl, &source, top, &names, bounds)?;
    }
    cdl.push_str(".END\n");
    super::storage::write(output, cdl.as_bytes(), bounds.max_text_bytes)
}

fn bus_port(port: &str) -> Option<(&str, u32)> {
    let (open, close) = if port.ends_with(']') {
        ('[', ']')
    } else if port.ends_with('>') {
        ('<', '>')
    } else {
        return None;
    };
    let (prefix, digits) = port.strip_suffix(close)?.rsplit_once(open)?;
    if prefix.is_empty() || digits.is_empty() {
        return None;
    }
    Some((prefix, digits.parse().ok()?))
}

/// Align the top-level SRAM subcircuit's bus port order with Verilog's `[MSB:0]`
/// bus ranges so RustLVS binds named Verilog vector connections to the matching
/// CDL bit indices rather than reversing LSB-first subcircuit headers.
fn rewrite_top_subckt(statement: &str, top: &str) -> Result<String> {
    let mut tokens = statement.split_whitespace().filter(|&word| word != "+");
    let keyword = tokens
        .next()
        .ok_or_else(|| super::error("empty CDL .SUBCKT statement"))?;
    let _name = tokens
        .next()
        .ok_or_else(|| super::error("missing CDL .SUBCKT name"))?;
    let mut raw_ports = Vec::new();
    let mut params = Vec::new();
    let mut in_params = false;
    for token in tokens {
        if in_params || token.contains('=') || token.eq_ignore_ascii_case("params:") {
            in_params = true;
            params.push(token);
        } else {
            raw_ports.push(token);
        }
    }
    let mut groups: BTreeMap<String, Vec<(u32, &str)>> = BTreeMap::new();
    for &port in &raw_ports {
        if let Some((prefix, idx)) = bus_port(port) {
            groups
                .entry(prefix.to_ascii_uppercase())
                .or_default()
                .push((idx, port));
        }
    }
    for bits in groups.values_mut() {
        bits.sort_unstable_by_key(|bit| std::cmp::Reverse(bit.0));
    }
    let mut ordered = Vec::with_capacity(raw_ports.len());
    let mut emitted_groups = std::collections::BTreeSet::new();
    for &port in &raw_ports {
        if let Some((prefix, _)) = bus_port(port) {
            let key = prefix.to_ascii_uppercase();
            if emitted_groups.insert(key.clone()) {
                ordered.extend(groups[&key].iter().map(|&(_, bit)| bit));
            }
        } else {
            ordered.push(port);
        }
    }
    let mut out = format!("{keyword} {top}");
    let mut col = 0usize;
    for token in ordered.into_iter().chain(params) {
        if col == 8 {
            out.push_str("\n+");
            col = 0;
        }
        out.push(' ');
        out.push_str(token);
        col += 1;
    }
    out.push('\n');
    Ok(out)
}

fn append(
    cdl: &mut String,
    source: &str,
    top: &str,
    names: &BTreeMap<String, String>,
    bounds: &ResourceLimits,
) -> Result<()> {
    // The RustSRAM views are standalone. Keep the public subcircuit names and
    // rename private definitions and references, including continued X cards.
    let mut lines = source.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        let mut statement = line.to_owned();
        while let Some(rest) = lines.next_if(|line| line.trim_start().starts_with('+')) {
            statement.push_str(rest);
        }
        let mut words = statement.split_whitespace();
        let keyword = words.next().unwrap_or_default();
        let lower_kw = keyword.to_ascii_lowercase();
        let target = match lower_kw.as_str() {
            ".end" => continue,
            ".include" | ".inc" => return Err(super::error("compiled SRAM CDL is not standalone")),
            ".subckt" | ".ends" => words.next(),
            _ if keyword.starts_with(['X', 'x']) => words
                .take_while(|word| !word.contains('=') && !word.eq_ignore_ascii_case("params:"))
                .filter(|&word| word != "+")
                .last(),
            _ => None,
        };
        if let Some(target) = target {
            if lower_kw == ".subckt" && target.eq_ignore_ascii_case(top) {
                cdl.push_str(&rewrite_top_subckt(&statement, top)?);
            } else {
                if keyword.starts_with(['X', 'x']) && target.eq_ignore_ascii_case(top) {
                    return Err(super::error(format!(
                        "compiled SRAM CDL recursively instantiates top subcircuit {top}"
                    )));
                }
                let replacement = names.get(&target.to_ascii_lowercase()).ok_or_else(|| {
                    super::error(format!(
                        "compiled SRAM CDL refers to missing subcircuit {target}"
                    ))
                })?;
                let start = target.as_ptr() as usize - statement.as_ptr() as usize;
                let stop = start + target.len();
                cdl.push_str(&statement[..start]);
                cdl.push_str(replacement);
                cdl.push_str(&statement[stop..]);
            }
        } else {
            cdl.push_str(&statement);
        }
        if cdl.len() as u64 > bounds.max_text_bytes {
            return Err(super::error("combined SRAM CDL exceeds the text budget"));
        }
    }
    cdl.push('\n');
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_reorders_top_bus_ports_msb_first_without_touching_private_subckts() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("macro.cdl");
        let output = dir.path().join("cells.cdl");
        std::fs::write(
            &input,
            ".SUBCKT helper A[0] A[1] Y VDD VSS\n\
             MN0 Y A[0] VSS VSS nmos w=1u l=0.13u\n\
             .ENDS helper\n\
             .SUBCKT rustsram_1p_4x2 VDD VSS CLK ADDR[0] ADDR[1]\n\
             + DIN[0] DIN[1] DOUT[0] DOUT[1] MASK[0] MASK[1]\n\
             Xu0 ADDR[0] ADDR[1] DOUT[0] VDD VSS helper\n\
             .ENDS rustsram_1p_4x2\n\
             .END\n",
        )
        .unwrap();
        bundle(
            &[("rustsram_1p_4x2".into(), input)],
            &output,
            &ResourceLimits::default(),
        )
        .unwrap();
        let text = std::fs::read_to_string(&output).unwrap();
        assert!(text.contains(".SUBCKT rusteda_sram_0_0 A[0] A[1] Y VDD VSS"));
        assert!(text.contains(
            ".SUBCKT rustsram_1p_4x2 VDD VSS CLK ADDR[1] ADDR[0] DIN[1] DIN[0] DOUT[1]\n\
             + DOUT[0] MASK[1] MASK[0]\n"
        ));
        assert!(text.contains("Xu0 ADDR[0] ADDR[1] DOUT[0] VDD VSS rusteda_sram_0_0"));
    }
}
