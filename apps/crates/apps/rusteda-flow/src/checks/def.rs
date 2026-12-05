// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{
    lef::Cell,
    tokens::{self, Format, Token, at},
};
use crate::{
    design::ResourceLimits,
    error::{Error, Result},
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

type Point = [i64; 2];
type PinPoint = [i128; 2];
// Half-picometer resolution in LEF microns, multiplied by DEF DBU/µm
// at the boundary. All HPWL sums and comparisons remain integral.
const LEF_SCALE: i128 = 1_000_000;
const PIN_SCALE: i128 = 2 * LEF_SCALE;

#[derive(Debug)]
pub(super) struct Component<'a> {
    pub master: &'a str,
    position: Option<Point>,
    orientation: &'a str,
}

#[derive(Debug)]
pub(super) struct Def<'a> {
    pub dbu: u32,
    pub components: BTreeMap<&'a str, Component<'a>>,
    pins: BTreeMap<&'a str, Option<PinPoint>>,
    nets: BTreeMap<&'a str, Net<'a>>,
}

#[derive(Debug)]
struct Net<'a> {
    pins: Vec<(&'a str, &'a str)>,
    length: u128,
    vias: usize,
    paths: usize,
}

#[derive(Debug, Serialize)]
pub(super) struct Wirelength<'a> {
    name: &'a str,
    pin_count: usize,
    pub hpwl_um: f64,
    pub routed_wirelength_um: f64,
    vias: usize,
}

#[derive(Debug, Serialize)]
pub(super) struct WirelengthReport<'a> {
    pub total_hpwl_um: f64,
    pub total_routed_wirelength_um: f64,
    pub total_vias: usize,
    pub routed_nets: usize,
    pub unplaced_terminals: usize,
    pub missing_pin_geometries: usize,
    pub nets: Vec<Wirelength<'a>>,
    pub top_10_longest_nets: Vec<&'a str>,
}

fn invalid(message: impl Into<String>) -> Error {
    Error::new("CHECK_DEF", message)
}

pub(super) fn parse<'a>(
    text: &'a str,
    limits: &ResourceLimits,
    need_nets: bool,
) -> Result<Def<'a>> {
    let tokens = tokens::lex(text, Format::Layout, limits)?;
    let mut def = Def {
        dbu: 0,
        components: BTreeMap::new(),
        pins: BTreeMap::new(),
        nets: BTreeMap::new(),
    };
    let mut seen = BTreeSet::new();
    let mut i = 0;
    let mut ended = false;
    while i < tokens.len() {
        let section = at(&tokens, i);
        match section {
            "UNITS" => {
                if at(&tokens, i + 1) != "DISTANCE"
                    || at(&tokens, i + 2) != "MICRONS"
                    || at(&tokens, i + 4) != ";"
                    || !seen.insert(section)
                {
                    return Err(invalid("expected one UNITS DISTANCE MICRONS declaration"));
                }
                def.dbu = at(&tokens, i + 3)
                    .parse::<u32>()
                    .ok()
                    .filter(|n| (1..=1_000_000).contains(n))
                    .ok_or_else(|| invalid("invalid DEF DBU"))?;
                i += 5;
            }
            "COMPONENTS" | "PINS" | "NETS" | "SPECIALNETS" => {
                if !seen.insert(section) {
                    return Err(invalid(format!("duplicate DEF section {section}")));
                }
                let count: usize = at(&tokens, i + 1)
                    .parse()
                    .map_err(|_| invalid("invalid section count"))?;
                limits.records(count, section)?;
                if at(&tokens, i + 2) != ";" {
                    return Err(invalid("DEF section is missing ';'"));
                }
                i += 3;
                for _ in 0..count {
                    if at(&tokens, i) != "-" {
                        return Err(invalid(format!(
                            "{section} has fewer records than declared"
                        )));
                    }
                    let (record, next) = take_statement(&tokens, i + 1)?;
                    let name = def_name(at(record, 0));
                    if name.is_empty() || matches!(name, "+" | "(" | ")") {
                        return Err(invalid("unnamed DEF record"));
                    }
                    match section {
                        "COMPONENTS" => {
                            let (position, orientation) = placement(record)?;
                            let master = def_name(at(record, 1));
                            if master.is_empty()
                                || def
                                    .components
                                    .insert(
                                        name,
                                        Component {
                                            master,
                                            position,
                                            orientation,
                                        },
                                    )
                                    .is_some()
                            {
                                return Err(invalid(format!(
                                    "incomplete or duplicate DEF component {name}"
                                )));
                            }
                        }
                        "PINS"
                            if need_nets
                                && def.pins.insert(name, pin_position(record)?).is_some() =>
                        {
                            return Err(invalid(format!("duplicate DEF pin {name}")));
                        }
                        "NETS"
                            if need_nets && def.nets.insert(name, net(&record[1..])?).is_some() =>
                        {
                            return Err(invalid(format!("duplicate DEF net {name}")));
                        }
                        _ => {}
                    }
                    i = next;
                }
                if at(&tokens, i) != "END" || at(&tokens, i + 1) != section {
                    return Err(invalid(format!(
                        "{section} has more records than declared or no END"
                    )));
                }
                i += 2;
            }
            "END" if at(&tokens, i + 1) == "DESIGN" => {
                ended = i + 2 == tokens.len();
                break;
            }
            _ => i += 1,
        }
    }
    if !ended
        || !seen.contains("COMPONENTS")
        || (need_nets && (def.dbu == 0 || !seen.contains("NETS")))
    {
        return Err(invalid(
            "DEF is missing END DESIGN, COMPONENTS or required NETS/UNITS",
        ));
    }
    Ok(def)
}

