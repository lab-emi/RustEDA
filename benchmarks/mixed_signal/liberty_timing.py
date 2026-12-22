# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Liberty pin and NLDM timing subset for the flat mixed-signal SDF generator."""
from __future__ import annotations

import hashlib
import math
import re
from bisect import bisect_right
from dataclasses import dataclass, field
from pathlib import Path


@dataclass
class Group:
    kind: str
    name: str
    attrs: dict[str, str] = field(default_factory=dict)
    children: list[Group] = field(default_factory=list)

    def groups(self, kind: str) -> list[Group]:
        return [g for g in self.children if g.kind == kind]

    def by_name(self, kind: str) -> dict[str, Group]:
        groups = self.groups(kind)
        result = {g.name: g for g in groups}
        if len(result) != len(groups):
            raise ValueError(f"{self.name}: duplicate {kind} groups")
        return result


# Braces and semicolons in strings and comments do not delimit groups.
_TOKEN = re.compile(
    r'/\*.*?\*/|//[^\n]*|"(?:[^"\\]|\\.)*"|[{};]|[^/{};"]+|/', re.DOTALL
)
_ATTR = re.compile(r"(\w+)\s*(?::\s*(.*)|\((.*)\))", re.DOTALL)
_GROUP = re.compile(r"(\w+)\s*\((.*)\)", re.DOTALL)


def parse_library(text: str) -> Group:
    stack = [Group("root", "")]
    pending: list[str] = []
    end = 0
    for token in _TOKEN.finditer(text.replace("\\\n", " ")):
        if token.start() != end:
            raise ValueError("malformed Liberty string")
        end = token.end()
        part = token.group()
        if part.startswith(("/*", "//")):
            continue
        if part not in ("{", "}", ";"):
            pending.append(part)
            continue
        statement = "".join(pending).strip()
        pending.clear()
        if part == "{":
            group = _GROUP.fullmatch(statement)
            if not group or len(stack) >= 64:
                raise ValueError(f"invalid Liberty group: {statement[:100]}")
            child = Group(group[1], group[2].strip().strip('"'))
            stack[-1].children.append(child)
            stack.append(child)
        elif part == "}":
            if statement or len(stack) <= 1:
                raise ValueError(f"malformed Liberty group near {statement[:100]}")
            stack.pop()
        elif statement:
            match = _ATTR.fullmatch(statement)
            if match:
                raw = match[2] if match[2] is not None else match[3]
                stack[-1].attrs[match[1]] = raw.strip().strip('"')
    if len(stack) != 1 or "".join(pending).strip() or len(stack[0].groups("library")) != 1:
        raise ValueError("expected one complete Liberty library")
    return stack[0].groups("library")[0]


def _unit(raw: str, scales: dict[str, float]) -> float:
    match = re.fullmatch(r"([0-9.]+)\s*,?\s*([a-z]+)", raw.lower())
    if not match or match[2] not in scales or float(match[1]) <= 0:
        raise ValueError(f"missing or unsupported Liberty unit {raw!r}")
    return float(match[1]) * scales[match[2]]


def _numbers(raw: str) -> list[float]:
    numbers = [float(s) for s in re.split(r'[,\s"]+', raw) if s]
    if not numbers or not all(math.isfinite(x) for x in numbers):
        raise ValueError("missing or nonfinite Liberty table data")
    return numbers


def _bracket(axis: list[float], value: float | None) -> tuple[int, int, float]:
    if any(a >= b for a, b in zip(axis, axis[1:])):
        raise ValueError("Liberty indices must increase strictly")
    if value is None:
        mid = len(axis) // 2
        return mid, mid, 0.0
    if not math.isfinite(value) or value < 0:
        raise ValueError("invalid input slew or output capacitance")
    # Clamp to the characterized domain. Never extrapolate outside the tables.
    hi = bisect_right(axis, value)
    if hi == 0 or hi == len(axis):
        index = 0 if hi == 0 else hi - 1
        return index, index, 0.0
    return hi - 1, hi, (value - axis[hi - 1]) / (axis[hi] - axis[hi - 1])


