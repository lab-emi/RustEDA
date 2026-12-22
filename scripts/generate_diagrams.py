#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Render accessible diagrams. Keep the existing public asset URLs."""
from html import escape
from pathlib import Path

ASSETS = Path(__file__).resolve().parents[1] / "docs/assets"
MODULES = [
    ("RustEDA-Common", "Shared foundation"),
    ("RustSys", "Synthesis and equivalence"),
    ("RustSim", "Digital simulation"),
    ("RustROAD", "Physical implementation"),
    ("RustSTA", "Static timing"),
    ("RustRCX", "Parasitic extraction"),
    ("RustDRC", "Layout rule checks"),
    ("RustLVS", "Layout comparison"),
    ("RustLayout", "Layout inspection"),
    ("RustSchem", "Schematic capture"),
    ("RustSpice", "Circuit simulation"),
    ("RustEMS", "Electromagnetics"),
    ("RustSRAM", "Memory generation")
]

FLOW = [
    ("Import", "RTL, constraints and cell libraries"),
    ("Synthesize", "Map gates and check equivalence"),
    ("Place", "Place cells and build the clock tree"),
    ("Route", "Route nets and check antennas"),
    ("Extract", "Assess timing with parasitic loads"),
    ("Screen", "Check layout and connectivity"),
]
REVIEW = [
    ("Freeze inputs", "Record tools, rules and corners"),
    ("Build both", "Use the same design and constraints"),
    ("Audit scope", "Report skipped and partial checks"),
    ("Show costs", "Area, wire length, vias and memory"),
    ("Check timing", "Sweep the constrained clock period"),
    ("Confirm", "Use independent reference tools"),
]


def label(x, y, value, size, color, weight=400):
    return (
        f'<text x="{x}" y="{y}" font-family="sans-serif" font-size="{size}" '
        f'font-weight="{weight}" fill="{color}">{escape(value)}</text>'
    )


def diagram(title, subtitle, cards):
    rows = (len(cards) + 1) // 2
    height = 118 + rows * 100
    lines = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 960 {height}" '
        'role="img" aria-labelledby="title description">',
        f'<title id="title">{escape(title)}</title>',
        '<desc id="description">' + escape(subtitle + ' ' + '. '.join(
            f"{name} — {detail}" for name, detail in cards
        )) + '</desc>',
        '<rect width="100%" height="100%" rx="16" fill="#09141e"/>',
        label(28, 44, title, 30, "#ffffff", 700),
        label(28, 76, subtitle, 19, "#d5e0eb"),
    ]
    for i, (name, detail) in enumerate(cards):
        x, y = 24 + 464 * (i % 2), 98 + 100 * (i // 2)
        lines.extend([
            f'<rect x="{x}" y="{y}" width="448" height="86" rx="10" fill="#172a3a"/>',
            label(x + 16, y + 34, f"{i+1:02d}", 17, "#ffb080", 700),
            label(x + 58, y + 35, name, 23, "#60e2c5", 700),
            label(x + 16, y + 65, detail, 19, "#eff4ff"),
        ])
    return "\n".join([*lines, '</svg>', ''])


def main():
    ASSETS.mkdir(parents=True, exist_ok=True)
    for slug, title, subtitle, cards in [
        ("ecosystem", "RustEDA tools", "Choose an engine by task. Check its supported input formats.", MODULES),
        ("rtl2gds-flow", "From RTL to layout", "After an edit, repeat affected checks. GF180MCU D is a preview.", FLOW),
        ("amdahl-breakdown", "How to read a benchmark", "Compare time only after checking the work each tool performed.", REVIEW),
    ]:
        (ASSETS / f"rusteda-{slug}.svg").write_text(diagram(title, subtitle, cards), encoding="utf-8")


if __name__ == "__main__":
    main()