fn def_name(text: &str) -> &str {
    tokens::name(tokens::word(text))
}

fn take_statement<'a, 's>(
    tokens: &'s [Token<'a>],
    start: usize,
) -> Result<(&'s [Token<'a>], usize)> {
    let end = tokens[start..]
        .iter()
        .position(|t| t.text == ";")
        .map(|n| n + start)
        .ok_or_else(|| invalid("DEF record is missing ';'"))?;
    Ok((&tokens[start..end], end + 1))
}

fn coord(text: &str) -> Result<i64> {
    text.parse::<i64>()
        .ok()
        .filter(|n| n.unsigned_abs() <= 1_000_000_000_000)
        .ok_or_else(|| invalid(format!("invalid DEF coordinate {text:?}")))
}

fn point(tokens: &[Token<'_>], i: usize, previous: Option<Point>) -> Result<(Point, usize)> {
    if at(tokens, i) != "(" {
        return Err(invalid("expected a DEF point"));
    }
    let coordinate = |n, axis| {
        let s = at(tokens, n);
        if s == "*" {
            previous
                .map(|p| p[axis])
                .ok_or_else(|| invalid("first path point cannot contain '*'"))
        } else {
            coord(s)
        }
    };
    let point = [coordinate(i + 1, 0)?, coordinate(i + 2, 1)?];
    let mut end = i + 3;
    if at(tokens, end) != ")" {
        coord(at(tokens, end))?; // Optional wire extension, not centerline length.
        end += 1;
    }
    if at(tokens, end) != ")" {
        return Err(invalid("unclosed DEF point"));
    }
    Ok((point, end + 1))
}

fn placement<'a>(tokens: &[Token<'a>]) -> Result<(Option<Point>, &'a str)> {
    let Some(i) = tokens
        .windows(2)
        .position(|w| w[0].text == "+" && matches!(w[1].text, "PLACED" | "FIXED" | "COVER"))
    else {
        return Ok((None, "N"));
    };
    let (xy, next) = point(tokens, i + 2, None)?;
    let orient = at(tokens, next);
    if !orientation(orient) {
        return Err(invalid(format!(
            "invalid DEF placement orientation {orient:?}"
        )));
    }
    Ok((Some(xy), orient))
}

fn orientation(s: &str) -> bool {
    matches!(s, "N" | "S" | "E" | "W" | "FN" | "FS" | "FE" | "FW")
}

fn placed_point(xy: Point) -> PinPoint {
    xy.map(|v| i128::from(v) * PIN_SCALE)
}

