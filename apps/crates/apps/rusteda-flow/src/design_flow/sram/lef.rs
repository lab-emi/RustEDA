// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use crate::{design::ResourceLimits, error::Result};
use std::collections::BTreeMap;

/// Keep only the primary connected supply-pin component per layer in the
/// bundled physical LEF and relocate any remaining disjoint internally-strapped
/// stripes into `OBS` on the same layer.
///
/// RustSRAM macros are internally strapped across all PG stripes on lower metal
/// layers inside their GDS (verified by full-chip LVS), whereas RustROAD taps
/// the first eligible macro supply rectangle and models every exposed `PIN`
/// rectangle as an independent top-level PDN polygon during IR analysis.
/// Connected power rings form a single component and remain untouched.
pub(super) fn single_supply_component(
    source: &str,
    macro_name: &str,
    bounds: &ResourceLimits,
) -> Result<String> {
    let lines: Vec<&str> = source.split_inclusive('\n').collect();
    let Some(macro_start) = lines.iter().position(|line| {
        let mut words = line.split_whitespace();
        words
            .next()
            .is_some_and(|w| w.eq_ignore_ascii_case("MACRO"))
            && words.next() == Some(macro_name)
    }) else {
        return Err(super::error(format!(
            "compiled LEF lacks MACRO {macro_name}"
        )));
    };
    let Some(macro_rel_end) = lines[macro_start + 1..].iter().position(|line| {
        let mut words = line.split_whitespace();
        words.next().is_some_and(|w| w.eq_ignore_ascii_case("END"))
            && words.next() == Some(macro_name)
    }) else {
        return Err(super::error(format!("compiled LEF lacks END {macro_name}")));
    };
    let macro_end = macro_start + 1 + macro_rel_end;

    // Pass 1: locate supply pins and decide which RECT lines stay in PIN vs move to OBS.
    let mut drop_lines = vec![false; lines.len()];
    let mut moved_by_layer: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut i = macro_start + 1;
    while i < macro_end {
        let mut words = lines[i].split_whitespace();
        if words.next().is_some_and(|w| w.eq_ignore_ascii_case("PIN"))
            && let Some(pin_name) = words.next()
        {
            let pin_end = lines[i + 1..macro_end]
                .iter()
                .position(|line| {
                    let mut w = line.split_whitespace();
                    w.next().is_some_and(|t| t.eq_ignore_ascii_case("END"))
                        && w.next() == Some(pin_name)
                })
                .map(|rel| i + 1 + rel)
                .ok_or_else(|| super::error(format!("compiled LEF lacks END {pin_name}")))?;
            let is_supply = lines[i + 1..pin_end].iter().any(|line| {
                let mut w = line.split_whitespace();
                w.next().is_some_and(|t| t.eq_ignore_ascii_case("USE"))
                    && w.next().is_some_and(|t| {
                        t.eq_ignore_ascii_case("POWER") || t.eq_ignore_ascii_case("GROUND")
                    })
            });
            if is_supply {
                classify_supply_pin(&lines, i + 1, pin_end, &mut drop_lines, &mut moved_by_layer)?;
            }
            i = pin_end + 1;
            continue;
        }
        i += 1;
    }

    if moved_by_layer.is_empty() {
        return Ok(source.to_owned());
    }

    // Pass 2: drop empty PORT blocks that had all shapes moved, and splice moved
    // rectangles into the macro's OBS block.
    let mut obs_start = None;
    let mut obs_end = None;
    let mut j = macro_start + 1;
    while j < macro_end {
        let first = lines[j].split_whitespace().next().unwrap_or_default();
        if first.eq_ignore_ascii_case("PIN")
            && let Some(pin_name) = lines[j].split_whitespace().nth(1)
            && let Some(rel) = lines[j + 1..macro_end].iter().position(|line| {
                let mut w = line.split_whitespace();
                w.next().is_some_and(|t| t.eq_ignore_ascii_case("END"))
                    && w.next() == Some(pin_name)
            })
        {
            j = j + 1 + rel + 1;
            continue;
        }
        if first.eq_ignore_ascii_case("OBS") {
            obs_start = Some(j);
            obs_end = lines[j + 1..macro_end]
                .iter()
                .position(|line| {
                    let mut w = line.split_whitespace();
                    w.next().is_some_and(|t| t.eq_ignore_ascii_case("END")) && w.next().is_none()
                })
                .map(|rel| j + 1 + rel);
            break;
        }
        j += 1;
    }

    // Drop any PORT ... END inside a supply pin whose geometry lines were all dropped.
    let mut k = macro_start + 1;
    while k < macro_end {
        if lines[k]
            .split_whitespace()
            .next()
            .is_some_and(|w| w.eq_ignore_ascii_case("PORT"))
            && let Some(rel) = lines[k + 1..macro_end].iter().position(|line| {
                let mut w = line.split_whitespace();
                w.next().is_some_and(|t| t.eq_ignore_ascii_case("END")) && w.next().is_none()
            })
        {
            let port_end = k + 1 + rel;
            let had_dropped = drop_lines[k + 1..port_end].iter().any(|&d| d);
            let has_kept_shape = (k + 1..port_end).any(|idx| {
                !drop_lines[idx]
                    && lines[idx].split_whitespace().next().is_some_and(|w| {
                        w.eq_ignore_ascii_case("RECT")
                            || w.eq_ignore_ascii_case("POLYGON")
                            || w.eq_ignore_ascii_case("PATH")
                    })
            });
            if had_dropped && !has_kept_shape {
                for flag in &mut drop_lines[k..=port_end] {
                    *flag = true;
                }
            }
            k = port_end + 1;
            continue;
        }
        k += 1;
    }

    let mut remaining_obs = moved_by_layer;
    let mut out = String::with_capacity(source.len() + 1024);
    for (idx, &line) in lines.iter().enumerate() {
        if drop_lines[idx] {
            continue;
        }
        if Some(idx) == obs_end {
            for (layer, rects) in std::mem::take(&mut remaining_obs) {
                out.push_str(&format!("    LAYER {layer} ;\n"));
                for rect in rects {
                    out.push_str(&format!("      {rect}\n"));
                }
            }
            out.push_str(line);
            continue;
        }
        if obs_start.is_none() && idx == macro_end && !remaining_obs.is_empty() {
            out.push_str("  OBS\n");
            for (layer, rects) in std::mem::take(&mut remaining_obs) {
                out.push_str(&format!("    LAYER {layer} ;\n"));
                for rect in rects {
                    out.push_str(&format!("      {rect}\n"));
                }
            }
            out.push_str("  END\n");
            out.push_str(line);
            continue;
        }
        out.push_str(line);
        if let (Some(os), Some(oe)) = (obs_start, obs_end)
            && idx > os
            && idx < oe
        {
            let mut words = line.split_whitespace();
            if words
                .next()
                .is_some_and(|w| w.eq_ignore_ascii_case("LAYER"))
                && let Some(layer) = words.next()
                && let Some(rects) = remaining_obs.remove(layer)
            {
                for rect in rects {
                    out.push_str(&format!("      {rect}\n"));
                }
            }
        }
        if out.len() as u64 > bounds.max_text_bytes {
            return Err(super::error("normalized SRAM LEF exceeds text budget"));
        }
    }
    Ok(out)
}

