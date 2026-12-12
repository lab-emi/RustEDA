// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

use super::tokens::{self, Format, Token, at};
use crate::{
    design::{ResourceLimits, identifier},
    error::{Error, Result},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Direction {
    Input,
    Output,
    Inout,
}

impl Direction {
    pub fn parse(text: &str) -> Option<Self> {
        match text.to_ascii_lowercase().as_str() {
            "input" => Some(Self::Input),
            "output" | "output tristate" => Some(Self::Output),
            "inout" | "feedthru" => Some(Self::Inout),
            _ => None,
        }
    }
}

type Range = Option<[i32; 2]>;

#[derive(Debug)]
pub(super) struct Port<'a> {
    pub name: &'a str,
    pub direction: Direction,
    pub range: Range,
}

#[derive(Debug)]
pub(super) struct Connection<'a, 's> {
    pub pin: Option<&'a str>,
    pub expression: &'s [Token<'a>],
}

#[derive(Debug)]
pub(super) struct Instance<'a, 's> {
    pub master: &'a str,
    pub name: &'a str,
    pub connections: Vec<Connection<'a, 's>>,
    statement: &'s [Token<'a>],
}

#[derive(Debug)]
pub(super) struct Assign<'a, 's> {
    pub statement: &'s [Token<'a>],
    pub pairs: Vec<(&'s [Token<'a>], &'s [Token<'a>])>,
}

#[derive(Debug)]
struct Wires<'a, 's> {
    names: Vec<Token<'a>>,
    range: Range,
    statement: &'s [Token<'a>],
}

#[derive(Debug)]
pub(super) struct Netlist<'a, 's> {
    pub module: &'a str,
    pub ports: BTreeMap<&'a str, Port<'a>>,
    wires: Vec<Wires<'a, 's>>,
    pub instances: Vec<Instance<'a, 's>>,
    pub assigns: Vec<Assign<'a, 's>>,
}

fn invalid(message: impl Into<String>) -> Error {
    Error::new("CHECK_VERILOG", message)
}

pub(super) fn parse<'a, 's>(
    all: &'s [Token<'a>],
    source: &'a str,
    limits: &ResourceLimits,
) -> Result<Netlist<'a, 's>> {
    let mut all = directives(all, source)?;
    if at(all, 0) != "module" || !verilog_identifier(at(all, 1)) {
        return Err(invalid("expected one flat structural Verilog module"));
    }
    let module = at(all, 1);
    all = &all[2..];
    let (header, rest) = statement(all)?;
    let mut netlist = Netlist {
        module,
        ports: BTreeMap::new(),
        wires: Vec::new(),
        instances: Vec::new(),
        assigns: Vec::new(),
    };
    let mut declared_ports = BTreeSet::new();
    if !header.is_empty() {
        let Some(inner) = header
            .strip_prefix_by("(")
            .and_then(|h| h.strip_suffix_by(")"))
        else {
            return Err(invalid("expected a module port list"));
        };
        let mut current = None;
        for item in split(inner, ",")? {
            current = declaration(item, current)?;
            let Some(name) = item
                .last()
                .map(|t| t.text)
                .filter(|n| verilog_identifier(n))
            else {
                return Err(invalid("invalid module port declaration"));
            };
            if !declared_ports.insert(name) {
                return Err(invalid(format!("duplicate port {name}")));
            }
            if let Some((direction, range)) = current {
                netlist.ports.insert(
                    name,
                    Port {
                        name,
                        direction,
                        range,
                    },
                );
            }
        }
    }
    all = rest;
    let mut instances = BTreeSet::new();
    let mut steps = 0;
    let mut pins = 0;
    while at(all, 0) != "endmodule" {
        steps += 1;
        limits.records(steps, "netlist statements")?;
        let (body, rest) = statement(all)?;
        match at(body, 0) {
            word if Direction::parse(word).is_some() => {
                let Some(direction) = Direction::parse(word) else {
                    continue;
                };
                let (names, range) = decl_names(&body[1..])?;
                for token in names {
                    let name = token.text;
                    if !declared_ports.contains(name)
                        || netlist
                            .ports
                            .insert(
                                name,
                                Port {
                                    name,
                                    direction,
                                    range,
                                },
                            )
                            .is_some()
                    {
                        return Err(invalid(format!("unlisted or repeated port {name}")));
                    }
                }
            }
            "wire" | "tri" | "logic" | "reg" => {
                let (names, range) = decl_names(&body[1..])?;
                netlist.wires.push(Wires {
                    names,
                    range,
                    statement: body,
                });
            }
            "assign" => {
                let mut pairs = Vec::new();
                if body.len() == 1 {
                    return Err(invalid("assign is missing operands"));
                }
                for item in split(&body[1..], ",")? {
                    let Some(eq) = item.iter().position(|t| t.text == "=") else {
                        return Err(invalid("assign is missing '='"));
                    };
                    if eq == 0 || eq + 1 == item.len() {
                        return Err(invalid("assign has a missing operand"));
                    }
                    pairs.push((&item[..eq], &item[eq + 1..]));
                }
                netlist.assigns.push(Assign {
                    statement: body,
                    pairs,
                });
            }
            master if verilog_identifier(master) && verilog_identifier(at(body, 1)) => {
                let name = at(body, 1);
                if !instances.insert(name) {
                    return Err(invalid(format!("duplicate instance {name}")));
                }
                let inner = body[2..]
                    .strip_prefix_by("(")
                    .and_then(|b| b.strip_suffix_by(")"))
                    .ok_or_else(|| invalid(format!("malformed connection list of {name}")))?;
                let connections = parse_connections(inner)?;
                pins += connections.len();
                limits.records(pins, "Verilog connections")?;
                netlist.instances.push(Instance {
                    master,
                    name,
                    connections,
                    statement: body,
                });
            }
            other => {
                return Err(invalid(format!(
                    "unsupported structural statement {other:?}"
                )));
            }
        }
        all = rest;
    }
    if !directives(&all[1..], source)?.is_empty() || netlist.ports.len() != declared_ports.len() {
        return Err(invalid(
            "expected one module with all port directions declared",
        ));
    }
    let bits = netlist.ports.values().map(|p| width(p.range)).chain(
        netlist
            .wires
            .iter()
            .flat_map(|w| w.names.iter().map(|_| width(w.range))),
    );
    limits.records(bits.fold(0, usize::saturating_add), "Verilog net bits")?;
    Ok(netlist)
}

