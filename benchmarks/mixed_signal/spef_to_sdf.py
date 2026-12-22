#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Derive an IEEE 1497 SDF 3.0 delay file from a routed Verilog netlist,
RustROAD-extracted IEEE 1481 SPEF, and Liberty standard-cell timing library.

Computes tree Elmore RC interconnect delays per routed net (`INTERCONNECT`)
and per-cell nominal `IOPATH` delays from the Liberty timing tables so that
`rustsim` and `rusteda-ams` perform genuine post-layout routed-gate + SDF
mixed-signal co-simulation.
"""
from __future__ import annotations

import argparse
import json
import math
import re
import sys
from collections import defaultdict, deque
from pathlib import Path

if __package__:
    from .liberty_timing import LibertyTiming
else:
    from liberty_timing import LibertyTiming

# Driver -> (wire capacitance in pF, sink pins without SPEF pin capacitance)
LoadMap = dict[str, tuple[float, list[str]]]


def parse_spef(
    path: Path,
    loads: LoadMap | None = None,
    sink_cap_pf: dict[str, float] | None = None,
) -> tuple[str, list[tuple[str, str, float]]]:
    """Parse RustROAD IEEE 1481 SPEF and compute Elmore RC delay (ns) for every driver->sink edge.

    When the SPEF omits receiver pin capacitance (`*PIN_CAP NONE`) and `sink_cap_pf`
    provides Liberty input capacitances, those sink capacitances are included at each
    sink node before computing Elmore tree delays.
    """
    text = path.read_text(encoding="utf-8")
    design = "top"
    name_map: dict[str, str] = {}
    section = None
    add_pin_caps = '"PIN_CAP NONE"' in text
    c_scale_pf = None
    r_scale_ohm = None

    def quantity(raw: str, scale: float | None) -> float:
        if scale is None:
            raise ValueError("SPEF data precedes its unit declaration")
        value = float(raw) * scale
        if not math.isfinite(value) or value < 0:
            raise ValueError(f"invalid SPEF quantity {raw}")
        return value

    cur_drivers: list[str] = []
    cur_sinks: list[str] = []
    cur_node_cap_pf: dict[str, float] = defaultdict(float)
    cur_adj: dict[str, list[tuple[str, float]]] = defaultdict(list)
    cur_total_cap_pf = 0.0
    interconnects: list[tuple[str, str, float]] = []

    def resolve(tok: str) -> str:
        if ":" in tok:
            head, tail = tok.split(":", 1)
            return f"{name_map.get(head, head)}/{tail}"
        return name_map.get(tok, tok)

    def flush_net() -> None:
        if not cur_drivers:
            return
        if len(cur_drivers) != 1:
            raise ValueError(f"multiple SPEF drivers: {cur_drivers[:4]}")
        drv = cur_drivers[0]
        if loads is not None and "/" in drv:
            if drv in loads:
                raise ValueError(f"duplicate SPEF driver {drv}")
            sinks = [pin for pin in cur_sinks if "/" in pin] if add_pin_caps else []
            loads[drv] = (cur_total_cap_pf, sinks)
        # Build spanning tree from driver via BFS and compute exact Elmore RC delay
        parent: dict[str, tuple[str, float] | None] = {drv: None}
        order: list[str] = [drv]
        q: deque[str] = deque([drv])
        while q:
            u = q.popleft()
            for v, r_val in cur_adj.get(u, []):
                if v not in parent:
                    parent[v] = (u, r_val)
                    order.append(v)
                    q.append(v)
        # Downstream capacitance accumulation (bottom-up), including excluded Liberty sink pin caps
        subtree_cap = {n: cur_node_cap_pf.get(n, 0.0) for n in order}
        if add_pin_caps and sink_cap_pf is not None:
            for sink in cur_sinks:
                if sink in subtree_cap and "/" in sink:
                    if sink not in sink_cap_pf:
                        raise ValueError(f"unknown SPEF sink {sink}")
                    subtree_cap[sink] += sink_cap_pf[sink]
        for n in reversed(order):
            p = parent[n]
            if p is not None:
                subtree_cap[p[0]] += subtree_cap[n]
        # Elmore delay from driver (top-down): Ohm * pF * 1e-3 = ns
        elmore_ns: dict[str, float] = {drv: 0.0}
        for n in order[1:]:
            p = parent[n]
            assert p is not None
            elmore_ns[n] = elmore_ns[p[0]] + p[1] * subtree_cap[n] * 1e-3

        for sink in cur_sinks:
            if sink == drv:
                continue
            if "/" not in drv or "/" not in sink:
                continue
            d_ns = elmore_ns.get(sink)
            if d_ns is None:
                raise ValueError(f"disconnected SPEF path {drv} -> {sink}")
            interconnects.append((drv, sink, d_ns))

    for raw in text.splitlines():
        line = raw.strip()
        if not line or line.startswith("//"):
            continue
        if line.startswith("*DESIGN "):
            m = re.search(r'"([^"]+)"', line)
            if m:
                design = m.group(1)
            continue
        if line.startswith(("*C_UNIT", "*R_UNIT")):
            parts = line.split()
            cap = parts[0] == "*C_UNIT"
            units = {"FF": 1e-3, "PF": 1.0} if cap else {"OHM": 1.0, "KOHM": 1e3}
            if len(parts) != 3 or parts[2].upper() not in units:
                raise ValueError(f"unsupported SPEF units: {line}")
            scale = quantity(parts[1], units[parts[2].upper()])
            if not scale:
                raise ValueError(f"zero SPEF scale: {line}")
            if cap:
                c_scale_pf = scale
            else:
                r_scale_ohm = scale
            continue
        if line == "*NAME_MAP":
            section = "NAME_MAP"
            continue
        if line == "*PORTS":
            section = "PORTS"
            continue
        if line.startswith("*D_NET "):
            flush_net()
            parts = line.split()
            cur_drivers = []
            cur_sinks = []
            cur_node_cap_pf = defaultdict(float)
            cur_adj = defaultdict(list)
            if len(parts) < 3:
                raise ValueError(f"missing SPEF net capacitance: {line}")
            cur_total_cap_pf = quantity(parts[2], c_scale_pf)
            section = "D_NET"
            continue
        if line in ("*CONN", "*CAP", "*RES"):
            section = line[1:]
            continue
        if line == "*END":
            flush_net()
            cur_drivers = []
            cur_sinks = []
            section = None
            continue

        if section == "NAME_MAP":
            parts = line.split(None, 1)
            if len(parts) == 2:
                name_map[parts[0]] = parts[1].strip()
        elif section == "CONN":
            parts = line.split()
            if len(parts) >= 3:
                kind, node, direction = parts[0], resolve(parts[1]), parts[2]
                if kind == "*I":
                    if direction == "O":
                        cur_drivers.append(node)
                    elif direction == "I":
                        cur_sinks.append(node)
                elif kind == "*P":
                    if direction == "I":
                        cur_drivers.append(node)
                    elif direction == "O":
                        cur_sinks.append(node)
        elif section == "CAP":
            parts = line.split()
            if len(parts) == 3:
                n1 = resolve(parts[1])
                cur_node_cap_pf[n1] += quantity(parts[2], c_scale_pf)
            elif len(parts) == 4:
                n1, n2 = resolve(parts[1]), resolve(parts[2])
                c_val = quantity(parts[3], c_scale_pf)
                cur_node_cap_pf[n1] += c_val
                cur_node_cap_pf[n2] += c_val
        elif section == "RES":
            parts = line.split()
            if len(parts) >= 4:
                n1, n2 = resolve(parts[1]), resolve(parts[2])
                r_val = quantity(parts[3], r_scale_ohm)
                cur_adj[n1].append((n2, r_val))
                cur_adj[n2].append((n1, r_val))

    return design, interconnects


def parse_routed_instances(verilog_path: Path) -> list[tuple[str, str, list[str]]]:
    """Extract `(cell_type, instance_name, connected_pin_names)` from flat structural Verilog."""
    text = verilog_path.read_text(encoding="utf-8")
    text = re.sub(r"//[^\n]*|/\*.*?\*/", " ", text, flags=re.DOTALL)
    inst_re = re.compile(
        r"([A-Za-z_][A-Za-z0-9_$]*)\s+([A-Za-z_\\][A-Za-z0-9_$\[\]\\]*)\s*\(([^;]+)\)"
    )
    pin_re = re.compile(r"\.([A-Za-z_][A-Za-z0-9_$]*)\s*\([^()]*\)")
    skip_kw = {"module", "input", "output", "inout", "wire", "reg", "assign"}
    out: list[tuple[str, str, list[str]]] = []
    for raw in text.split(";"):
        statement = raw.strip()
        if not statement or statement == "endmodule" or statement.split(None, 1)[0] in skip_kw:
            continue
        m = inst_re.fullmatch(statement)
        if not m:
            raise ValueError(f"unsupported routed Verilog statement: {statement[:120]}")
        cell_type, inst_name, body = m.groups()
        pins = pin_re.findall(body)
        if not pins or len(set(pins)) != len(pins) or pin_re.sub("", body).strip(" ,\n\r\t"):
            raise ValueError(f"{inst_name}: expected unique named pin connections")
        out.append((cell_type, inst_name, pins))
    return out


def write_sdf(
    out_path: Path,
    design: str,
    instances: list[tuple[str, str, list[str]]],
    interconnects: list[tuple[str, str, float]],
    liberty_path: Path,
    loads: LoadMap | None = None,
    input_slew_ns: float | None = None,
) -> dict:
    """Emit one nominal Liberty corner. No synthetic min/max variation."""
    if not instances:
        raise ValueError("no named-pin cell instances found in routed Verilog")
    timing = LibertyTiming(liberty_path, input_slew_ns)
    cells = {name: cell for cell, name, _ in instances}
    if len(cells) != len(instances):
        raise ValueError("duplicate instance in routed Verilog")
    output_pf = {} if loads is not None else None
    if loads is not None:
        for driver, (wire_pf, sinks) in loads.items():
            total = wire_pf
            for sink in sinks:
                name, pin = sink.rsplit("/", 1)
                if name not in cells:
                    raise ValueError(f"unknown SPEF sink {sink}")
                total += timing.input_cap_pf(cells[name], pin)
            output_pf[driver] = total

    lines = [
        "(DELAYFILE",
        '  (SDFVERSION "3.0")',
        f'  (DESIGN "{design}")',
        '  (VENDOR "RustEDA")',
        '  (PROGRAM "spef_to_sdf")',
        "  (DIVIDER /)",
        "  (TIMESCALE 1 ns)",
    ]
    if interconnects:
        lines.append("  (CELL")
        lines.append(f'    (CELLTYPE "{design}")')
        lines.append("    (INSTANCE)")
        lines.append("    (DELAY")
        lines.append("      (ABSOLUTE")
        for drv, sink, d_ns in sorted(interconnects):
            lines.append(f"        (INTERCONNECT {drv} {sink} ({d_ns:.6f}) ({d_ns:.6f}))")
        lines.append("      )")
        lines.append("    )")
        lines.append("  )")

    cell_arcs = 0
    for cell_type, inst, pins in instances:
        arcs = timing.arcs(cell_type, inst, pins, output_pf)
        iopaths = []
        for (src, dest), delays in sorted(arcs.items()):
            # A one-sided clear/preset table only characterizes the asserted edge.
            values = " ".join("()" if v is None else f"({v:.6f})" for v in delays)
            iopaths.append(f"        (IOPATH {src} {dest} {values})")
        if iopaths:
            cell_arcs += len(iopaths)
            lines.append("  (CELL")
            lines.append(f'    (CELLTYPE "{cell_type}")')
            lines.append(f"    (INSTANCE {inst})")
            lines.append("    (DELAY")
            lines.append("      (ABSOLUTE")
            lines.extend(iopaths)
            lines.append("      )")
            lines.append("    )")
            lines.append("  )")

    lines.append(")")
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    max_ic = max((d for _, _, d in interconnects), default=0.0)
    return {
        "design": design,
        "interconnect_arcs": len(interconnects),
        "cell_iopath_arcs": cell_arcs,
        "max_interconnect_ns": round(max_ic, 6) if interconnects else None,
        "liberty": liberty_path.name,
        "liberty_sha256": timing.sha256,
        "cell_delay_model": "single_corner_liberty_nldm",
        "input_slew_ns": input_slew_ns,
        "slew_policy": "specified" if input_slew_ns is not None else "middle_characterized_index",
        "load_policy": "spef_plus_excluded_sink_caps" if loads is not None else "middle_characterized_index",
        "conditional_arc_policy": "maximum_per_pin_pair_and_transition",
        "conditional_timing_groups": timing.conditional_groups,
        "clamped_axis_lookups": timing.clamped_lookups,
    }


def convert(
    spef: Path, verilog: Path, liberty: Path, out: Path, input_slew_ns: float | None = None,
) -> dict:
    instances = parse_routed_instances(verilog)
    if not instances:
        raise ValueError("no named-pin cell instances found in routed Verilog")
    timing = LibertyTiming(liberty, input_slew_ns)
    cells = {name: cell for cell, name, _ in instances}
    if len(cells) != len(instances):
        raise ValueError("duplicate instance in routed Verilog")
    sink_cap_pf: dict[str, float] = {}
    for cell_type, inst, pins in instances:
        if cell_type not in timing.cells:
            raise ValueError(f"unknown Liberty cell {cell_type}")
        for pin in pins:
            try:
                cap = timing.input_cap_pf(cell_type, pin)
            except ValueError:
                continue
            sink_cap_pf[f"{inst}/{pin}"] = cap
    loads: LoadMap = {}
    design, interconnects = parse_spef(spef, loads, sink_cap_pf=sink_cap_pf)
    return write_sdf(out, design, instances, interconnects, liberty, loads, input_slew_ns)


def main() -> int:
    ap = argparse.ArgumentParser(description="Convert RustROAD SPEF + routed Verilog to SDF 3.0.")
    ap.add_argument("--spef", type=Path, required=True)
    ap.add_argument("--verilog", type=Path, required=True)
    ap.add_argument("--liberty", "--lib", type=Path, required=True, help="Nominal PDK Liberty .lib")
    ap.add_argument("--input-slew-ns", type=float, help="Default is the middle characterized index")
    ap.add_argument("--out", type=Path, required=True)
    args = ap.parse_args()
    try:
        summary = convert(args.spef, args.verilog, args.liberty, args.out, args.input_slew_ns)
    except (OSError, ValueError) as exc:
        ap.error(str(exc))
    print(json.dumps(summary, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