fn classify_supply_pin(
    lines: &[&str],
    start: usize,
    end: usize,
    drop_lines: &mut [bool],
    moved_by_layer: &mut BTreeMap<String, Vec<String>>,
) -> Result<()> {
    let mut by_layer: BTreeMap<String, Vec<(usize, [i128; 4], String)>> = BTreeMap::new();
    let mut in_port = false;
    let mut current_layer: Option<String> = None;
    for (idx, &line) in lines.iter().enumerate().take(end).skip(start) {
        let mut words = line.split_whitespace();
        let Some(first) = words.next() else {
            continue;
        };
        if first.eq_ignore_ascii_case("PORT") {
            in_port = true;
            current_layer = None;
        } else if in_port && first.eq_ignore_ascii_case("END") && words.next().is_none() {
            in_port = false;
            current_layer = None;
        } else if in_port && first.eq_ignore_ascii_case("LAYER") {
            current_layer = words.next().map(str::to_owned);
        } else if in_port
            && first.eq_ignore_ascii_case("RECT")
            && let Some(layer) = &current_layer
        {
            let rect = parse_rect_line(line)?;
            by_layer
                .entry(layer.clone())
                .or_default()
                .push((idx, rect, line.trim().to_owned()));
        }
    }

    for (layer, rects) in by_layer {
        if rects.len() <= 1 {
            continue;
        }
        let connected = component_of_first(&rects);
        if connected.iter().all(|&c| c) {
            continue;
        }
        let dest = moved_by_layer.entry(layer).or_default();
        for ((idx, _, raw), keep) in rects.into_iter().zip(connected) {
            if !keep {
                drop_lines[idx] = true;
                dest.push(raw);
            }
        }
    }
    Ok(())
}

fn component_of_first(rects: &[(usize, [i128; 4], String)]) -> Vec<bool> {
    let mut visited = vec![false; rects.len()];
    let mut stack = vec![0usize];
    visited[0] = true;
    while let Some(u) = stack.pop() {
        let a = rects[u].1;
        for (v, item) in rects.iter().enumerate() {
            if !visited[v] && rects_touch(a, item.1) {
                visited[v] = true;
                stack.push(v);
            }
        }
    }
    visited
}

