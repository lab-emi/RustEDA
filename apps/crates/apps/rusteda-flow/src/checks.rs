// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA contributors

//! Bounded native checks over standard design artifacts and native reports.

#![deny(unsafe_code)]

mod def;
pub(crate) mod lef;
mod power_grid;
mod tokens;
mod verilog;

use crate::{
    design::{REPORT_SCHEMA, ResourceLimits, read_text},
    error::{Error, Result},
};
pub use power_grid::power_grid;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt::Write,
    path::Path,
};
use tokens::{Format, Token};
pub(crate) use verilog::{
    BufferCell, CellPin, bind_sram_ports, expand_sram_models, rtl_includes, sanitize,
    validate_control_ports,
};
use verilog::{Direction, Netlist};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Diagnostic {
    pub code: String,
    pub message: String,
}

impl From<Error> for Diagnostic {
    fn from(error: Error) -> Self {
        Self {
            code: error.code.into(),
            message: error.message,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CheckReport {
    pub schema: String,
    pub check: String,
    pub ok: bool,
    pub python_subprocesses: u32,
    pub metrics: Value,
    pub details: Value,
    pub error: Option<Diagnostic>,
}

impl CheckReport {
    fn new(check: &str, metrics: Value, details: Value, error: Option<Diagnostic>) -> Self {
        Self {
            schema: REPORT_SCHEMA.into(),
            check: check.into(),
            ok: error.is_none(),
            python_subprocesses: 0,
            metrics,
            details,
            error,
        }
    }
}

fn failed(code: &'static str, message: impl Into<String>) -> Diagnostic {
    Error::new(code, message).into()
}

pub fn netlist_assigns(
    netlist: &Path,
    allow_const: bool,
    limits: &ResourceLimits,
) -> Result<CheckReport> {
    let source = read_text(netlist, limits)?;
    let tokens = tokens::lex(&source, Format::Verilog, limits)?;
    let netlist = verilog::parse(&tokens, &source, limits)?;
    let mut constants = 0;
    let mut previous = 0;
    let mut line = 1;
    let mut rows = Vec::new();
    for assign in &netlist.assigns {
        let start = assign.statement[0].start;
        line += source[previous..start]
            .bytes()
            .filter(|&b| b == b'\n')
            .count();
        previous = start;
        let constant = assign.pairs.iter().all(|(_, rhs)| verilog::constant(rhs));
        constants += usize::from(constant);
        let pairs = assign
            .pairs
            .iter()
            .map(|(lhs, rhs)| {
                json!({
                    "lhs": expression_text(&source, lhs),
                    "rhs": expression_text(&source, rhs),
                    "constant": verilog::constant(rhs),
                })
            })
            .collect::<Vec<_>>();
        rows.push(json!({"line": line, "kind": if constant {"constant"} else {"signal"}, "assignments": pairs}));
    }
    let count = rows.len();
    let forbidden = count - if allow_const { constants } else { 0 };
    Ok(CheckReport::new(
        "check-netlist-assigns",
        json!({
            "assign_statements": count, "constant_assign_statements": constants,
            "signal_assign_statements": count - constants, "forbidden_assign_statements": forbidden
        }),
        json!({"module": netlist.module, "allow_const": allow_const, "statements": rows}),
        (forbidden > 0).then(|| {
            failed(
                "NETLIST_ASSIGNS",
                format!("found {forbidden} forbidden assign statement(s)"),
            )
        }),
    ))
}

fn expression_text<'a>(source: &'a str, expression: &[Token<'_>]) -> &'a str {
    match (expression.first(), expression.last()) {
        (Some(a), Some(b)) => &source[a.start..b.end],
        _ => "",
    }
}

fn masters(
    lef_files: &[&Path],
    liberty: &[&Path],
    limits: &ResourceLimits,
) -> Result<BTreeMap<String, lef::Cell>> {
    let mut result = BTreeMap::new();
    for file in lef_files {
        for (name, cell) in lef::parse(&read_text(file, limits)?, limits)?.masters {
            if result.insert(name.clone(), cell).is_some() {
                return Err(Error::new(
                    "CHECK_LEF",
                    format!("duplicate LEF master {name}"),
                ));
            }
            limits.records(result.len(), "library masters")?;
        }
    }
    for path in liberty {
        lef::merge_liberty(&mut result, &read_text(path, limits)?, limits)?;
        limits.records(result.len(), "library masters")?;
    }
    Ok(result)
}

#[derive(Default)]
struct NetUse {
    drivers: BTreeSet<String>,
    sinks: BTreeSet<String>,
    source: bool,
}

struct Connectivity {
    nets: BTreeMap<String, NetUse>,
    floating: Vec<Value>,
    outputs: BTreeSet<String>,
    aliases: BTreeMap<String, BTreeSet<String>>,
    pin_uses: usize,
}

impl Connectivity {
    fn net(&mut self, name: String, limits: &ResourceLimits) -> Result<&mut NetUse> {
        if self.nets.len() >= limits.max_records && !self.nets.contains_key(&name) {
            limits.records(self.nets.len() + 1, "connectivity nets")?;
        }
        Ok(self.nets.entry(name).or_default())
    }
}

fn signals(
    expression: &[Token<'_>],
    decls: &BTreeMap<&str, Option<[i32; 2]>>,
    limits: &ResourceLimits,
) -> Result<Vec<Option<String>>> {
    let mut result = Vec::new();
    append_signals(expression, decls, limits, &mut result, 0)?;
    Ok(result)
}

fn append_signals(
    expression: &[Token<'_>],
    decls: &BTreeMap<&str, Option<[i32; 2]>>,
    limits: &ResourceLimits,
    result: &mut Vec<Option<String>>,
    depth: usize,
) -> Result<()> {
    if expression.is_empty() {
        return Ok(());
    }
    if depth > 64 {
        return Err(Error::new(
            "DESIGN_BUDGET",
            "Verilog concatenation nesting exceeds 64",
        ));
    }
    if let [first, inner @ .., last] = expression
        && first.text == "{"
        && last.text == "}"
    {
        let pieces = verilog::split(inner, ",")?;
        if pieces.is_empty() {
            return Err(Error::new("CHECK_VERILOG", "empty concatenation"));
        }
        for piece in pieces {
            append_signals(piece, decls, limits, result, depth + 1)?;
        }
        return Ok(());
    }
    if verilog::constant(expression) {
        let width = expression[0]
            .text
            .split_once('\'')
            .and_then(|(width, _)| (!width.is_empty()).then_some(width))
            .map(|width| width.replace('_', "").parse::<usize>())
            .transpose()
            .map_err(|_| Error::new("CHECK_VERILOG", "invalid constant width"))?
            .unwrap_or(1);
        if width == 0 {
            return Err(Error::new("CHECK_VERILOG", "zero-width constant"));
        }
        let size = result.len().saturating_add(width);
        limits.records(size, "connection width")?;
        result.resize(size, None);
        return Ok(());
    }
    let Some(name) = verilog::scalar(expression) else {
        return Err(Error::new(
            "CHECK_VERILOG",
            "expected a structural net or known constant",
        ));
    };
    let range = decls.get(name.as_str()).copied().flatten();
    limits.records(
        result.len().saturating_add(verilog::width(range)),
        "connection width",
    )?;
    result.extend(verilog::bit_names(&name, range).into_iter().map(Some));
    Ok(())
}

fn display(name: &str) -> &str {
    tokens::name(name)
}

pub(crate) type MasterBuses = BTreeMap<String, BTreeMap<String, [i32; 2]>>;

fn instance_pins(
    graph: &mut Connectivity,
    instance: &verilog::Instance<'_, '_>,
    cell: &lef::Cell,
    buses: Option<&BTreeMap<String, [i32; 2]>>,
    decls: &BTreeMap<&str, Option<[i32; 2]>>,
    limits: &ResourceLimits,
) -> Result<()> {
    let directions = || {
        Error::new(
            "CHECK_PIN_DIRECTIONS",
            format!(
                "{} ({}): missing or ambiguous pin directions",
                display(instance.name),
                display(instance.master)
            ),
        )
    };
    let positional = instance.connections.iter().any(|c| c.pin.is_none());
    if positional && !primitive(display(instance.master)) {
        return Err(Error::new(
            "CHECK_PIN_DIRECTIONS",
            format!(
                "{}: use named connections for library masters",
                display(instance.name)
            ),
        ));
    }
    graph.pin_uses = graph.pin_uses.saturating_add(cell.pins.len());
    limits.records(graph.pin_uses, "connectivity pins")?;
    let mut resolved = resolve_connections(instance, cell, buses, decls, limits)?;
    for pin in &cell.pins {
        if pin.supply {
            continue;
        }
        let direction = pin.direction.ok_or_else(directions)?;
        let label = format!("{}/{}", display(instance.name), pin.name);
        let net = match resolved.remove(pin.name.as_str()) {
            Some(Some(net)) => net,
            Some(None) => {
                if direction != Direction::Input {
                    let kind = match direction {
                        Direction::Inout => "inout",
                        _ => "output",
                    };
                    return Err(Error::new(
                        "CHECK_VERILOG",
                        format!("{kind} {label} is tied to a literal"),
                    ));
                }
                continue;
            }
            None => {
                if direction != Direction::Output {
                    graph.floating.push(json!({"instance": display(instance.name), "master": display(instance.master), "pin": pin.name}));
                }
                continue;
            }
        };
        let entry = graph.net(net, limits)?;
        if direction != Direction::Input {
            entry.source = true;
            entry.drivers.insert(label.clone());
        }
        if direction != Direction::Output {
            entry.sinks.insert(label);
        }
    }
    Ok(())
}

fn resolve_connections<'a>(
    instance: &verilog::Instance<'_, '_>,
    cell: &'a lef::Cell,
    buses: Option<&BTreeMap<String, [i32; 2]>>,
    decls: &BTreeMap<&str, Option<[i32; 2]>>,
    limits: &ResourceLimits,
) -> Result<BTreeMap<&'a str, Option<String>>> {
    let pins: BTreeSet<_> = cell.pins.iter().map(|p| p.name.as_str()).collect();
    let mut groups = BTreeMap::<&str, Vec<(i32, &str)>>::new();
    for pin in &cell.pins {
        if let Some((base, index)) = pin.name.strip_suffix(']').and_then(|s| s.rsplit_once('['))
            && let Ok(index) = index.parse::<i32>()
        {
            groups.entry(base).or_default().push((index, &pin.name));
        }
    }
    let mut resolved = BTreeMap::new();
    for (i, conn) in instance.connections.iter().enumerate() {
        let name = conn
            .pin
            .map(display)
            .or_else(|| cell.pins.get(i).map(|p| p.name.as_str()))
            .ok_or_else(|| {
                Error::new(
                    "CHECK_PIN_DIRECTIONS",
                    format!("extra terminal on {}", instance.name),
                )
            })?;
        let group;
        let pin_names = if let Some(&pin) = pins.get(name) {
            group = vec![pin];
            &group
        } else if let Some(bits) = groups.get(name) {
            if let Some(&[msb, lsb]) = buses.and_then(|b| b.get(name)) {
                let expected = usize::try_from(msb.abs_diff(lsb))
                    .unwrap_or(usize::MAX)
                    .saturating_add(1);
                if expected != bits.len() {
                    return Err(Error::new(
                        "CHECK_PIN_DIRECTIONS",
                        format!("{name} has a different width in its LEF and pin-bus binding"),
                    ));
                }
                let ordered: BTreeMap<_, _> = bits.iter().copied().collect();
                group = verilog::bit_indices([msb, lsb])
                    .map(|bit| {
                        ordered.get(&bit).copied().ok_or_else(|| {
                            Error::new(
                                "CHECK_PIN_DIRECTIONS",
                                format!("pin {name}[{bit}] is missing from LEF"),
                            )
                        })
                    })
                    .collect::<Result<Vec<_>>>()?;
            } else {
                group = bits.iter().map(|(_, pin)| *pin).collect();
            }
            &group
        } else {
            return Err(Error::new(
                "CHECK_PIN_DIRECTIONS",
                format!("unknown pin {}/{name}", instance.name),
            ));
        };
        let mut nets = signals(conn.expression, decls, limits)?;
        if nets.is_empty() {
            continue;
        }
        if nets.len() != pin_names.len() {
            if verilog::constant(conn.expression) {
                nets.resize(pin_names.len(), None);
            } else {
                return Err(Error::new(
                    "CHECK_PIN_DIRECTIONS",
                    format!(
                        "{}/{name}: {} connected bits for {} library pins",
                        instance.name,
                        nets.len(),
                        pin_names.len()
                    ),
                ));
            }
        }
        for (&pin, net) in pin_names.iter().zip(nets) {
            if resolved.insert(pin, net).is_some() {
                return Err(Error::new(
                    "CHECK_PIN_DIRECTIONS",
                    format!("repeated terminal {}/{pin}", instance.name),
                ));
            }
        }
    }
    Ok(resolved)
}

fn primitive(master: &str) -> bool {
    matches!(
        master,
        "buf" | "not" | "and" | "nand" | "or" | "nor" | "xor" | "xnor"
    )
}

fn primitive_cell(instance: &verilog::Instance<'_, '_>) -> lef::Cell {
    let pins = instance
        .connections
        .iter()
        .enumerate()
        .map(|(i, conn)| lef::Pin {
            name: conn
                .pin
                .map(display)
                .map_or_else(|| i.to_string(), str::to_owned),
            direction: Some(if i == 0 {
                Direction::Output
            } else {
                Direction::Input
            }),
            supply: false,
            bbox: None,
        })
        .collect();
    lef::Cell {
        pins,
        ..Default::default()
    }
}

pub fn disconnected_pins(
    netlist: &Path,
    lef_files: &[&Path],
    liberty: &[&Path],
    maximum: usize,
    limits: &ResourceLimits,
) -> Result<CheckReport> {
    disconnected_pins_with_buses(
        netlist,
        lef_files,
        liberty,
        maximum,
        limits,
        &MasterBuses::new(),
    )
}

pub(crate) fn disconnected_pins_with_buses(
    netlist: &Path,
    lef_files: &[&Path],
    liberty: &[&Path],
    maximum: usize,
    limits: &ResourceLimits,
    pin_buses: &MasterBuses,
) -> Result<CheckReport> {
    let library = masters(lef_files, liberty, limits)?;
    let source = read_text(netlist, limits)?;
    let tokens = tokens::lex(&source, Format::Verilog, limits)?;
    let verilog = verilog::parse(&tokens, &source, limits)?;
    let decls = verilog.sizes();
    let mut graph = Connectivity {
        nets: BTreeMap::new(),
        floating: Vec::new(),
        outputs: BTreeSet::new(),
        aliases: BTreeMap::new(),
        pin_uses: 0,
    };
    for port in verilog.ports.values() {
        for name in verilog::bit_names(port.name, port.range) {
            let net = graph.net(name.clone(), limits)?;
            if port.direction != Direction::Output {
                net.source = true;
                net.drivers.insert(format!("port:{}", display(&name)));
            }
            if port.direction == Direction::Output {
                net.sinks.insert(format!("port:{}", display(&name)));
                graph.outputs.insert(name);
            }
        }
    }
    for instance in &verilog.instances {
        let master = display(instance.master);
        if let Some(cell) = library.get(master) {
            instance_pins(
                &mut graph,
                instance,
                cell,
                pin_buses.get(master),
                &decls,
                limits,
            )?;
        } else if primitive(master)
            && instance.connections.len() >= 2
            && instance.connections.iter().all(|c| c.pin.is_none())
        {
            instance_pins(
                &mut graph,
                instance,
                &primitive_cell(instance),
                None,
                &decls,
                limits,
            )?;
        } else {
            return Err(Error::new(
                "CHECK_PIN_DIRECTIONS",
                format!(
                    "{}: provide a LEF or Liberty pin model for {master}",
                    display(instance.name)
                ),
            ));
        }
    }
    add_assigns(&mut graph, &verilog, &decls, limits)?;
    let mut driven: BTreeSet<_> = graph
        .nets
        .iter()
        .filter(|(_, net)| net.source)
        .map(|(name, _)| name.as_str())
        .collect();
    let mut queue: VecDeque<_> = driven.iter().copied().collect();
    while let Some(net) = queue.pop_front() {
        if let Some(sinks) = graph.aliases.get(net) {
            for target in sinks {
                if driven.insert(target) {
                    queue.push_back(target);
                }
            }
        }
    }
    let undriven: Vec<_> = graph
        .nets
        .iter()
        .filter(|(name, net)| !net.sinks.is_empty() && !driven.contains(name.as_str()))
        .map(|(name, net)| json!({"net": display(name), "sinks": net.sinks}))
        .collect();
    let disconnected: Vec<_> = graph
        .outputs
        .iter()
        .filter(|name| !driven.contains(name.as_str()))
        .map(|name| display(name))
        .collect();
    let multiple: Vec<_> = graph
        .nets
        .iter()
        .filter(|(_, net)| net.drivers.len() > 1)
        .map(|(name, net)| json!({"net": display(name), "drivers": net.drivers}))
        .collect();
    let disconnected_count = graph.floating.len() + undriven.len() + disconnected.len();
    let error = if disconnected_count > maximum || !multiple.is_empty() {
        Some(failed(
            "DISCONNECTED_PINS",
            format!(
                "{disconnected_count} connectivity finding(s) with limit {maximum}, {} multi-driven net(s)",
                multiple.len()
            ),
        ))
    } else {
        None
    };
    Ok(CheckReport::new(
        "check-disconnected-pins",
        json!({
            "floating_input_pins": graph.floating.len(), "undriven_nets": undriven.len(),
            "disconnected_output_ports": disconnected.len(), "multi_driven_nets": multiple.len()
        }),
        json!({"module": verilog.module, "maximum": maximum, "floating_input_pins": graph.floating,
        "undriven_nets": undriven, "disconnected_output_ports": disconnected, "multi_driven_nets": multiple}),
        error,
    ))
}

fn add_assigns(
    graph: &mut Connectivity,
    verilog: &Netlist<'_, '_>,
    decls: &BTreeMap<&str, Option<[i32; 2]>>,
    limits: &ResourceLimits,
) -> Result<()> {
    let mut count = 0usize;
    for assign in &verilog.assigns {
        for (lhs, rhs) in &assign.pairs {
            let left = signals(lhs, decls, limits)?;
            let right = signals(rhs, decls, limits)?;
            let constant = verilog::constant(rhs);
            if left.is_empty() || (!constant && left.len() != right.len()) {
                return Err(Error::new(
                    "CHECK_VERILOG",
                    "unsupported structural assign widths",
                ));
            }
            count = count.saturating_add(left.len());
            limits.records(count, "connectivity assign bits")?;
            for (i, dest) in left.into_iter().enumerate() {
                let dest = dest.ok_or_else(|| {
                    Error::new("CHECK_VERILOG", "assign destination is a literal")
                })?;
                let label = format!("assign:{count}:{i}");
                let net = graph.net(dest.clone(), limits)?;
                net.drivers.insert(label);
                if let Some(Some(src)) = right.get(i) {
                    graph
                        .net(src.clone(), limits)?
                        .sinks
                        .insert(format!("assign:{}", display(&dest)));
                    graph.aliases.entry(src.clone()).or_default().insert(dest);
                } else {
                    net.source = true;
                }
            }
        }
    }
    Ok(())
}

pub fn wirelength(
    def_file: &Path,
    lef_files: &[&Path],
    maximum: Option<f64>,
    limits: &ResourceLimits,
) -> Result<CheckReport> {
    if maximum.is_some_and(|v| !v.is_finite() || v < 0.0) {
        return Err(Error::new(
            "CHECK_LIMIT",
            "wirelength ceiling must be finite and nonnegative",
        ));
    }
    let lib = masters(lef_files, &[], limits)?;
    let source = read_text(def_file, limits)?;
    let def = def::parse(&source, limits, true)?;
    let report = def::wirelength(&def, &lib)?;
    let (metric, measured) = if report.routed_nets == 0 {
        ("total_hpwl_um", report.total_hpwl_um)
    } else {
        (
            "total_routed_wirelength_um",
            report.total_routed_wirelength_um,
        )
    };
    let error = if report.unplaced_terminals > 0 {
        Some(failed(
            "WIRELENGTH_UNPLACED",
            format!("{} terminals are unplaced", report.unplaced_terminals),
        ))
    } else {
        maximum.filter(|limit| measured > *limit).map(|limit| {
            failed(
                "WIRELENGTH_LIMIT",
                format!("{metric} {measured} exceeds {limit} µm"),
            )
        })
    };
    let metrics = json!({
        "total_hpwl_um": report.total_hpwl_um, "total_routed_wirelength_um": report.total_routed_wirelength_um,
        "total_vias": report.total_vias, "routed_nets": report.routed_nets
    });
    let mut details = serde_json::to_value(report)?;
    details["max_wirelength_um"] = json!(maximum);
    details["threshold_metric"] = json!(metric);
    Ok(CheckReport::new(
        "report-wirelength",
        metrics,
        details,
        error,
    ))
}

pub enum CellSource<'a> {
    Def(&'a Path),
    Netlist(&'a Path),
}

pub fn cell_frequency(
    source: CellSource<'_>,
    lef_files: &[&Path],
    liberty: &[&Path],
    limits: &ResourceLimits,
) -> Result<CheckReport> {
    let library = masters(lef_files, liberty, limits)?;
    let mut counts = BTreeMap::<String, usize>::new();
    match source {
        CellSource::Def(path) => {
            let source = read_text(path, limits)?;
            let def = def::parse(&source, limits, false)?;
            for instance in def.components.values() {
                *counts.entry(instance.master.into()).or_default() += 1;
            }
        }
        CellSource::Netlist(path) => {
            let source = read_text(path, limits)?;
            let tokens = tokens::lex(&source, Format::Verilog, limits)?;
            for instance in verilog::parse(&tokens, &source, limits)?.instances {
                *counts.entry(display(instance.master).into()).or_default() += 1;
            }
        }
    }
    let mut rows = Vec::new();
    let mut area = 0.0;
    let mut unknown_sizes = 0usize;
    let mut total = 0;
    let mut classes: BTreeMap<&str, usize> = [
        "comb", "seq", "buffer", "inverter", "tap", "decap", "filler", "tie", "macro",
    ]
    .into_iter()
    .map(|name| (name, 0))
    .collect();
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_unstable_by(|(a, ac), (b, bc)| bc.cmp(ac).then(a.cmp(b)));
    for (name, count) in counts {
        let cell = library.get(&name);
        let class = cell_class(&name, cell);
        *classes.entry(class).or_default() += count;
        let cell_area = cell.and_then(|m| m.size).map(|[a, b]| a * b);
        if let Some(cell_area) = cell_area {
            area += cell_area * count as f64;
        } else {
            unknown_sizes += count;
        }
        total += count;
        rows.push(
            json!({"master": name, "count": count, "class": class, "cell_area_um2": cell_area,
            "total_area_um2": cell_area.map(|area| area * count as f64)}),
        );
    }
    let error = (!lef_files.is_empty() && unknown_sizes != 0).then(|| {
        failed(
            "CELL_AREA_MISSING",
            format!("{unknown_sizes} instance(s) lack LEF dimensions"),
        )
    });
    Ok(CheckReport::new(
        "report-cell-frequency",
        json!({"total_instances": total, "unique_masters": rows.len(), "known_cell_area_um2": area,
            "total_cell_area_um2": (unknown_sizes == 0).then_some(area), "instances_without_area": unknown_sizes}),
        json!({"cells": rows, "classes": classes}),
        error,
    ))
}

fn cell_class(name: &str, cell: Option<&lef::Cell>) -> &'static str {
    let class = cell.map_or("", |cell| cell.class.as_str());
    let name = name.to_ascii_lowercase();
    let role = name
        .rsplit_once("__")
        .map_or(name.as_str(), |(_, role)| role);
    let role = role.strip_prefix("sg13g2_").unwrap_or(role);
    if class.starts_with("BLOCK")
        || (cell.is_none()
            && ["ram", "sram", "rm_", "macro"]
                .iter()
                .any(|s| role.starts_with(s)))
    {
        "macro"
    } else if class.contains("WELLTAP") || role.contains("tap") || role.starts_with("filltie") {
        "tap"
    } else if role.contains("decap") {
        "decap"
    } else if class.contains("SPACER") || role.starts_with("fill") {
        "filler"
    } else if class.contains("TIE") || role.starts_with("tie") || role.starts_with("conb") {
        "tie"
    } else if cell.is_some_and(|cell| cell.sequential)
        || ["df", "sdff", "sdf", "dlat", "latch", "dlxt", "edfx"]
            .iter()
            .any(|s| role.starts_with(s))
    {
        "seq"
    } else if role.starts_with("buf") || role.starts_with("clkbuf") {
        "buffer"
    } else if role.starts_with("inv") || role.starts_with("clkinv") {
        "inverter"
    } else {
        "comb"
    }
}

pub(crate) fn netlist_footprint(
    text: &str,
    library: &BTreeMap<String, lef::Cell>,
    limits: &ResourceLimits,
) -> Result<(f64, usize, BTreeMap<String, String>)> {
    let tokens = tokens::lex(text, Format::Verilog, limits)?;
    let netlist = verilog::parse(&tokens, text, limits)?;
    let mut area = 0.0;
    let mut instances = BTreeMap::new();
    for instance in &netlist.instances {
        let master = display(instance.master);
        let [w, h] = library
            .get(master)
            .and_then(|cell| cell.size)
            .ok_or_else(|| Error::new("FLOORPLAN_MASTER", format!("{master} has no LEF size")))?;
        area += w * h;
        instances.insert(display(instance.name).into(), master.into());
    }
    let io = netlist
        .ports
        .values()
        .map(|port| verilog::width(port.range))
        .sum();
    Ok((area, io, instances))
}

pub(crate) fn clock_port_from_sdc(sdc: &str) -> Result<Option<&str>> {
    let mut clocks = BTreeSet::new();
    for line in sdc.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.split_whitespace().next() != Some("create_clock") {
            continue;
        }
        let Some((_, tail)) = line.split_once("[get_ports") else {
            continue;
        };
        let Some((port, _)) = tail.split_once(']') else {
            continue;
        };
        let port = port.trim().trim_matches(['{', '}']).trim();
        if crate::design::identifier(port) {
            clocks.insert(port);
        }
    }
    if clocks.len() > 1 {
        return Err(Error::new(
            "DESIGN_CLOCK",
            "set clock_port to select a CTS clock when the SDC declares several",
        ));
    }
    Ok(clocks.first().copied())
}

// These stages can be disabled in the design, but their absence is part of the verdict.
pub(crate) const LOGIC_REPORTS: &[&str] = &["lint", "lec", "lec_routed"];

pub(crate) const REQUIRED_REPORTS: &[&str] = &[
    "drc",
    "drc_main",
    "drc_antenna",
    "lvs",
    "check_latchup",
    "check_density",
    "check_disconnected_pins",
    "check_netlist_assigns",
    "report_wirelength",
    "report_cell_frequency",
    "sta",
    "power",
    "ir_drop",
    "check_power_grid",
];

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Verdict {
    Passed,
    Partial,
    Failed,
    Missing,
    Skipped,
    Blocked,
}

impl Verdict {
    fn label(self) -> &'static str {
        match self {
            Self::Passed => "Passed",
            Self::Partial => "Partial",
            Self::Failed => "Failed",
            Self::Missing => "Missing",
            Self::Skipped => "Skipped",
            Self::Blocked => "Blocked",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Evidence {
    pub verdict: Verdict,
    pub metrics: Value,
    pub error: Option<Diagnostic>,
}

impl Evidence {
    pub(crate) fn skipped() -> Self {
        Self {
            verdict: Verdict::Skipped,
            metrics: Value::Null,
            error: Some(failed(
                "CHECK_SKIPPED",
                "disabled or outside the selected stages",
            )),
        }
    }
}

pub(crate) fn manufacturability(
    mut evidence: BTreeMap<String, Evidence>,
    referee: bool,
) -> (CheckReport, String) {
    for &step in REQUIRED_REPORTS
        .iter()
        .chain(LOGIC_REPORTS)
        .chain(referee.then_some(&"referee"))
    {
        evidence.entry(step.to_string()).or_insert(Evidence {
            verdict: Verdict::Missing,
            metrics: Value::Null,
            error: None,
        });
    }
    let passed = evidence
        .values()
        .filter(|row| row.verdict == Verdict::Passed)
        .count();
    let partial = evidence
        .values()
        .filter(|row| row.verdict == Verdict::Partial)
        .count();
    let missing = evidence
        .values()
        .filter(|row| row.verdict == Verdict::Missing)
        .count();
    let skipped_checks: Vec<_> = evidence
        .iter()
        .filter(|(_, row)| row.verdict == Verdict::Skipped)
        .map(|(id, _)| id)
        .collect();
    let skipped = skipped_checks.len();
    let failed_count = evidence.len() - passed - missing - partial - skipped;
    let (verdict, error) = if missing + failed_count > 0 {
        (
            "failed",
            Some(failed(
                "MANUFACTURABILITY_INCOMPLETE",
                format!("{missing} missing and {failed_count} failed or blocked checks"),
            )),
        )
    } else if partial + skipped > 0 {
        (
            "partial",
            Some(failed(
                "MANUFACTURABILITY_PARTIAL",
                format!("{partial} partial and {skipped} skipped checks"),
            )),
        )
    } else {
        ("passed", None)
    };
    let mut markdown = String::from(
        "# Manufacturability\n\n| Check | Verdict | Evidence |\n| --- | --- | --- |\n",
    );
    for (name, row) in &evidence {
        let mut detail = match &row.error {
            Some(error) => format!("{} {}", error.code, error.message),
            None => row
                .metrics
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(_, v)| v.is_number() || v.is_boolean())
                .map(|(k, v)| format!("{} {v}", k.replace('_', " ")))
                .collect::<Vec<_>>()
                .join(", "),
        };
        if name == "sta" {
            for corner in ["tt", "ss", "ff"] {
                let metrics = &row.metrics[corner]["metrics"];
                if let Some(status) = metrics["drv_status"].as_str() {
                    if !detail.is_empty() {
                        detail.push_str(", ");
                    }
                    let _ = write!(detail, "{corner} drv_status={status}");
                    if status == "partial" {
                        let _ = write!(
                            detail,
                            " (unlimited {}, unevaluated {})",
                            metrics["drv_unlimited"], metrics["unevaluated_limit_checks"]
                        );
                    }
                }
            }
        }
        detail = detail.replace('|', "&#124;").replace(['\r', '\n'], " ");
        let _ = writeln!(
            markdown,
            "| {} | {} | {} |",
            name.replace('_', " "),
            row.verdict.label(),
            detail
        );
    }
    let report = CheckReport::new(
        "report-manufacturability",
        json!({"total": evidence.len(), "passed": passed, "partial": partial,
            "skipped": skipped, "skipped_checks":skipped_checks, "failed_or_blocked": failed_count, "missing": missing}),
        json!({"verdict":verdict,"checks": evidence}),
        error,
    );
    (report, markdown)
}