trait TokenSlice<'a> {
    fn strip_prefix_by(&self, word: &str) -> Option<&[Token<'a>]>;
    fn strip_suffix_by(&self, word: &str) -> Option<&[Token<'a>]>;
}

impl<'a> TokenSlice<'a> for [Token<'a>] {
    fn strip_prefix_by(&self, word: &str) -> Option<&[Token<'a>]> {
        self.split_first()
            .and_then(|(first, rest)| (first.text == word).then_some(rest))
    }
    fn strip_suffix_by(&self, word: &str) -> Option<&[Token<'a>]> {
        self.split_last()
            .and_then(|(last, rest)| (last.text == word).then_some(rest))
    }
}

fn directives<'a, 's>(mut tokens: &'s [Token<'a>], source: &str) -> Result<&'s [Token<'a>]> {
    while at(tokens, 0) == "`" {
        if !matches!(at(tokens, 1), "timescale" | "default_nettype") {
            return Err(invalid("unsupported directive in structural Verilog"));
        }
        let start = tokens[0].start;
        let end = start + source[start..].find('\n').unwrap_or(source.len() - start);
        tokens = &tokens[tokens.partition_point(|t| t.start < end)..];
    }
    Ok(tokens)
}

fn statement<'a, 's>(tokens: &'s [Token<'a>]) -> Result<(&'s [Token<'a>], &'s [Token<'a>])> {
    let end = tokens
        .iter()
        .position(|t| t.text == ";")
        .ok_or_else(|| invalid("missing structural statement terminator"))?;
    Ok((&tokens[..end], &tokens[end + 1..]))
}

pub(super) fn split<'a, 's>(
    tokens: &'s [Token<'a>],
    separator: &str,
) -> Result<Vec<&'s [Token<'a>]>> {
    if tokens.is_empty() {
        return Ok(Vec::new());
    }
    let mut result = Vec::new();
    let mut start = 0;
    let mut stack = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        match token.text {
            "(" => stack.push(")"),
            "[" => stack.push("]"),
            "{" => stack.push("}"),
            ")" | "]" | "}" if stack.pop() != Some(token.text) => {
                return Err(invalid("unbalanced Verilog delimiters"));
            }
            token if token == separator && stack.is_empty() => {
                if start == i {
                    return Err(invalid("empty Verilog list element"));
                }
                result.push(&tokens[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        if stack.len() > 128 {
            return Err(invalid("Verilog nesting exceeds 128"));
        }
    }
    if !stack.is_empty() || start == tokens.len() {
        return Err(invalid("unbalanced or empty Verilog list"));
    }
    result.push(&tokens[start..]);
    Ok(result)
}

pub(crate) fn rtl_includes<'a>(source: &'a str, limits: &ResourceLimits) -> Result<Vec<&'a str>> {
    let tokens = tokens::lex(source, Format::Verilog, limits)?;
    let mut includes = Vec::new();
    for (i, pair) in tokens.windows(2).enumerate() {
        if pair[0].text == "`" && pair[1].text == "include" {
            let path = at(&tokens, i + 2);
            let path = path
                .strip_prefix('"')
                .and_then(|path| path.strip_suffix('"'))
                .filter(|path| !path.is_empty() && !path.contains(['\\', '\r', '\n']))
                .ok_or_else(|| {
                    Error::new(
                        "DESIGN_RTL_INCLUDE",
                        "the include directive requires a quoted, static file name",
                    )
                })?;
            includes.push(path);
            limits.records(includes.len(), "RTL include directives")?;
        }
    }
    Ok(includes)
}

pub(crate) fn validate_control_ports<'a>(
    source: &str,
    controls: impl IntoIterator<Item = &'a str>,
    limits: &ResourceLimits,
) -> Result<()> {
    let tokens = tokens::lex(source, Format::Verilog, limits)?;
    let netlist = parse(&tokens, source, limits)?;
    for port in controls {
        if !netlist
            .ports
            .get(port)
            .is_some_and(|p| p.direction == Direction::Input && p.range.is_none())
        {
            return Err(Error::new(
                "DESIGN_CONTROL_PORT",
                format!("{port} is not a scalar input of {}", netlist.module),
            ));
        }
    }
    Ok(())
}