fn rects_touch(a: [i128; 4], b: [i128; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

fn parse_rect_line(line: &str) -> Result<[i128; 4]> {
    let mut tokens = line.split_whitespace();
    let _rect = tokens.next();
    let mut first = tokens
        .next()
        .ok_or_else(|| super::error("malformed LEF RECT in SRAM supply pin"))?;
    if first.eq_ignore_ascii_case("MASK") {
        let _mask_id = tokens.next();
        first = tokens
            .next()
            .ok_or_else(|| super::error("malformed masked LEF RECT in SRAM supply pin"))?;
    }
    let coords = [
        first,
        tokens
            .next()
            .ok_or_else(|| super::error("malformed LEF RECT in SRAM supply pin"))?,
        tokens
            .next()
            .ok_or_else(|| super::error("malformed LEF RECT in SRAM supply pin"))?,
        tokens
            .next()
            .ok_or_else(|| super::error("malformed LEF RECT in SRAM supply pin"))?,
    ];
    let mut parsed = [0i128; 4];
    for (dst, raw) in parsed.iter_mut().zip(coords) {
        *dst = parse_picometers(raw)?;
    }
    Ok([
        parsed[0].min(parsed[2]),
        parsed[1].min(parsed[3]),
        parsed[0].max(parsed[2]),
        parsed[1].max(parsed[3]),
    ])
}

fn parse_picometers(raw: &str) -> Result<i128> {
    let raw = raw.trim();
    let (neg, digits) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw.strip_prefix('+').unwrap_or(raw)),
    };
    let (whole, frac) = digits.split_once('.').unwrap_or((digits, ""));
    if whole.is_empty() && frac.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !frac.bytes().all(|b| b.is_ascii_digit())
        || frac.len() > 6
    {
        return Err(super::error(format!("invalid LEF coordinate {raw:?}")));
    }
    let whole_val = if whole.is_empty() {
        0i128
    } else {
        whole
            .parse::<i128>()
            .map_err(|_| super::error(format!("LEF coordinate overflow {raw:?}")))?
    };
    let mut frac_val = if frac.is_empty() {
        0i128
    } else {
        frac.parse::<i128>()
            .map_err(|_| super::error(format!("LEF coordinate overflow {raw:?}")))?
    };
    for _ in frac.len()..6 {
        frac_val *= 10;
    }
    let total = whole_val
        .checked_mul(1_000_000)
        .and_then(|v| v.checked_add(frac_val))
        .ok_or_else(|| super::error(format!("LEF coordinate overflow {raw:?}")))?;
    Ok(if neg { -total } else { total })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disjoint_supply_stripes_keep_primary_and_move_rest_to_obs() {
        let input = "\
VERSION 5.7 ;
MACRO rustsram_1p_64x8
  CLASS BLOCK ;
  SIZE 121.920 BY 50.820 ;
  PIN VDD
    DIRECTION INOUT ;
    USE POWER ;
    PORT
      LAYER Metal4 ;
        RECT 9.980 1.115 10.180 50.545 ;
        RECT 30.140 1.115 30.340 30.805 ;
        RECT 41.180 1.115 41.380 30.805 ;
    END
  END VDD
  PIN VSS
    DIRECTION INOUT ;
    USE GROUND ;
    PORT
      LAYER Metal4 ;
        RECT 9.500 1.115 9.700 50.545 ;
        RECT 24.380 1.115 24.580 30.805 ;
    END
  END VSS
  OBS
    LAYER Metal4 ;
      RECT 0.000 0.000 121.920 0.875 ;
  END
END rustsram_1p_64x8
END LIBRARY
";
        let out =
            single_supply_component(input, "rustsram_1p_64x8", &ResourceLimits::default()).unwrap();
        let (pins, obs) = out.split_once("  OBS\n").unwrap();
        assert!(pins.contains("RECT 9.980 1.115 10.180 50.545 ;"));
        assert!(pins.contains("RECT 9.500 1.115 9.700 50.545 ;"));
        assert!(!pins.contains("RECT 30.140"));
        assert!(!pins.contains("RECT 41.180"));
        assert!(!pins.contains("RECT 24.380"));
        assert!(obs.contains("RECT 30.140 1.115 30.340 30.805 ;"));
        assert!(obs.contains("RECT 41.180 1.115 41.380 30.805 ;"));
        assert!(obs.contains("RECT 24.380 1.115 24.580 30.805 ;"));
        assert!(obs.contains("RECT 0.000 0.000 121.920 0.875 ;"));
    }

    #[test]
    fn connected_power_ring_stays_intact() {
        let input = "\
VERSION 5.7 ;
MACRO rustsram_ring
  CLASS BLOCK ;
  SIZE 50.000 BY 50.000 ;
  PIN VPWR
    DIRECTION INOUT ;
    USE POWER ;
    PORT
      LAYER met4 ;
        RECT 0.000 0.000 2.000 50.000 ;
        RECT 0.000 48.000 50.000 50.000 ;
        RECT 48.000 0.000 50.000 50.000 ;
        RECT 0.000 0.000 50.000 2.000 ;
    END
  END VPWR
END rustsram_ring
END LIBRARY
";
        let out =
            single_supply_component(input, "rustsram_ring", &ResourceLimits::default()).unwrap();
        assert_eq!(out, input);
    }
}