class LibertyTiming:
    def __init__(self, path: Path, input_slew_ns: float | None = None):
        if path.stat().st_size > 128 << 20:
            raise ValueError("Liberty file exceeds 128 MiB")
        data = path.read_bytes()
        self.sha256 = "sha256:" + hashlib.sha256(data).hexdigest()
        lib = parse_library(data.decode("utf-8").replace("\r\n", "\n"))
        self.ns = _unit(lib.attrs.get("time_unit", ""), {"fs": 1e-6, "ps": 1e-3, "ns": 1, "us": 1e3})
        self.pf = _unit(lib.attrs.get("capacitive_load_unit", ""), {"ff": 1e-3, "pf": 1, "nf": 1e3})
        self.slew = input_slew_ns / self.ns if input_slew_ns is not None else None
        self.templates = lib.by_name("lu_table_template")
        self.cells = lib.by_name("cell")
        self.conditional_groups = 0
        self.clamped_lookups = 0

    def pins(self, cell: str) -> dict[str, Group]:
        if cell not in self.cells:
            raise ValueError(f"cell {cell} not found in Liberty library")
        return self.cells[cell].by_name("pin")

    def input_cap_pf(self, cell: str, pin: str) -> float:
        info = self.pins(cell).get(pin)
        if info is None or "capacitance" not in info.attrs:
            raise ValueError(f"missing Liberty input capacitance for {cell}/{pin}")
        cap = float(info.attrs["capacitance"]) * self.pf
        if not math.isfinite(cap) or cap < 0:
            raise ValueError(f"invalid Liberty input capacitance for {cell}/{pin}")
        return cap

    def lookup(self, table: Group, load_pf: float | None) -> float:
        """Interpolate scalar, 1D and 2D delay tables in the library's declared units."""
        values = _numbers(table.attrs.get("values", ""))
        template = self.templates.get(table.name)
        if template is None and table.name not in ("", "scalar"):
            raise ValueError(f"unknown Liberty lookup template {table.name}")
        attrs = {**(template.attrs if template else {}), **table.attrs}
        targets = {
            "input_net_transition": self.slew,
            "total_output_net_capacitance": load_pf / self.pf if load_pf is not None else None,
        }
        if "index_3" in attrs or "variable_3" in attrs:
            raise ValueError(f"unsupported Liberty table dimension in {table.name}")
        size = 1
        # Interpolate along the last dimension first (Liberty row-major order).
        for i in (2, 1):
            var = attrs.get(f"variable_{i}")
            indices = attrs.get(f"index_{i}")
            if var is None and indices is None:
                continue
            if var not in targets or indices is None:
                raise ValueError(f"unsupported or incomplete Liberty axis {i} in {table.name}")
            axis = _numbers(indices)
            size *= len(axis)
            target = targets[var]
            lo, hi, frac = _bracket(axis, target)
            if target is not None and not axis[0] <= target <= axis[-1]:
                self.clamped_lookups += 1
            if len(values) % len(axis):
                raise ValueError(f"Liberty table size mismatch in {table.name}")
            values = [
                values[j + lo] * (1 - frac) + values[j + hi] * frac
                for j in range(0, len(values), len(axis))
            ]
        if len(values) != 1 or (not template and size > 1):
            raise ValueError(f"Liberty table size mismatch in {table.name}")
        delay = values[0] * self.ns
        if not math.isfinite(delay) or delay < 0:
            raise ValueError(f"negative or nonfinite propagation delay in {table.name}")
        return delay

    def arcs(self, cell: str, instance: str, connected: list[str], loads: dict[str, float] | None):
        pins = self.pins(cell)
        unknown = set(connected) - pins.keys() - self.cells[cell].by_name("pg_pin").keys()
        if unknown:
            raise ValueError(f"{instance} ({cell}): unknown Liberty pins {sorted(unknown)}")
        arcs: dict[tuple[str, str], list[float | None]] = {}
        for dest in connected:
            pin = pins.get(dest)
            if pin is None or pin.attrs.get("direction") != "output":
                continue
            endpoint = f"{instance}/{dest}"
            for timing in pin.groups("timing"):
                kind = timing.attrs.get("timing_type", "combinational")
                edge = {"rising_edge": "posedge", "falling_edge": "negedge"}.get(kind)
                tables = [timing.groups(name) for name in ("cell_rise", "cell_fall")]
                if not any(tables):
                    continue
                if not edge and kind not in ("combinational", "combinational_rise", "combinational_fall", "clear", "preset"):
                    raise ValueError(f"{cell}/{dest}: unsupported Liberty timing type {kind}")
                if any(len(group) > 1 for group in tables):
                    raise ValueError(f"{cell}/{dest}: duplicate delay table")
                if not all(tables) and kind not in ("clear", "preset", "combinational_rise", "combinational_fall"):
                    raise ValueError(f"{cell}/{dest}: incomplete rise/fall delay tables")
                if loads is not None and endpoint not in loads:
                    raise ValueError(f"no SPEF load for {endpoint}")
                delay = [self.lookup(group[0], loads.get(endpoint) if loads else None) if group else None
                         for group in tables]
                sources = timing.attrs.get("related_pin", "").split()
                if not sources or not set(sources).issubset(connected):
                    raise ValueError(f"{cell}/{dest}: missing or unconnected related_pin {sources}")
                if "when" in timing.attrs or "sdf_cond" in timing.attrs:
                    self.conditional_groups += 1
                for source in sources:
                    event = f"({edge} {source})" if edge else source
                    pair = arcs.setdefault((event, dest), [None, None])
                    for i, value in enumerate(delay):
                        if value is not None:
                            pair[i] = value if pair[i] is None else max(pair[i], value)
            if not any(out == dest for _, out in arcs) and pin.attrs.get("function") not in ("0", "1"):
                raise ValueError(f"{cell}/{dest}: no Liberty propagation delay table")
        if not arcs and not any(pins[p].attrs.get("function") in ("0", "1") for p in connected if p in pins):
            raise ValueError(f"{instance} ({cell}): no connected Liberty timing arcs")
        return arcs