fn verilog_identifier(s: &str) -> bool {
    identifier(s) || s.strip_prefix('\\').is_some_and(|s| !s.is_empty())
}

fn skip_type<'a, 's>(mut tokens: &'s [Token<'a>]) -> &'s [Token<'a>] {
    while matches!(
        at(tokens, 0),
        "wire" | "logic" | "reg" | "tri" | "signed" | "unsigned"
    ) {
        tokens = &tokens[1..];
    }
    tokens
}

fn declaration(
    tokens: &[Token<'_>],
    prior: Option<(Direction, Range)>,
) -> Result<Option<(Direction, Range)>> {
    if let Some(direction) = Direction::parse(at(tokens, 0)) {
        let (range, name) = parse_range(skip_type(&tokens[1..]))?;
        if name.len() != 1 || !verilog_identifier(at(name, 0)) {
            return Err(invalid("malformed ANSI port declaration"));
        }
        Ok(Some((direction, range)))
    } else if tokens.len() == 1 {
        Ok(prior)
    } else {
        Err(invalid("malformed port declaration"))
    }
}

fn parse_range<'a, 's>(tokens: &'s [Token<'a>]) -> Result<(Range, &'s [Token<'a>])> {
    if at(tokens, 0) != "[" {
        return Ok((None, tokens));
    }
    let end = tokens
        .iter()
        .position(|t| t.text == "]")
        .ok_or_else(|| invalid("unclosed net range"))?;
    let colon = tokens[1..end]
        .iter()
        .position(|t| t.text == ":")
        .ok_or_else(|| invalid("packed range needs two bounds"))?
        + 1;
    let msb = index(&tokens[1..colon])?;
    let lsb = index(&tokens[colon + 1..end])?;
    if msb.abs_diff(lsb) >= 65536 {
        return Err(invalid("packed Verilog range exceeds 65536 bits"));
    }
    Ok((Some([msb, lsb]), &tokens[end + 1..]))
}

fn index(tokens: &[Token<'_>]) -> Result<i32> {
    let digits = match tokens {
        [one] => one.text.to_owned(),
        [sign, one] if sign.text == "-" => format!("-{}", one.text),
        _ => return Err(invalid("expected an integer bit index")),
    };
    digits
        .parse()
        .map_err(|_| invalid("invalid Verilog bit index"))
}

fn decl_names<'a>(tokens: &[Token<'a>]) -> Result<(Vec<Token<'a>>, Range)> {
    let (range, names) = parse_range(skip_type(tokens))?;
    let names = split(names, ",")?
        .into_iter()
        .map(|name| match name {
            [name] if verilog_identifier(name.text) => Ok(*name),
            _ => Err(invalid("malformed structural net declaration")),
        })
        .collect::<Result<Vec<_>>>()?;
    if names.is_empty() {
        return Err(invalid("empty structural net declaration"));
    }
    Ok((names, range))
}

fn parse_connections<'a, 's>(tokens: &'s [Token<'a>]) -> Result<Vec<Connection<'a, 's>>> {
    let mut named = BTreeSet::new();
    let mut result = Vec::new();
    for conn in split(tokens, ",")? {
        let (pin, expression) = if at(conn, 0) == "." {
            let pin = at(conn, 1);
            let expression = conn
                .get(2..)
                .and_then(|c| c.strip_prefix_by("("))
                .and_then(|c| c.strip_suffix_by(")"))
                .ok_or_else(|| invalid("malformed named cell connection"))?;
            if !verilog_identifier(pin) || !named.insert(pin) {
                return Err(invalid(format!("invalid or repeated pin {pin}")));
            }
            (Some(pin), expression)
        } else {
            (None, conn)
        };
        result.push(Connection { pin, expression });
    }
    if !named.is_empty() && named.len() != result.len() {
        return Err(invalid("mixed named and positional cell connections"));
    }
    Ok(result)
}

pub(super) fn width(range: Range) -> usize {
    range.map_or(1, |[a, b]| a.abs_diff(b) as usize + 1)
}

pub(super) fn bit_indices([a, b]: [i32; 2]) -> impl Iterator<Item = i32> {
    let sign = if a > b { -1 } else { 1 };
    (0..=a.abs_diff(b) as i32).map(move |i| a + i * sign)
}