fn pin_position(tokens: &[Token<'_>]) -> Result<Option<PinPoint>> {
    let (position, orientation) = placement(tokens)?;
    let Some(position) = position else {
        return Ok(None);
    };
    let mut bounds: Option<[i64; 4]> = None;
    for (i, _) in tokens
        .windows(2)
        .enumerate()
        .filter(|(_, row)| row[0].text == "+" && row[1].text == "LAYER")
    {
        let mut start = i + 3;
        while matches!(at(tokens, start), "MASK" | "SPACING" | "DESIGNRULEWIDTH") {
            coord(at(tokens, start + 1))?;
            start += 2;
        }
        let ([x1, y1], next) = point(tokens, start, None)?;
        let ([x2, y2], _) = point(tokens, next, None)?;
        let [lx, ly, ux, uy] = [x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)];
        bounds = Some(match bounds {
            Some([old_lx, old_ly, old_ux, old_uy]) => [
                lx.min(old_lx),
                ly.min(old_ly),
                ux.max(old_ux),
                uy.max(old_uy),
            ],
            None => [lx, ly, ux, uy],
        });
    }
    let [x, y] = placed_point(position);
    let [dx, dy] = bounds.map_or([0, 0], |[lx, ly, ux, uy]| {
        [
            (i128::from(lx) + i128::from(ux)) * LEF_SCALE,
            (i128::from(ly) + i128::from(uy)) * LEF_SCALE,
        ]
    });
    let [dx, dy] = orient([dx, dy], [0, 0], orientation)
        .ok_or_else(|| invalid("invalid DEF pin orientation"))?;
    Ok(Some([x + dx, y + dy]))
}

fn net<'a>(tokens: &[Token<'a>]) -> Result<Net<'a>> {
    let mut net = Net {
        pins: Vec::new(),
        length: 0,
        vias: 0,
        paths: 0,
    };
    let mut i = 0;
    while at(tokens, i) == "(" {
        let owner = def_name(at(tokens, i + 1));
        let pin = def_name(at(tokens, i + 2));
        if owner.is_empty() || pin.is_empty() {
            return Err(invalid("DEF net has an incomplete connection"));
        }
        let mut end = i + 3;
        if at(tokens, end) == "+" && at(tokens, end + 1) == "SYNTHESIZED" {
            end += 2;
        }
        if at(tokens, end) != ")" {
            return Err(invalid("malformed DEF net connection"));
        }
        net.pins.push((owner, pin));
        i = end + 1;
    }
    while i < tokens.len() {
        if at(tokens, i) != "+" {
            return Err(invalid("unexpected token in DEF NETS entry"));
        }
        let next = tokens[i + 1..]
            .iter()
            .position(|t| t.text == "+")
            .map_or(tokens.len(), |j| j + i + 1);
        if matches!(at(tokens, i + 1), "ROUTED" | "FIXED" | "COVER" | "NOSHIELD") {
            if next <= i + 2 {
                return Err(invalid("routed DEF path is missing a layer"));
            }
            route(&tokens[i + 2..next], &mut net)?;
        }
        i = next;
    }
    Ok(net)
}

