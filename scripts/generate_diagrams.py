#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Render accessible diagrams. Keep the existing public asset URLs."""
from html import escape
from pathlib import Path
from textwrap import wrap

from release_data import manifest

ASSETS = Path(__file__).resolve().parents[1] / "docs/assets"

def modules():
    return [(v['name'], v['title']) for v in manifest('claims')['modules']]


def label(x, y, value, size, color, weight=400):
    return (
        f'<text x="{x}" y="{y}" font-family="sans-serif" font-size="{size}" '
        f'font-weight="{weight}" fill="{color}">{escape(value)}</text>'
    )


def diagram(title, subtitle, cards):
    # Single column keeps labels legible in a narrow article and at browser zoom.
    height = 120 + len(cards) * 74
    lines = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 416 {height}" '
        'role="img" aria-labelledby="title description">',
        f'<title id="title">{escape(title)}</title>',
        '<desc id="description">' + escape(subtitle + ' ' + '. '.join(
            f"{name} — {detail}" for name, detail in cards
        )) + '</desc>',
        '<rect width="100%" height="100%" rx="14" fill="#09141e"/>',
        label(20, 35, title, 23, "#ffffff", 700),
    ]
    for i, line in enumerate(wrap(subtitle, 41)):
        lines.append(label(20, 62 + i * 24, line, 16, "#d5e0eb"))
    for i, (name, detail) in enumerate(cards):
        y = 104 + 74 * i
        lines.extend([
            f'<rect x="12" y="{y}" width="392" height="66" rx="8" fill="#172a3a"/>',
            label(24, y + 26, f"{i+1:02d}", 16, "#ffb080", 700),
            label(60, y + 26, name, 18, "#60e2c5", 700),
            label(60, y + 51, detail, 16, "#eff4ff"),
        ])
    return "\n".join([*lines, '</svg>', ''])


def outputs():
    result = {}
    spec = manifest("claims")["diagrams"]
    for slug, title, subtitle, cards in [
        ("ecosystem", "RustEDA tools", "Choose an engine by task. Check its supported input formats.", modules()),
        ("rtl2gds-flow", "From RTL to layout", "After an edit, repeat affected checks. GF180MCU D is a preview.", spec["flow"]),
        ("amdahl-breakdown", "How to read a benchmark", "Compare time only after checking the work each tool performed.", spec["review"]),
    ]:
        result[ASSETS / f"rusteda-{slug}.svg"] = diagram(title, subtitle, cards)
    return result


def main():
    ASSETS.mkdir(parents=True, exist_ok=True)
    for path, body in outputs().items():
        path.write_text(body, encoding="utf-8")


if __name__ == "__main__":
    main()
