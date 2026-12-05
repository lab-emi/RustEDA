// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::{
    tokens::{self, Format, Token, at},
    verilog::Direction,
};
use crate::{
    design::ResourceLimits,
    error::{Error, Result},
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub(crate) struct Cell {
    pub size: Option<[f64; 2]>,
    pub origin: [f64; 2],
    pub class: String,
    pub site: Option<String>,
    pub pins: Vec<Pin>,
    pub sequential: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Pin {
    pub name: String,
    pub direction: Option<Direction>,
    pub supply: bool,
    pub bbox: Option<[f64; 4]>,
}

#[derive(Debug, Default)]
pub(crate) struct Lef {
    pub dbu: Option<u32>,
    pub grid: Option<f64>,
    pub sites: BTreeMap<String, [f64; 2]>,
    pub masters: BTreeMap<String, Cell>,
    pub routing_layers: Vec<String>,
    pub cut_layers: Vec<String>,
}

fn invalid(message: impl Into<String>) -> Error {
    Error::new("CHECK_LEF", message)
}

fn keyword(tokens: &[Token<'_>], i: usize, target: &str) -> bool {
    at(tokens, i).eq_ignore_ascii_case(target)
}

fn number(text: &str) -> Result<f64> {
    text.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && v.abs() <= 1e6)
        .ok_or_else(|| invalid(format!("invalid LEF coordinate {text:?}")))
}

fn point(tokens: &[Token<'_>], begin: usize) -> Result<[f64; 2]> {
    Ok([number(at(tokens, begin))?, number(at(tokens, begin + 1))?])
}

fn size(tokens: &[Token<'_>], begin: usize) -> Result<[f64; 2]> {
    let x = number(at(tokens, begin))?;
    let y = number(at(tokens, begin + 2))?;
    if !keyword(tokens, begin + 1, "BY") || x <= 0.0 || y <= 0.0 {
        return Err(invalid("invalid LEF size"));
    }
    Ok([x, y])
}

pub(crate) fn parse(text: &str, limits: &ResourceLimits) -> Result<Lef> {
    let tokens = tokens::lex(text, Format::Layout, limits)?;
    let mut result = Lef::default();
    let mut i = 0;
    while i < tokens.len() {
        let block = at(&tokens, i + 1);
        let token = at(&tokens, i);
        if token.eq_ignore_ascii_case("PROPERTYDEFINITIONS") {
            i = named_end(&tokens, i + 1, token)? + 2;
        } else if token.eq_ignore_ascii_case("MACRO") {
            let end = named_end(&tokens, i + 2, block)?;
            let cell = cell(&tokens[i + 2..end], limits)?;
            if result.masters.insert(block.into(), cell).is_some() {
                return Err(invalid(format!("duplicate LEF master {block}")));
            }
            limits.records(result.masters.len(), "LEF masters")?;
            i = end + 2;
        } else if token.eq_ignore_ascii_case("SITE") || token.eq_ignore_ascii_case("LAYER") {
            let end = named_end(&tokens, i + 2, block)?;
            let body = &tokens[i + 2..end];
            if token.eq_ignore_ascii_case("SITE") {
                if let Some(size_at) = body
                    .iter()
                    .position(|t| t.text.eq_ignore_ascii_case("SIZE"))
                {
                    result.sites.insert(block.into(), size(body, size_at + 1)?);
                }
            } else if let Some(kind) = body
                .iter()
                .position(|t| t.text.eq_ignore_ascii_case("TYPE"))
            {
                if keyword(body, kind + 1, "ROUTING") {
                    result.routing_layers.push(block.into());
                } else if keyword(body, kind + 1, "CUT") {
                    result.cut_layers.push(block.into());
                }
            }
            i = end + 2;
        } else if token.eq_ignore_ascii_case("VIA")
            || token.eq_ignore_ascii_case("VIARULE")
            || token.eq_ignore_ascii_case("NONDEFAULTRULE")
        {
            i = named_end(&tokens, i + 2, block)? + 2;
        } else if token.eq_ignore_ascii_case("DATABASE") && block.eq_ignore_ascii_case("MICRONS") {
            result.dbu = Some(
                at(&tokens, i + 2)
                    .parse::<u32>()
                    .ok()
                    .filter(|&v| (1..=1_000_000).contains(&v))
                    .ok_or_else(|| invalid("invalid LEF DBU"))?,
            );
            i += 3;
        } else if token.eq_ignore_ascii_case("MANUFACTURINGGRID") {
            result.grid = Some(number(block)?);
            i += 2;
        } else if token.eq_ignore_ascii_case("END") && block.eq_ignore_ascii_case("LIBRARY") {
            if i + 2 != tokens.len() {
                return Err(invalid("unexpected content after END LIBRARY"));
            }
            break;
        } else {
            i += 1;
        }
    }
    Ok(result)
}

fn named_end(tokens: &[Token<'_>], start: usize, name: &str) -> Result<usize> {
    if name.is_empty() || name == ";" {
        return Err(invalid("LEF block is missing a name"));
    }
    tokens
        .get(start..)
        .unwrap_or_default()
        .windows(2)
        .position(|pair| pair[0].text.eq_ignore_ascii_case("END") && pair[1].text == name)
        .map(|at| at + start)
        .ok_or_else(|| invalid(format!("LEF block {name} has no END")))
}

fn cell(tokens: &[Token<'_>], limits: &ResourceLimits) -> Result<Cell> {
    let mut result = Cell::default();
    let mut i = 0;
    while i < tokens.len() {
        let word = at(tokens, i).to_ascii_uppercase();
        match word.as_str() {
            "SIZE" => result.size = Some(size(tokens, i + 1)?),
            "ORIGIN" => result.origin = point(tokens, i + 1)?,
            "CLASS" => {
                result.class = tokens[i + 1..]
                    .iter()
                    .take_while(|t| t.text != ";")
                    .map(|t| t.text)
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_ascii_uppercase()
            }
            "SITE" => result.site = Some(at(tokens, i + 1).into()),
            "PIN" => {
                let name = at(tokens, i + 1);
                let end = named_end(tokens, i + 2, name)?;
                result.pins.push(pin(name, &tokens[i + 2..end])?);
                limits.records(result.pins.len(), "LEF pins")?;
                i = end + 2;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    Ok(result)
}

fn pin(name: &str, tokens: &[Token<'_>]) -> Result<Pin> {
    let mut result = Pin {
        name: name.into(),
        direction: None,
        supply: false,
        bbox: None,
    };
    let mut i = 0;
    while i < tokens.len() {
        let word = at(tokens, i).to_ascii_uppercase();
        let value = at(tokens, i + 1);
        match word.as_str() {
            "DIRECTION" => {
                result.direction = Some(
                    Direction::parse(value)
                        .ok_or_else(|| invalid(format!("invalid direction of pin {name}")))?,
                )
            }
            "USE" => {
                result.supply =
                    value.eq_ignore_ascii_case("POWER") || value.eq_ignore_ascii_case("GROUND")
            }
            "RECT" | "POLYGON" => {
                i += 1;
                // Optional per-shape LEF mask. ITERATE arrays require geometry
                // expansion and cannot be treated as a single pin outline.
                if keyword(tokens, i, "MASK") {
                    i += 2;
                }
                let mut count = 0;
                while i < tokens.len() && at(tokens, i) != ";" {
                    let [x, y] = point(tokens, i)?;
                    result.bbox = Some(match result.bbox {
                        Some([lx, ly, ux, uy]) => [lx.min(x), ly.min(y), ux.max(x), uy.max(y)],
                        None => [x, y, x, y],
                    });
                    count += 1;
                    i += 2;
                }
                if (word == "RECT" && count != 2) || (word == "POLYGON" && count < 3) {
                    return Err(invalid(format!("invalid {word} on pin {name}")));
                }
            }
            _ => {}
        }
        i += 1;
    }
    Ok(result)
}

pub(crate) fn merge_liberty(
    masters: &mut BTreeMap<String, Cell>,
    text: &str,
    limits: &ResourceLimits,
) -> Result<()> {
    let tokens = tokens::lex(text, Format::Liberty, limits)?;
    let mut depth = 0i32;
    let mut i = 0;
    let mut cells = 0;
    while i < tokens.len() {
        match at(&tokens, i) {
            "cell" if depth == 1 => {
                let (name, body, next) = liberty_group(&tokens, i)?;
                parse_liberty_cell(masters.entry(name.into()).or_default(), body, limits)?;
                cells += 1;
                limits.records(cells, "Liberty cells")?;
                i = next;
                continue;
            }
            "{" => depth += 1,
            "}" => depth -= 1,
            _ => {}
        }
        if !(0..=128).contains(&depth) {
            return Err(Error::new("CHECK_LIBERTY", "invalid Liberty group nesting"));
        }
        i += 1;
    }
    if depth != 0 || cells == 0 {
        return Err(Error::new(
            "CHECK_LIBERTY",
            "expected a complete Liberty library with cell groups",
        ));
    }
    Ok(())
}

fn liberty_group<'a, 's>(
    tokens: &'s [Token<'a>],
    start: usize,
) -> Result<(&'a str, &'s [Token<'a>], usize)> {
    let malformed = || {
        Error::new(
            "CHECK_LIBERTY",
            format!("malformed {} group", at(tokens, start)),
        )
    };
    if at(tokens, start + 1) != "(" || at(tokens, start + 3) != ")" || at(tokens, start + 4) != "{"
    {
        return Err(malformed());
    }
    let body = start + 5;
    let mut depth = 1;
    for (i, token) in tokens[body..].iter().enumerate() {
        match token.text {
            "{" => depth += 1,
            "}" => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Ok((
                tokens::word(at(tokens, start + 2)),
                &tokens[body..body + i],
                body + i + 1,
            ));
        }
        if depth > 128 {
            break;
        }
    }
    Err(malformed())
}

fn parse_liberty_cell(cell: &mut Cell, body: &[Token<'_>], limits: &ResourceLimits) -> Result<()> {
    let mut depth = 0;
    let mut i = 0;
    while i < body.len() {
        match at(body, i) {
            "ff" | "latch" | "ff_bank" | "latch_bank" if depth == 0 => cell.sequential = true,
            "pin" if depth == 0 => {
                let (name, attributes, next) = liberty_group(body, i)?;
                let direction = attributes.windows(3).find_map(|w| {
                    (w[0].text == "direction" && w[1].text == ":")
                        .then(|| Direction::parse(tokens::word(w[2].text)))
                        .flatten()
                });
                if let Some(direction) = direction {
                    if let Some(pin) = cell.pins.iter_mut().find(|pin| pin.name == name) {
                        if pin.direction.is_some_and(|d| d != direction) && !pin.supply {
                            return Err(Error::new(
                                "CHECK_PIN_DIRECTIONS",
                                format!("LEF and Liberty disagree on {name}"),
                            ));
                        }
                        pin.direction = Some(direction);
                    } else {
                        cell.pins.push(Pin {
                            name: name.into(),
                            direction: Some(direction),
                            supply: false,
                            bbox: None,
                        });
                        limits.records(cell.pins.len(), "Liberty pins")?;
                    }
                }
                i = next;
                continue;
            }
            "{" => depth += 1,
            "}" => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    Ok(())
}