fn route(tokens: &[Token<'_>], net: &mut Net<'_>) -> Result<()> {
    for path in tokens.split(|t| t.text == "NEW") {
        if path.is_empty() || matches!(at(path, 0), "(" | ")" | "RECT") {
            return Err(invalid("routed DEF path is missing a layer"));
        }
        let mut previous: Option<Point> = None;
        let mut i = 1;
        if let Ok(width) = at(path, i).parse::<i64>() {
            if width < 0 {
                return Err(invalid("negative DEF wire width"));
            }
            i += 1;
        }
        while i < path.len() {
            match at(path, i) {
                "(" => {
                    let (xy, end) = point(path, i, previous)?;
                    if let Some(last) = previous {
                        if xy[0] != last[0] && xy[1] != last[1] {
                            return Err(invalid("non-Manhattan DEF route segment"));
                        }
                        net.length += u128::from(xy[0].abs_diff(last[0]))
                            + u128::from(xy[1].abs_diff(last[1]));
                    }
                    previous = Some(xy);
                    i = end;
                }
                "RECT"
                    if previous.is_some() && at(path, i + 1) == "(" && at(path, i + 6) == ")" =>
                {
                    for j in i + 2..i + 6 {
                        coord(at(path, j))?;
                    }
                    i += 7;
                }
                "MASK" | "STYLE" if at(path, i + 1).parse::<u32>().is_ok() => i += 2,
                name if previous.is_some()
                    && !matches!(
                        name,
                        "RECT" | ")" | "MASK" | "STYLE" | "VIRTUAL" | "TAPER" | "TAPERRULE"
                    )
                    && name.parse::<i64>().is_err() =>
                {
                    net.vias += 1;
                    i += 1;
                    if orientation(at(path, i)) {
                        i += 1;
                    }
                }
                "TAPER" => i += 1,
                "TAPERRULE" if !at(path, i + 1).is_empty() => i += 2,
                _ => {
                    return Err(invalid(format!(
                        "unsupported routed DEF path token {:?}",
                        at(path, i)
                    )));
                }
            }
        }
        if previous.is_none() {
            return Err(invalid("routed DEF path has no coordinates"));
        }
        net.paths += 1;
    }
    Ok(())
}

pub(super) fn wirelength<'a>(
    def: &Def<'a>,
    masters: &BTreeMap<String, Cell>,
) -> Result<WirelengthReport<'a>> {
    let mut report = WirelengthReport {
        total_hpwl_um: 0.0,
        total_routed_wirelength_um: 0.0,
        total_vias: 0,
        routed_nets: 0,
        unplaced_terminals: 0,
        missing_pin_geometries: 0,
        nets: Vec::with_capacity(def.nets.len()),
        top_10_longest_nets: Vec::new(),
    };
    let mut sum_route = 0u128;
    let mut sum_hpwl = 0u128;
    let mut ranked = Vec::with_capacity(def.nets.len());
    let dbu = f64::from(def.dbu);
    let hpwl_um = |hpwl: u128| hpwl as f64 / (dbu * PIN_SCALE as f64);
    for (&name, net) in &def.nets {
        let mut bbox: Option<[i128; 4]> = None;
        for &(owner, pin) in &net.pins {
            let xy = if owner == "PIN" {
                *def.pins.get(pin).ok_or_else(|| {
                    invalid(format!("net {name} references undeclared port {pin}"))
                })?
            } else {
                let comp = def.components.get(owner).ok_or_else(|| {
                    invalid(format!("net {name} references unknown component {owner}"))
                })?;
                comp.position.map(|position| {
                    let shift = masters
                        .get(comp.master)
                        .and_then(|cell| pin_offset(cell, pin, comp.orientation));
                    if shift.is_none() {
                        report.missing_pin_geometries += 1;
                    }
                    let [dx, dy] = shift.unwrap_or_default();
                    let [x, y] = placed_point(position);
                    [x + dx * i128::from(def.dbu), y + dy * i128::from(def.dbu)]
                })
            };
            let Some([x, y]) = xy else {
                report.unplaced_terminals += 1;
                continue;
            };
            bbox = Some(match bbox {
                Some([lx, ly, ux, uy]) => [lx.min(x), ly.min(y), ux.max(x), uy.max(y)],
                None => [x, y, x, y],
            });
        }
        let hpwl = bbox.map_or(0, |[lx, ly, ux, uy]| ux.abs_diff(lx) + uy.abs_diff(ly));
        sum_hpwl += hpwl;
        sum_route += net.length;
        report.routed_nets += usize::from(net.paths > 0);
        report.total_vias += net.vias;
        report.nets.push(Wirelength {
            name,
            pin_count: net.pins.len(),
            hpwl_um: hpwl_um(hpwl),
            routed_wirelength_um: net.length as f64 / dbu,
            vias: net.vias,
        });
        ranked.push((name, net.length, hpwl));
    }
    report.total_hpwl_um = hpwl_um(sum_hpwl);
    report.total_routed_wirelength_um = sum_route as f64 / dbu;
    ranked.sort_unstable_by(|a, b| {
        let order = if report.routed_nets > 0 {
            b.1.cmp(&a.1)
        } else {
            b.2.cmp(&a.2)
        };
        order.then(a.0.cmp(b.0))
    });
    report.top_10_longest_nets = ranked.iter().take(10).map(|row| row.0).collect();
    Ok(report)
}

fn pin_offset(cell: &Cell, name: &str, orientation: &str) -> Option<PinPoint> {
    let ticks = |um: f64| (um * LEF_SCALE as f64).round() as i128;
    let [lx, ly, ux, uy] = cell.pins.iter().find(|p| p.name == name)?.bbox?.map(ticks);
    let [w, h] = cell.size?.map(|um| 2 * ticks(um));
    let [ox, oy] = cell.origin.map(|um| 2 * ticks(um));
    orient([lx + ux + ox, ly + uy + oy], [w, h], orientation)
}

fn orient([x, y]: PinPoint, [w, h]: PinPoint, orientation: &str) -> Option<PinPoint> {
    Some(match orientation {
        "N" => [x, y],
        "S" => [w - x, h - y],
        "W" => [h - y, x],
        "E" => [y, w - x],
        "FN" => [w - x, y],
        "FS" => [x, h - y],
        "FW" => [y, x],
        "FE" => [h - y, w - x],
        _ => return None,
    })
}