pub(super) fn bit_names(name: &str, range: Range) -> Vec<String> {
    match range {
        Some(range) => bit_indices(range).map(|i| format!("{name}[{i}]")).collect(),
        None => vec![name.into()],
    }
}

pub(super) fn scalar(tokens: &[Token<'_>]) -> Option<String> {
    match tokens {
        [token] if verilog_identifier(token.text) => Some(token.text.into()),
        [name, first, rest @ .., last]
            if verilog_identifier(name.text) && first.text == "[" && last.text == "]" =>
        {
            index(rest).ok().map(|i| format!("{}[{i}]", name.text))
        }
        _ => None,
    }
}

pub(super) fn tie_literal(expression: &[Token<'_>]) -> Option<bool> {
    match expression {
        [token] => {
            let lit = token.text;
            if matches!(lit, "'0" | "0") {
                return Some(false);
            }
            if matches!(lit, "'1" | "1") {
                return Some(true);
            }
            let (width, digits) = lit.split_once('\'')?;
            if width != "1" {
                return None;
            }
            match digits.to_ascii_lowercase().as_str() {
                "b0" | "o0" | "d0" | "h0" => Some(false),
                "b1" | "o1" | "d1" | "h1" => Some(true),
                _ => None,
            }
        }
        _ => None,
    }
}

pub(super) fn constant(expression: &[Token<'_>]) -> bool {
    let [token] = expression else { return false };
    let text = token.text;
    let decimal = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit() || b == b'_');
    let Some((width, based)) = text.split_once('\'') else {
        return decimal(text);
    };
    if matches!(text, "'0" | "'1") {
        return true;
    }
    let based = based.strip_prefix(['s', 'S']).unwrap_or(based);
    let Some((base, digits)) = based.split_at_checked(1) else {
        return false;
    };
    let radix = match base.to_ascii_lowercase().as_str() {
        "b" => 2,
        "o" => 8,
        "d" => 10,
        "h" => 16,
        _ => return false,
    };
    (width.is_empty() || decimal(width))
        && !digits.is_empty()
        && digits.chars().all(|c| c.is_digit(radix) || c == '_')
}

impl Netlist<'_, '_> {
    pub fn sizes(&self) -> BTreeMap<&str, Range> {
        self.wires
            .iter()
            .flat_map(|w| w.names.iter().map(|t| (t.text, w.range)))
            .chain(self.ports.values().map(|p| (p.name, p.range)))
            .collect()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CellPin {
    pub cell: String,
    pub pin: String,
}

#[derive(Clone, Debug)]
pub(crate) struct BufferCell {
    pub cell: String,
    pub input: String,
    pub output: String,
}

/// Replace the writer's escaped output-wire aliases by actual bus bits. A
/// distinct escaped identifier without the alias stays a distinct wire.
pub(crate) fn sanitize(
    source: &str,
    bounds: &ResourceLimits,
    buffer: &BufferCell,
    high: &CellPin,
    low: &CellPin,
    analog: &BTreeMap<String, BTreeSet<String>>,
) -> Result<String> {
    let tokens = tokens::lex(source, Format::Verilog, bounds)?;
    let netlist = parse(&tokens, source, bounds)?;
    let mut names: BTreeSet<_> = tokens
        .iter()
        .filter(|t| verilog_identifier(t.text))
        .map(|t| tokens::name(t.text).to_owned())
        .collect();
    let aliases: BTreeSet<_> = netlist
        .assigns
        .iter()
        .filter_map(|a| match a.pairs.as_slice() {
            [(lhs, rhs)] => Some((scalar(lhs)?, scalar(rhs)?)),
            _ => None,
        })
        .collect();

    // RustSys exposes opaque macro input/output cuts as continuous
    // assignments. Inline aliases touching analog pins before the normal
    // digital assignment-to-buffer lowering. Keep digital cuts unchanged.
    let mut substitutions = BTreeMap::new();
    let mut analog_aliases = BTreeSet::new();
    let sizes = netlist.sizes();
    let mut cuts = BTreeSet::new();
    for inst in &netlist.instances {
        let Some(pins) = analog.get(inst.master) else {
            continue;
        };
        for c in &inst.connections {
            if c.pin.is_some_and(|pin| pins.contains(pin))
                && let [wire] = c.expression
            {
                cuts.insert(wire.text);
            }
        }
    }
    let mut bus_bits = BTreeMap::new();
    let mut bit_buses = BTreeSet::new();
    for a in &netlist.assigns {
        let [(lhs, rhs)] = a.pairs.as_slice() else {
            continue;
        };
        let (Some(left), Some(right)) = (lhs.first(), rhs.first()) else {
            continue;
        };
        if !cuts.contains(left.text) && !cuts.contains(right.text) {
            continue;
        }
        // Some mappers already reconnect the pin directly but leave the
        // generated alias behind. Always fold the generated side in this case.
        let (cut, other) = if right.text.starts_with("__rustsys_macro_cut_")
            || netlist.ports.contains_key(left.text)
        {
            (rhs, lhs)
        } else {
            (lhs, rhs)
        };
        let name = cut[0].text;
        if netlist.ports.contains_key(name) {
            return Err(invalid("analog alias between top-level ports"));
        }
        let replacement = scalar(other).ok_or_else(|| invalid("non-wire analog macro alias"))?;
        let key = scalar(cut).ok_or_else(|| invalid("non-scalar analog macro assignment"))?;
        let prev = if cut.len() == 1 {
            substitutions.insert(name, reference(&replacement))
        } else {
            bit_buses.insert(name);
            bus_bits.insert(key, reference(&replacement))
        };
        if prev.is_some_and(|p| p != reference(&replacement)) {
            return Err(invalid("conflicting analog aliases"));
        }
        analog_aliases.insert(a.statement[0].start);
    }
    for name in bit_buses {
        let Some(Some([msb, lsb])) = sizes.get(name) else {
            return Err(invalid("undeclared analog bus alias"));
        };
        let mut bits = Vec::new();
        for i in 0..=msb.abs_diff(*lsb) {
            let index = if msb >= lsb {
                msb - i as i32
            } else {
                msb + i as i32
            };
            bits.push(
                bus_bits
                    .get(&format!("{name}[{index}]"))
                    .ok_or_else(|| invalid("partial analog bus alias"))?
                    .as_str(),
            );
        }
        substitutions.insert(name, format!("{{{}}}", bits.join(",")));
    }
    let mut folded = BTreeSet::new();
    let mut edits = Vec::new();
    let mut n = 0;
    for wire in &netlist.wires {
        let mut remaining = Vec::new();
        for token in &wire.names {
            if substitutions.contains_key(token.text) {
                continue;
            }
            let Some(bit) = colliding_port_bit(token.text, &netlist) else {
                remaining.push(token.text.to_owned());
                continue;
            };
            if wire.range.is_none() && aliases.contains(&(bit.to_owned(), token.text.to_owned())) {
                substitutions.insert(token.text, bit.to_owned());
                folded.insert(token.text);
            } else {
                let name = unique(&mut names, "__rusteda_wire_", &mut n);
                remaining.push(name.clone());
                substitutions.insert(token.text, name);
            }
        }
        if wire
            .names
            .iter()
            .any(|t| substitutions.contains_key(t.text))
        {
            let replacement = if remaining.is_empty() {
                String::new()
            } else {
                let range = wire
                    .range
                    .map_or(String::new(), |[a, b]| format!("[{a}:{b}] "));
                format!(
                    "{} {range}{} ",
                    wire.statement[0].text,
                    remaining.join(" , ")
                )
            };
            let start = wire.statement[0].start;
            let stop = after_statement(source, wire.statement)?;
            edits.push((
                start,
                stop,
                if remaining.is_empty() {
                    replacement
                } else {
                    replacement + ";"
                },
            ));
        }
    }
    for i in &netlist.instances {
        for c in &i.connections {
            reference_edits(c.expression, &substitutions, &mut edits);
        }
    }

    let mut n = 0;
    for assign in &netlist.assigns {
        if analog_aliases.contains(&assign.statement[0].start) {
            edits.push((
                assign.statement[0].start,
                after_statement(source, assign.statement)?,
                String::new(),
            ));
            continue;
        }
        let mut replacement = String::new();
        let mut lowered = true;
        for (lhs, rhs) in &assign.pairs {
            let left = mapped_scalar(lhs, &substitutions);
            let right = mapped_scalar(rhs, &substitutions);
            if let (Some(left), Some(right)) = (&left, &right)
                && left == right
                && rhs.len() == 1
                && folded.contains(rhs[0].text)
            {
                continue;
            }
            let left = left.filter(|name| width(sizes.get(name.as_str()).copied().flatten()) == 1);
            let right =
                right.filter(|name| width(sizes.get(name.as_str()).copied().flatten()) == 1);
            let Some(left) = left else {
                lowered = false;
                break;
            };
            let new = unique(&mut names, "__rusteda_assign_", &mut n);
            let left = reference(&left);
            if let Some(bit) = tie_literal(rhs) {
                let pin = if bit { high } else { low };
                replacement.push_str(&format!("{} {new} (.{}({left}));\n  ", pin.cell, pin.pin));
            } else if let Some(right) = right {
                let right = reference(&right);
                replacement.push_str(&format!(
                    "{} {new} (.{}({right}), .{}({left}));\n  ",
                    buffer.cell, buffer.input, buffer.output
                ));
            } else {
                lowered = false;
                break;
            }
        }
        if lowered {
            edits.push((
                assign.statement[0].start,
                after_statement(source, assign.statement)?,
                replacement,
            ));
        } else {
            for (lhs, rhs) in &assign.pairs {
                reference_edits(lhs, &substitutions, &mut edits);
                reference_edits(rhs, &substitutions, &mut edits);
            }
        }
    }

    apply_edits(source, edits, bounds)
}

fn apply_edits(
    source: &str,
    mut edits: Vec<(usize, usize, String)>,
    bounds: &ResourceLimits,
) -> Result<String> {
    edits.sort_unstable_by_key(|edit| edit.0);
    let mut result = String::with_capacity(source.len());
    let mut start = 0;
    for (from, to, new) in edits {
        if from < start {
            return Err(invalid("overlapping mapped netlist edits"));
        }
        result.push_str(&source[start..from]);
        result.push_str(&new);
        start = to;
        if result.len() as u64 > bounds.max_text_bytes {
            return Err(Error::new(
                "DESIGN_BUDGET",
                "sanitized netlist exceeds text budget",
            ));
        }
    }
    result.push_str(&source[start..]);
    if result.len() as u64 > bounds.max_text_bytes {
        return Err(Error::new(
            "DESIGN_BUDGET",
            "sanitized netlist exceeds text budget",
        ));
    }
    Ok(result)
}

/// Bind RustSys' black boxes to the 1RW macro interface. The independent
/// read/write enables become CE and WE. Inline the control aliases so CTS
/// reaches CLK. Keep buffered address/data cuts for antenna protection at the
/// macro boundary.
pub(crate) fn bind_sram_ports(
    source: &str,
    bindings: &BTreeMap<&str, (&str, bool)>,
    or_gate: (&str, &str, &str, &str),
    limits: &ResourceLimits,
) -> Result<String> {
    let tokens = tokens::lex(source, Format::Verilog, limits)?;
    let netlist = parse(&tokens, source, limits)?;
    let sizes = netlist.sizes();
    let mut names: BTreeSet<_> = tokens
        .iter()
        .filter(|t| verilog_identifier(t.text))
        .map(|t| tokens::name(t.text).to_owned())
        .collect();
    let aliases: BTreeMap<_, _> = netlist
        .assigns
        .iter()
        .filter_map(|assign| {
            let [(lhs, rhs)] = assign.pairs.as_slice() else {
                return None;
            };
            Some((scalar(lhs)?, (*rhs, assign.statement)))
        })
        .collect();
    let expression = |tokens: &[Token<'_>]| {
        tokens.first().zip(tokens.last()).map(|(first, last)| {
            // Escaped Verilog identifiers need terminating whitespace.
            format!("{} ", &source[first.start..last.end])
        })
    };
    let mut edits = Vec::new();
    let mut index = 0;
    let mut found = 0;
    let mut cut_aliases = BTreeSet::new();
    for inst in &netlist.instances {
        let name = tokens::name(inst.name);
        let Some(&(master, mask)) = bindings.get(name) else {
            continue;
        };
        let bad_pin = |pin| invalid(format!("unexpected SRAM pin {name}.{pin}"));
        if inst.master != master || inst.connections.len() != 7 {
            return Err(invalid(format!(
                "inferred SRAM manifest does not match {name}"
            )));
        }
        let mut pin = |name| -> Result<String> {
            let conn = inst
                .connections
                .iter()
                .find(|c| c.pin == Some(name))
                .ok_or_else(|| bad_pin(name))?;
            if (matches!(name, "clk" | "en" | "we") || name == "wmask" && !mask)
                && let [wire] = conn.expression
                && wire.text.starts_with("__rustsys_macro_cut_")
            {
                let bit_names = bit_names(wire.text, sizes.get(wire.text).copied().flatten());
                let mut bits = Vec::with_capacity(bit_names.len());
                for bit in bit_names {
                    let (rhs, stmt) = aliases.get(&bit).ok_or_else(|| bad_pin(name))?;
                    if !cut_aliases.insert(stmt[0].start) {
                        return Err(bad_pin(name));
                    }
                    edits.push((stmt[0].start, after_statement(source, stmt)?, String::new()));
                    bits.push(expression(rhs).ok_or_else(|| bad_pin(name))?);
                }
                return Ok(if bits.len() == 1 {
                    bits.remove(0)
                } else {
                    format!("{{{}}}", bits.join(", "))
                });
            }
            expression(conn.expression).ok_or_else(|| bad_pin(name))
        };
        found += 1;
        let (or_cell, a, b, y) = or_gate;
        let ce = unique(&mut names, "__rusteda_sram_ce_", &mut index);
        let gate = unique(&mut names, "__rusteda_sram_enable_", &mut index);
        let en = pin("en")?;
        let we = pin("we")?;
        let clk = pin("clk")?;
        let addr = pin("addr")?;
        let din = pin("din")?;
        let dout = pin("dout")?;
        let wmask = pin("wmask")?;
        let mask = if mask {
            format!(", .MASK({wmask})")
        } else {
            String::new()
        };
        edits.push((
            inst.statement[0].start,
            after_statement(source, inst.statement)?,
            format!(
                "wire {ce};\n  {or_cell} {gate} (.{a}({en}), .{b}({we}), .{y}({ce}));\n  \
                {master} {} (.CLK({clk}), .CE({ce}), .WE({we}), .ADDR({addr}), \
                .DIN({din}), .DOUT({dout}){mask});",
                inst.name,
            ),
        ));
    }
    if found != bindings.len() {
        return Err(invalid(
            "mapped netlist lacks one or more inferred SRAM instances",
        ));
    }
    apply_edits(source, edits, limits)
}

/// Inline synthesized functional models for LEC, which expects a flat gate
/// netlist. The physical netlist and the original macro artifacts are retained.
pub(crate) fn expand_sram_models(
    source: &str,
    models: &BTreeMap<String, String>,
    limits: &ResourceLimits,
) -> Result<String> {
    let tokens = tokens::lex(source, Format::Verilog, limits)?;
    let netlist = parse(&tokens, source, limits)?;
    let mut names: BTreeSet<_> = tokens
        .iter()
        .filter(|t| verilog_identifier(t.text))
        .map(|t| tokens::name(t.text).to_owned())
        .collect();
    let model_tokens = models
        .iter()
        .map(|(name, source)| Ok((name.as_str(), tokens::lex(source, Format::Verilog, limits)?)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    let mut edits = Vec::new();
    let mut index = 0;
    let mut expanded_bytes = source.len();
    for inst in &netlist.instances {
        let Some(model) = models.get(inst.master) else {
            continue;
        };
        let body_tokens = directives(&model_tokens[inst.master], model)?;
        let parsed = parse(body_tokens, model, limits)?;
        if parsed.module != inst.master || parsed.ports.len() != inst.connections.len() {
            return Err(invalid(format!(
                "LEC model interface differs for {}",
                inst.master
            )));
        }
        let (_, contents) = statement(&body_tokens[2..])?;
        let start = contents[0].start;
        let end = contents
            .iter()
            .find(|t| t.text == "endmodule")
            .ok_or_else(|| invalid("missing LEC model endmodule"))?
            .start;
        let prefix = unique(&mut names, "__rusteda_lec_sram_", &mut index);
        let mut allocate = |old: &str| {
            let candidate = format!("{prefix}_{}", tokens::name(old));
            let name = if names.insert(candidate.clone()) {
                candidate
            } else {
                unique(&mut names, "__rusteda_lec_net_", &mut index)
            };
            if identifier(&name) {
                name
            } else {
                format!("\\{name} ")
            }
        };
        let renames: BTreeMap<_, _> = parsed
            .sizes()
            .keys()
            .map(|&name| (name, allocate(name)))
            .collect();
        let mut body_edits = Vec::new();
        for wire in &parsed.wires {
            reference_edits(&wire.names, &renames, &mut body_edits);
        }
        for assign in &parsed.assigns {
            for (lhs, rhs) in &assign.pairs {
                reference_edits(lhs, &renames, &mut body_edits);
                reference_edits(rhs, &renames, &mut body_edits);
            }
        }
        for inner in &parsed.instances {
            let name = inner.statement[1];
            body_edits.push((name.start, name.end, allocate(inner.name)));
            for conn in &inner.connections {
                reference_edits(conn.expression, &renames, &mut body_edits);
            }
        }
        for (from, to, _) in &mut body_edits {
            *from -= start;
            *to -= start;
        }
        let mut expanded = String::new();
        for port in parsed.ports.values() {
            let connection = inst
                .connections
                .iter()
                .find(|c| c.pin == Some(port.name))
                .and_then(|c| c.expression.first().zip(c.expression.last()))
                .ok_or_else(|| {
                    invalid(format!("missing LEC model pin {}.{}", inst.name, port.name))
                })?;
            let external = &source[connection.0.start..connection.1.end];
            let internal = &renames[port.name];
            let range = port
                .range
                .map_or(String::new(), |[a, b]| format!("[{a}:{b}] "));
            writeln!(expanded, "wire {range}{internal};").unwrap();
            let (lhs, rhs) = match port.direction {
                Direction::Input => (internal.as_str(), external),
                Direction::Output => (external, internal.as_str()),
                Direction::Inout => return Err(invalid("unexpected bidirectional LEC model pin")),
            };
            writeln!(expanded, "assign {lhs} = {rhs} ;").unwrap();
        }
        expanded.push_str(&apply_edits(&model[start..end], body_edits, limits)?);
        let from = inst.statement[0].start;
        let to = after_statement(source, inst.statement)?;
        expanded_bytes = expanded_bytes
            .saturating_sub(to - from)
            .saturating_add(expanded.len());
        if expanded_bytes as u64 > limits.max_text_bytes {
            return Err(Error::new(
                "DESIGN_BUDGET",
                "expanded LEC netlist exceeds text budget",
            ));
        }
        edits.push((from, to, expanded));
    }
    apply_edits(source, edits, limits)
}

fn colliding_port_bit<'a>(wire: &'a str, netlist: &Netlist<'_, '_>) -> Option<&'a str> {
    let bit = wire.strip_prefix('\\')?;
    let (name, index) = bit.strip_suffix(']')?.rsplit_once('[')?;
    let i: i32 = index.parse().ok()?;
    let port = netlist.ports.get(name)?;
    let [a, b] = port.range?;
    (port.direction == Direction::Output
        && (a.min(b)..=a.max(b)).contains(&i)
        && index == i.to_string())
    .then_some(bit)
}

fn unique(names: &mut BTreeSet<String>, prefix: &str, index: &mut usize) -> String {
    loop {
        let name = format!("{prefix}{index}");
        *index += 1;
        if names.insert(name.clone()) {
            return name;
        }
    }
}

fn after_statement(source: &str, statement: &[Token<'_>]) -> Result<usize> {
    let end = statement
        .last()
        .ok_or_else(|| invalid("empty edited statement"))?
        .end;
    // The parser already found the terminator. Skip trivia, which may contain semicolons.
    let mut tail = &source[end..];
    loop {
        tail = tail.trim_start();
        if let Some(comment) = tail.strip_prefix("//") {
            tail = comment
                .get(comment.find('\n').unwrap_or(comment.len())..)
                .unwrap_or("");
        } else if let Some(comment) = tail.strip_prefix("/*") {
            tail = comment
                .find("*/")
                .map(|i| &comment[i + 2..])
                .ok_or_else(|| invalid("unclosed netlist comment"))?;
        } else if tail.starts_with(';') {
            return Ok(source.len() - tail.len() + 1);
        } else {
            return Err(invalid("edited statement is missing terminator"));
        }
    }
}

fn reference(name: &str) -> String {
    if name.starts_with('\\') {
        format!("{name} ")
    } else {
        name.into()
    }
}

fn mapped_scalar(tokens: &[Token<'_>], substitutions: &BTreeMap<&str, String>) -> Option<String> {
    if let [token] = tokens
        && let Some(s) = substitutions.get(token.text)
    {
        return Some(s.clone());
    }
    scalar(tokens)
}

fn reference_edits(
    tokens: &[Token<'_>],
    substitutions: &BTreeMap<&str, String>,
    edits: &mut Vec<(usize, usize, String)>,
) {
    for token in tokens {
        if let Some(new) = substitutions.get(token.text) {
            edits.push((token.start, token.end, new.clone()));
        }
    }
}

#[cfg(test)]
mod sram_tests {
    use super::*;

    #[test]
    fn lec_expansion_scopes_instances_and_escaped_state_nets() {
        let source = "module top(input clk, input [1:0] a, output [1:0] y, z);
          memory m0 (.CLK(clk), .ADDR(a), .DOUT(y));
          memory m1 (.CLK(clk), .ADDR(a), .DOUT(z));
        endmodule";
        let model = r"module memory(input CLK, input [1:0] ADDR, output [1:0] DOUT);
          wire \state[0][0] ;
          DFF r0 (.CLK(CLK), .D(ADDR[0]), .Q(\state[0][0] ));
          assign DOUT[0] = \state[0][0] ;
          assign DOUT[1] = ADDR[1];
        endmodule";
        let limits = ResourceLimits::default();
        let expanded = expand_sram_models(
            source,
            &BTreeMap::from([("memory".into(), model.into())]),
            &limits,
        )
        .unwrap();
        assert_eq!(expanded.matches("DFF ").count(), 2);
        assert!(expanded.contains(r"\__rusteda_lec_sram_0_state[0][0] "));
        assert!(expanded.contains(r"\__rusteda_lec_sram_1_state[0][0] "));
        assert!(expanded.contains("assign y = __rusteda_lec_sram_0_DOUT"));
        assert!(expanded.contains("assign z = __rusteda_lec_sram_1_DOUT"));
        let tokens = tokens::lex(&expanded, Format::Verilog, &limits).unwrap();
        let linked = parse(&tokens, &expanded, &limits).unwrap();
        assert!(linked.instances.iter().all(|i| i.master == "DFF"));
    }
}

#[cfg(test)]
mod analog_tests {
    use super::*;

    #[test]
    fn both_direct_and_synthesized_pin_connections_fold_the_cut() {
        let pin = CellPin {
            cell: "TIE".into(),
            pin: "Q".into(),
        };
        let buffer = BufferCell {
            cell: "BUF".into(),
            input: "A".into(),
            output: "Y".into(),
        };
        let analog = BTreeMap::from([("ADC".into(), BTreeSet::from(["vin".into()]))]);
        for signal in ["vin", "__rustsys_macro_cut_2"] {
            let source = format!(
                "module top(input vin, input d, output q);
            wire __rustsys_macro_cut_2;
            ADC u (.vin({signal}));
            assign __rustsys_macro_cut_2 = vin;
            assign q = d;
            endmodule"
            );
            let out = sanitize(
                &source,
                &ResourceLimits::default(),
                &buffer,
                &pin,
                &pin,
                &analog,
            )
            .unwrap();
            assert!(out.contains(".vin(vin)"), "{out}");
            assert!(!out.contains("__rustsys_macro_cut_2"));
            assert_eq!(out.matches("BUF ").count(), 1);
            assert!(out.contains(".A(d)"));
        }
    }
}
