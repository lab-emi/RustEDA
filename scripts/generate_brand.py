#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Render the unified RustEDA Signal Forge v2 visual identity and animated GIF banners.

All six repositories (RustEDA + five engine/foundation modules) plus RustEDA Studio
share the Signal Forge v2 precision IC die frame, deep obsidian-slate palette,
256x256 emblem, 760x176 two-tone wordmark, and 1200x400 three-card animated pipeline
banner (84 frames at 100 ms/frame).

Upfront memory estimate:
- Canvas: 1200 x 400 = 480,000 pixels per frame.
- 84 indexed 8-bit frames per product: ~40.3 MiB.
- Products are rendered serially; including rasterizer child and Pillow buffers,
  peak RSS stays well below 256 MiB (guarded under 1 GiB / 180 s).
"""
from __future__ import annotations

import argparse
import hashlib
import html
import io
import json
import math
import shutil
import subprocess
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]

# Signal Forge v2 palette
INK = "#0B121B"
INK_HI = "#121E2C"
PANEL = "#121D2A"
PANEL_WELL = "#080F17"
BORDER = "#273C4F"
BORDER_SOFT = "#1C2D3D"
COPPER = "#F08A4B"
COPPER_SOFT = "#3A241A"
TEAL = "#4ADBC0"
TEAL_SOFT = "#133231"
PAPER = "#F5F2EA"
MUTED = "#9EB1C0"
DIM = "#627788"

SANS = "'Fira Sans','Inter','SF Pro Display','Segoe UI','DejaVu Sans',sans-serif"
MONO = "'Hack','JetBrains Mono','Adwaita Mono','DejaVu Sans Mono',monospace"

WIDTH, HEIGHT, FRAMES, FRAME_MS = 1200, 400, 84, 100
MAX_PIXELS = 1200 * 400
MAX_FRAMES = 96
MAX_GIF_BYTES = 750_000

# (name, slug, display, subtitle, badge, default_dest)
PRODUCTS = [
    ("RustEDA", "rusteda", "RustEDA", "AI-native RTL-to-GDS in Rust", "RTL → GDS", ROOT / "docs/assets"),
    ("RustSys", "rustsys", "RustSys", "Bounded synthesis & formal LEC", "SYNTHESIS", ROOT / "modules/RustSys/docs/assets"),
    ("RustSTA", "ruststa", "RustSTA", "Multi-corner static timing", "TIMING", ROOT / "modules/RustSTA/docs/assets"),
    ("RustROAD", "rustroad", "RustROAD", "Place, CTS, route & GDSII", "PHYSICAL", ROOT / "modules/RustROAD/docs/assets"),
    ("RustRCX", "rustrcx", "RustRCX", "2.5D/3D RC extraction & field solvers", "EXTRACTION", ROOT / "modules/RustRCX/docs/assets"),
    ("RustEMS", "rustems", "RustEMS", "2.5D/3D RF EM & adjoint solver", "RF / EM SOLVER", ROOT / "modules/RustEMS/docs/assets"),
    ("RustLayout", "rustlayout", "RustLayout", "GPU-accelerated GDSII/OASIS viewer", "LAYOUT VIEWER", ROOT / "modules/RustLayout/docs/assets"),
    ("RustSchem", "rustschem", "RustSchem", "Schematic capture, EM co-sim & plots", "SCHEMATIC", ROOT / "modules/RustSchem/docs/assets"),
    ("RustSRAM", "rustsram", "RustSRAM", "Memory compiler for open PDKs", "SRAM COMPILER", ROOT / "modules/RustSRAM/docs/assets"),
    ("RustSpice", "rustspice", "RustSpice", "Differentiable SPICE & adjoints", "SPICE + AD", ROOT / "modules/RustSpice/docs/assets"),
    ("RustDRC", "rustdrc", "RustDRC", "Hierarchical DRC & antenna", "DRC / ANTENNA", ROOT / "modules/RustDRC/docs/assets"),
    ("RustLVS", "rustlvs", "RustLVS", "Device-level LVS & ERC", "LVS / ERC", ROOT / "modules/RustLVS/docs/assets"),
    ("RustSim", "rustsim", "RustSim", "4-state Verilog & SDF sim", "SIMULATION", ROOT / "modules/RustSim/docs/assets"),
    ("RustEDA-Common", "rusteda-common", "RustEDA Common", "Typed arenas, formats & compute", "FOUNDATION", ROOT / "modules/RustEDA-Common/docs/assets"),
    ("RustEDA-Studio", "rusteda-studio", "RustEDA Studio", "Revisioned layout & timing view", "WORKBENCH", ROOT / "apps/docs/assets"),
]


def text(x: float, y: float, value: str, size: float = 16, fill: str = PAPER,
         weight: int = 400, mono: bool = False, **attrs: object) -> str:
    extra = " ".join(f'{k.replace("_", "-")}="{v}"' for k, v in attrs.items())
    family = MONO if mono else SANS
    return (f'<text x="{x}" y="{y}" fill="{fill}" font-family="{family}" xml:space="preserve" '
            f'font-size="{size}" font-weight="{weight}" {extra}>{html.escape(value)}</text>')


def brand_title(x: float, y: float, display: str, size: float, weight: int = 700,
                letter_spacing: str = "-0.8") -> str:
    """Two-tone product name: Rust in warm copper, engine suffix in crisp paper, qualifier in mint."""
    if display.startswith("Rust"):
        rest = display[4:]
        if " " in rest:
            stem, qual = rest.split(" ", 1)
            inner = (f'<tspan fill="{COPPER}">Rust</tspan>'
                     f'<tspan fill="{PAPER}">{html.escape(stem)}</tspan>'
                     f'<tspan fill="{TEAL}" font-weight="600"> {html.escape(qual)}</tspan>')
        else:
            inner = (f'<tspan fill="{COPPER}">Rust</tspan>'
                     f'<tspan fill="{PAPER}">{html.escape(rest)}</tspan>')
    else:
        inner = html.escape(display)
    return (f'<text x="{x}" y="{y}" font-family="{SANS}" xml:space="preserve" '
            f'font-size="{size}" font-weight="{weight}" letter-spacing="{letter_spacing}">{inner}</text>')


def svg(width: int, height: int, body: str, title: str, description: str) -> str:
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" '
            f'viewBox="0 0 {width} {height}" role="img" aria-labelledby="title desc">'
            f'<title id="title">{html.escape(title)}</title>'
            f'<desc id="desc">{html.escape(description)}</desc>{body}</svg>\n')


def mark(slug: str, uid: str = "m") -> str:
    """Signal Forge v2 precision IC die bezel surrounding a tool-specific glyph."""
    bg_id = f"{uid}-bg"
    die_id = f"{uid}-die"
    body = (
        f'<defs>'
        f'<linearGradient id="{bg_id}" x1="0" y1="0" x2="1" y2="1">'
        f'<stop offset="0%" stop-color="#152333"/>'
        f'<stop offset="100%" stop-color="#091018"/>'
        f'</linearGradient>'
        f'<linearGradient id="{die_id}" x1="0" y1="0" x2="1" y2="1">'
        f'<stop offset="0%" stop-color="#111D2B"/>'
        f'<stop offset="100%" stop-color="#0A121C"/>'
        f'</linearGradient>'
        f'</defs>'
        # Outer silicon package with crisp bezel for both light & dark themes
        f'<rect x="2" y="2" width="252" height="252" rx="52" fill="url(#{bg_id})" stroke="#2C445B" stroke-width="4"/>'
        # Package input leads (copper left) and output leads (mint right)
        f'<g stroke-linecap="round" stroke-width="11">'
        f'<line x1="20" y1="98" x2="46" y2="98" stroke="{COPPER}"/>'
        f'<line x1="20" y1="158" x2="46" y2="158" stroke="{COPPER}"/>'
        f'<line x1="210" y1="98" x2="236" y2="98" stroke="{TEAL}"/>'
        f'<line x1="210" y1="158" x2="236" y2="158" stroke="{TEAL}"/>'
        f'</g>'
        # Precision chamfered Pin-1 IC die frame
        f'<path d="M72 46 H194 A16 16 0 0 1 210 62 V194 A16 16 0 0 1 194 210 '
        f'H62 A16 16 0 0 1 46 194 V72 Z" fill="url(#{die_id})" stroke="#314B63" stroke-width="4.5"/>'
        # Pin-1 orientation marker dot
        f'<circle cx="67" cy="67" r="4.5" fill="{COPPER}" opacity="0.9"/>'
    )

    if slug == "rustsys":
        # Logic gate + formal equivalence proof check
        body += (
            f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
            f'<path d="M64 104 H92 M64 152 H92" stroke="{COPPER}" stroke-width="10"/>'
            f'<path d="M94 82 H126 C164 82 178 104 178 128 C178 152 164 174 126 174 H94 Z" '
            f'fill="#162637" stroke="{PAPER}" stroke-width="10"/>'
            f'<path d="M112 129 L125 142 L150 114" stroke="{TEAL}" stroke-width="10"/>'
            f'<path d="M178 128 H194" stroke="{TEAL}" stroke-width="10"/>'
            f'</g>'
            f'<circle cx="64" cy="104" r="6.5" fill="{COPPER}"/>'
            f'<circle cx="64" cy="152" r="6.5" fill="{COPPER}"/>'
            f'<circle cx="194" cy="128" r="6.5" fill="{TEAL}"/>'
        )
    elif slug == "ruststa":
        # Clock launch edge -> critical-path slew ramp -> capture deadline & slack bracket
        body += (
            f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
            f'<path d="M64 166 H82 V92" stroke="{COPPER}" stroke-width="9"/>'
            f'<path d="M74 108 L82 92 L90 108" stroke="{COPPER}" stroke-width="7"/>'
            f'<path d="M92 162 H112 L140 96 H166" stroke="{PAPER}" stroke-width="11"/>'
            f'<line x1="184" y1="84" x2="184" y2="172" stroke="{TEAL}" stroke-width="8" stroke-dasharray="12 10"/>'
            f'<path d="M166 130 H182" stroke="{TEAL}" stroke-width="8"/>'
            f'</g>'
            f'<circle cx="112" cy="162" r="7" fill="{COPPER}"/>'
            f'<circle cx="140" cy="96" r="7" fill="{PAPER}"/>'
            f'<circle cx="166" cy="96" r="8" fill="{TEAL}"/>'
        )
    elif slug == "rustroad":
        # Multi-layer Manhattan metal tracks & crisp square silicon vias
        body += (
            f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
            # Horizontal copper metal layer (M1/M3)
            f'<path d="M66 96 H152 M104 160 H190" stroke="{COPPER}" stroke-width="11"/>'
            # Vertical mint metal layer (M2/M4)
            f'<path d="M104 72 V160 M152 96 V184" stroke="{TEAL}" stroke-width="11"/>'
            # Connecting bus
            f'<path d="M104 128 H152" stroke="{PAPER}" stroke-width="7" opacity="0.85"/>'
            f'</g>'
            # Precision vias at layer intersections
            f'<rect x="94" y="86" width="20" height="20" rx="4" fill="{PAPER}"/>'
            f'<rect x="99" y="91" width="10" height="10" rx="2" fill="{INK}"/>'
            f'<rect x="142" y="86" width="20" height="20" rx="4" fill="{PAPER}"/>'
            f'<rect x="147" y="91" width="10" height="10" rx="2" fill="{INK}"/>'
            f'<rect x="94" y="150" width="20" height="20" rx="4" fill="{PAPER}"/>'
            f'<rect x="99" y="155" width="10" height="10" rx="2" fill="{INK}"/>'
            f'<rect x="142" y="150" width="20" height="20" rx="4" fill="{PAPER}"/>'
            f'<rect x="147" y="155" width="10" height="10" rx="2" fill="{INK}"/>'
        )
    elif slug == "rustems":
        # Octagonal RF spiral inductor (copper) + TopMetal1 underpass (paper) + propagating EM wavefront arcs (mint)
        body += (
            f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
            # Outer octagonal spiral turn (copper)
            f'<path d="M116 178 V158 H88 L72 142 V102 L88 86 H168 L184 102 V142 L168 158 H140 V178" '
            f'stroke="{COPPER}" stroke-width="10"/>'
            # Inner octagonal turn (warm paper)
            f'<path d="M104 142 L94 132 V112 L104 102 H152 L162 112 V132 L152 142 H128" '
            f'stroke="{PAPER}" stroke-width="8"/>'
            # Concentric propagating electromagnetic wavefront arcs (mint)
            f'<path d="M112 122 A16 16 0 0 1 144 122" stroke="{TEAL}" stroke-width="6"/>'
            f'<path d="M98 74 A42 42 0 0 1 158 74" stroke="{TEAL}" stroke-width="5.5" stroke-dasharray="9 8" opacity="0.9"/>'
            f'</g>'
            # Underpass via & RF port launch pads
            f'<rect x="121" y="135" width="14" height="14" rx="3" fill="{TEAL}"/>'
            f'<circle cx="116" cy="178" r="7" fill="{COPPER}"/>'
            f'<circle cx="140" cy="178" r="7" fill="{TEAL}"/>'
        )
    elif slug == "rustrcx":
        # Multi-layer metal bars with capacitive coupling plates & distributed sheet-resistance trace
        body += (
            f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
            # Top metal conductor bar (mint)
            f'<rect x="68" y="76" width="120" height="18" rx="5" fill="{TEAL_SOFT}" stroke="{TEAL}" stroke-width="6"/>'
            # Bottom metal conductor bar (copper)
            f'<rect x="68" y="162" width="120" height="18" rx="5" fill="{COPPER_SOFT}" stroke="{COPPER}" stroke-width="6"/>'
            # Distributed resistive zigzag on left side
            f'<path d="M84 96 V109 L74 115 L94 125 L74 135 L94 145 L84 150 V160" stroke="{PAPER}" stroke-width="7"/>'
            # Parallel-plate coupling capacitor symbol on right side + E-field arcs
            f'<line x1="158" y1="96" x2="158" y2="119" stroke="{TEAL}" stroke-width="7"/>'
            f'<line x1="136" y1="119" x2="180" y2="119" stroke="{PAPER}" stroke-width="8"/>'
            f'<line x1="136" y1="137" x2="180" y2="137" stroke="{PAPER}" stroke-width="8"/>'
            f'<line x1="158" y1="137" x2="158" y2="160" stroke="{COPPER}" stroke-width="7"/>'
            # Subtle dielectric coupling field lines in center
            f'<path d="M116 98 C122 118 122 138 116 158" stroke="{TEAL}" stroke-width="4.5" stroke-dasharray="6 7" opacity="0.85"/>'
            f'</g>'
            f'<circle cx="84" cy="85" r="4.5" fill="{TEAL}"/>'
            f'<circle cx="158" cy="171" r="4.5" fill="{COPPER}"/>'
        )
    elif slug == "rustlayout":
        # Multi-layer overlapping GDS mask polygons + precision optical zoom reticle
        body += (
            f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
            # Lower metal / diffusion mask layer (copper, stippled)
            f'<rect x="74" y="92" width="68" height="68" rx="6" fill="#2A1D17" stroke="{COPPER}" stroke-width="8"/>'
            f'<line x1="88" y1="146" x2="128" y2="106" stroke="{COPPER}" stroke-width="4.5" opacity="0.7"/>'
            # Upper metal mask layer (mint, overlapping)
            f'<rect x="114" y="96" width="68" height="68" rx="6" fill="#123030" stroke="{TEAL}" stroke-width="8"/>'
            f'<line x1="128" y1="112" x2="168" y2="152" stroke="{TEAL}" stroke-width="4.5" opacity="0.7"/>'
            # Precision optical viewport corner brackets (warm paper)
            f'<path d="M68 88 V72 H84 M172 72 H188 V88 M68 168 V184 H84 M172 184 H188 V168" stroke="{PAPER}" stroke-width="7.5"/>'
            f'</g>'
            # Central exact-DBU snap crosshair marker
            f'<circle cx="128" cy="128" r="8" fill="{INK}" stroke="{PAPER}" stroke-width="4"/>'
            f'<circle cx="128" cy="128" r="3" fill="{COPPER}"/>'
        )
    elif slug == "rustschem":
        # Symmetric Razavi differential-pair schematic topology with copper inputs, paper channels & mint outputs
        body += (
            f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
            # Top supply rail + tail source node
            f'<line x1="78" y1="74" x2="178" y2="74" stroke="{PAPER}" stroke-width="7"/>'
            f'<line x1="98" y1="74" x2="98" y2="104" stroke="{TEAL}" stroke-width="6.5"/>'
            f'<line x1="158" y1="74" x2="158" y2="104" stroke="{TEAL}" stroke-width="6.5"/>'
            # Left & right mirrored MOSFET gate + channel glyphs
            f'<line x1="66" y1="122" x2="86" y2="122" stroke="{COPPER}" stroke-width="7"/>'
            f'<line x1="86" y1="106" x2="86" y2="138" stroke="{COPPER}" stroke-width="7"/>'
            f'<line x1="98" y1="104" x2="98" y2="140" stroke="{PAPER}" stroke-width="8"/>'
            f'<line x1="190" y1="122" x2="170" y2="122" stroke="{COPPER}" stroke-width="7"/>'
            f'<line x1="170" y1="106" x2="170" y2="138" stroke="{COPPER}" stroke-width="7"/>'
            f'<line x1="158" y1="104" x2="158" y2="140" stroke="{PAPER}" stroke-width="8"/>'
            # Differential tail bridge & tail current branch
            f'<path d="M98 140 V158 H158 V140" stroke="{PAPER}" stroke-width="7"/>'
            f'<line x1="128" y1="158" x2="128" y2="184" stroke="{TEAL}" stroke-width="7"/>'
            f'</g>'
            # Precision schematic solder junction dots
            f'<circle cx="98" cy="96" r="6" fill="{TEAL}" stroke="{INK}" stroke-width="2.5"/>'
            f'<circle cx="158" cy="96" r="6" fill="{TEAL}" stroke="{INK}" stroke-width="2.5"/>'
            f'<circle cx="128" cy="158" r="6.5" fill="{COPPER}" stroke="{INK}" stroke-width="2.5"/>'
            f'<circle cx="66" cy="122" r="5" fill="{COPPER}"/>'
            f'<circle cx="190" cy="122" r="5" fill="{COPPER}"/>'
        )
    elif slug == "rustsram":
        # 2x2 SRAM bitcell matrix with copper wordlines, mint differential bitlines & bottom sense latch
        body += (
            f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
            # Horizontal wordlines (copper)
            f'<line x1="66" y1="96" x2="190" y2="96" stroke="{COPPER}" stroke-width="7"/>'
            f'<line x1="66" y1="138" x2="190" y2="138" stroke="{COPPER}" stroke-width="7"/>'
            # Vertical differential bitline pairs (mint)
            f'<line x1="94" y1="70" x2="94" y2="168" stroke="{TEAL}" stroke-width="6"/>'
            f'<line x1="112" y1="70" x2="112" y2="168" stroke="{TEAL}" stroke-width="6" opacity="0.65"/>'
            f'<line x1="144" y1="70" x2="144" y2="168" stroke="{TEAL}" stroke-width="6"/>'
            f'<line x1="162" y1="70" x2="162" y2="168" stroke="{TEAL}" stroke-width="6" opacity="0.65"/>'
            # 2x2 bitcell storage cores (paper frames)
            f'<rect x="85" y="83" width="36" height="26" rx="5" fill="#162637" stroke="{PAPER}" stroke-width="6.5"/>'
            f'<rect x="135" y="83" width="36" height="26" rx="5" fill="#162637" stroke="{PAPER}" stroke-width="6.5"/>'
            f'<rect x="85" y="125" width="36" height="26" rx="5" fill="#162637" stroke="{PAPER}" stroke-width="6.5"/>'
            f'<rect x="135" y="125" width="36" height="26" rx="5" fill="#162637" stroke="{PAPER}" stroke-width="6.5"/>'
            # Bottom sense-amplifier differential bar
            f'<path d="M84 176 H172" stroke="{PAPER}" stroke-width="7.5"/>'
            f'</g>'
            f'<circle cx="103" cy="96" r="4.5" fill="{TEAL}"/>'
            f'<circle cx="153" cy="96" r="4.5" fill="{COPPER}"/>'
            f'<circle cx="103" cy="138" r="4.5" fill="{COPPER}"/>'
            f'<circle cx="153" cy="138" r="4.5" fill="{TEAL}"/>'
            f'<circle cx="128" cy="176" r="7.5" fill="{TEAL}" stroke="{INK}" stroke-width="3"/>'
        )
    elif slug == "rustspice":
        # Copper step input -> damped transient response curve + mint adjoint slope tangent
        body += (
            f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
            f'<line x1="64" y1="162" x2="192" y2="162" stroke="#284056" stroke-width="4"/>'
            # Step input
            f'<path d="M66 162 H92 V94 H108" stroke="{COPPER}" stroke-width="8" opacity="0.9"/>'
            # Damped transient curve
            f'<path d="M92 162 C108 160 116 82 138 86 C154 89 162 120 176 112 C182 109 187 108 192 108" '
            f'stroke="{PAPER}" stroke-width="10"/>'
            # Adjoint sensitivity tangent
            f'<line x1="94" y1="144" x2="144" y2="86" stroke="{TEAL}" stroke-width="7"/>'
            f'</g>'
            f'<circle cx="119" cy="115" r="8.5" fill="{TEAL}" stroke="{INK}" stroke-width="3"/>'
            f'<circle cx="192" cy="108" r="6" fill="{PAPER}"/>'
        )
    elif slug == "rustdrc":
        # Parallel mask bars with exact-DBU spacing caliper & mint DRC-clean checkmark
        body += (
            f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
            f'<rect x="66" y="76" width="44" height="104" rx="7" fill="{COPPER_SOFT}" stroke="{COPPER}" stroke-width="7"/>'
            f'<rect x="146" y="76" width="44" height="104" rx="7" fill="{TEAL_SOFT}" stroke="{TEAL}" stroke-width="7"/>'
            # Precision caliper gap arrows between bars
            f'<line x1="114" y1="104" x2="142" y2="104" stroke="{PAPER}" stroke-width="6"/>'
            f'<path d="M120 97 L113 104 L120 111 M136 97 L143 104 L136 111" stroke="{PAPER}" stroke-width="5"/>'
            # Verified check shield badge at lower center
            f'<circle cx="128" cy="154" r="24" fill="#132435" stroke="{TEAL}" stroke-width="6"/>'
            f'<path d="M117 154 L125 162 L140 145" stroke="{TEAL}" stroke-width="7"/>'
            f'</g>'
        )
    elif slug == "rustlvs":
        # Balanced bipartite layout-vs-schematic comparison bridge with central equivalence lock
        body += (
            f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
            # Left layout net graph node stack (copper)
            f'<rect x="66" y="80" width="38" height="32" rx="6" fill="{COPPER_SOFT}" stroke="{COPPER}" stroke-width="6"/>'
            f'<rect x="66" y="144" width="38" height="32" rx="6" fill="{COPPER_SOFT}" stroke="{COPPER}" stroke-width="6"/>'
            # Right schematic net graph node stack (mint)
            f'<rect x="152" y="80" width="38" height="32" rx="6" fill="{TEAL_SOFT}" stroke="{TEAL}" stroke-width="6"/>'
            f'<rect x="152" y="144" width="38" height="32" rx="6" fill="{TEAL_SOFT}" stroke="{TEAL}" stroke-width="6"/>'
            # Bijection equivalence edges
            f'<line x1="106" y1="96" x2="150" y2="96" stroke="{PAPER}" stroke-width="6"/>'
            f'<line x1="106" y1="160" x2="150" y2="160" stroke="{PAPER}" stroke-width="6"/>'
            f'<line x1="106" y1="106" x2="150" y2="150" stroke="{MUTED}" stroke-width="4" stroke-dasharray="6 6"/>'
            # Center match badge
            f'<circle cx="128" cy="128" r="21" fill="#132435" stroke="{TEAL}" stroke-width="5.5"/>'
            f'<path d="M118 128 L125 135 L139 120" stroke="{TEAL}" stroke-width="6.5"/>'
            f'</g>'
        )
    elif slug == "rustsim":
        # Multi-channel digital waveforms (CLK copper + 4-state data bus paper/mint + SDF delay edge)
        body += (
            f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
            # Clock trace (top, copper)
            f'<path d="M64 104 H82 V78 H106 V104 H130 V78 H154 V104 H192" stroke="{COPPER}" stroke-width="7.5"/>'
            # Data bus envelope (middle, paper)
            f'<path d="M64 134 H98 L108 122 H152 L162 134 H192" stroke="{PAPER}" stroke-width="6.5"/>'
            f'<path d="M64 134 H98 L108 146 H152 L162 134 H192" stroke="{PAPER}" stroke-width="6.5"/>'
            # SDF delayed output trace (bottom, mint)
            f'<path d="M64 174 H122 L134 156 H192" stroke="{TEAL}" stroke-width="8"/>'
            f'<line x1="106" y1="108" x2="122" y2="156" stroke="{TEAL}" stroke-width="4" stroke-dasharray="5 5"/>'
            f'</g>'
            f'<circle cx="106" cy="104" r="5.5" fill="{COPPER}"/>'
            f'<circle cx="134" cy="156" r="6.5" fill="{TEAL}"/>'
        )
    elif slug == "rusteda-common":
        # Three precision isometric silicon stack planes + central bus spine
        body += (
            f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
            # Bottom compute plane (mint)
            f'<path d="M76 154 L128 182 L180 154" stroke="{TEAL}" stroke-width="10"/>'
            # Middle mmap workspace plane (copper)
            f'<path d="M76 128 L128 156 L180 128" stroke="{COPPER}" stroke-width="10"/>'
            # Top typed arena plane (warm paper)
            f'<path d="M76 102 L128 74 L180 102 L128 130 Z" fill="#162637" stroke="{PAPER}" stroke-width="9"/>'
            f'</g>'
            f'<circle cx="128" cy="102" r="7" fill="{TEAL}"/>'
        )
    elif slug == "rusteda-studio":
        # Split die inspection viewport with highlighted critical path & crosshair
        body += (
            f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
            f'<rect x="70" y="76" width="116" height="104" rx="12" fill="#132233" stroke="{PAPER}" stroke-width="8"/>'
            f'<line x1="70" y1="104" x2="186" y2="104" stroke="{PAPER}" stroke-width="6"/>'
            f'<line x1="106" y1="104" x2="106" y2="180" stroke="{BORDER}" stroke-width="5"/>'
            f'<path d="M120 156 L142 126 L168 142" stroke="{TEAL}" stroke-width="9"/>'
            f'<line x1="82" y1="124" x2="96" y2="124" stroke="{COPPER}" stroke-width="6"/>'
            f'<line x1="82" y1="142" x2="96" y2="142" stroke="{MUTED}" stroke-width="6"/>'
            f'<line x1="82" y1="160" x2="96" y2="160" stroke="{MUTED}" stroke-width="6"/>'
            f'</g>'
            f'<circle cx="120" cy="156" r="6" fill="{COPPER}"/>'
            f'<circle cx="142" cy="126" r="6" fill="{PAPER}"/>'
            f'<circle cx="168" cy="142" r="6.5" fill="{TEAL}"/>'
        )
    else:
        # RustEDA Suite: Closed-Loop Silicon Forge (copper forward + mint feedback + forged die core)
        body += (
            f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
            # Top forward copper arc (RTL -> silicon)
            f'<path d="M68 112 V88 A14 14 0 0 1 82 74 H174 A14 14 0 0 1 188 88 V104" stroke="{COPPER}" stroke-width="11"/>'
            f'<path d="M174 92 L188 108 L201 92" stroke="{COPPER}" stroke-width="9"/>'
            # Bottom verified feedback mint arc (silicon -> next iteration)
            f'<path d="M188 144 V168 A14 14 0 0 1 174 182 H82 A14 14 0 0 1 68 168 V152" stroke="{TEAL}" stroke-width="11"/>'
            f'<path d="M55 164 L68 148 L82 164" stroke="{TEAL}" stroke-width="9"/>'
            # Central forged silicon diamond core
            f'<path d="M128 96 L160 128 L128 160 L96 128 Z" fill="#17293B" stroke="{PAPER}" stroke-width="9"/>'
            f'</g>'
            f'<circle cx="128" cy="128" r="9.5" fill="{TEAL}"/>'
        )
    return body


def wordmark(slug: str, display: str, subtitle: str, badge: str) -> str:
    """Crisp 760x176 two-tone wordmark with hardware bezel, legible subtitle & right category badge."""
    size = 56 if len(display) <= 10 else 43
    uid = f"wm-{slug}"
    body = (
        f'<defs>'
        f'<linearGradient id="{uid}-bg" x1="0" y1="0" x2="1" y2="1">'
        f'<stop offset="0%" stop-color="#132130"/>'
        f'<stop offset="100%" stop-color="#091018"/>'
        f'</linearGradient>'
        f'<linearGradient id="{uid}-accent" x1="0" y1="0" x2="1" y2="0">'
        f'<stop offset="0%" stop-color="{COPPER}"/>'
        f'<stop offset="100%" stop-color="{TEAL}"/>'
        f'</linearGradient>'
        f'</defs>'
        f'<rect x="1.5" y="1.5" width="757" height="173" rx="28" fill="url(#{uid}-bg)" stroke="#2A4055" stroke-width="3"/>'
        f'<g transform="translate(22 22) scale(.515625)">{mark(slug, uid=uid + "-m")}</g>'
    )
    body += brand_title(178, 88, display, size, weight=700, letter_spacing="-1.0")
    body += text(180, 128, subtitle, 21, "#B8CAD8", weight=500)
    # Bottom accent trace connecting mark to right hardware bus
    body += f'<rect x="180" y="148" width="548" height="3" rx="1.5" fill="url(#{uid}-accent)" opacity="0.85"/>'
    # Right-side precision hardware badge + pin bus (eliminates empty right void)
    badge_w = max(112, len(badge) * 10 + 30)
    bx = 728 - badge_w
    body += f'<rect x="{bx}" y="30" width="{badge_w}" height="32" rx="8" fill="#132435" stroke="#2D475F" stroke-width="1.5"/>'
    body += text(bx + badge_w / 2, 51, badge, 13, TEAL, weight=700, mono=True, text_anchor="middle", letter_spacing="1.2")
    # Subtle 3-pin bus motif on right edge
    body += (
        f'<g stroke-linecap="round" stroke-width="2.5">'
        f'<line x1="684" y1="92" x2="728" y2="92" stroke="{COPPER}" opacity="0.7"/>'
        f'<line x1="664" y1="108" x2="728" y2="108" stroke="{BORDER}" opacity="0.9"/>'
        f'<line x1="696" y1="124" x2="728" y2="124" stroke="{TEAL}" opacity="0.8"/>'
        f'</g>'
        f'<circle cx="684" cy="92" r="3.5" fill="{COPPER}"/>'
        f'<circle cx="664" cy="108" r="3" fill="{MUTED}"/>'
        f'<circle cx="696" cy="124" r="3.5" fill="{TEAL}"/>'
    )
    return svg(760, 176, body, f"{display} wordmark", subtitle)


def wire(path: str, color: str = BORDER, width: float = 2.2) -> str:
    return (f'<path d="{path}" fill="none" stroke="{color}" stroke-width="{width}" '
            'stroke-linecap="round" stroke-linejoin="round"/>')


def pulse(a: tuple[float, float], b: tuple[float, float], progress: float, color: str = TEAL) -> str:
    if not 0 <= progress <= 1:
        return ""
    x, y = a[0] + (b[0] - a[0]) * progress, a[1] + (b[1] - a[1]) * progress
    return (f'<circle cx="{x:.2f}" cy="{y:.2f}" r="10" fill="{color}" opacity=".18"/>'
            f'<circle cx="{x:.2f}" cy="{y:.2f}" r="4.2" fill="{color}"/>')


def base_canvas(slug: str, display: str, right_pipeline: str,
                cards: list[tuple[int, int, str, str]], active_card: int) -> str:
    """Unified 1200x400 Signal Forge v2 canvas with dynamic active-stage card illumination."""
    uid = f"bn-{slug}"
    body = (
        f'<rect x="1" y="1" width="{WIDTH - 2}" height="{HEIGHT - 2}" rx="22" '
        f'fill="{INK}" stroke="#263B4F" stroke-width="2"/>'
    )
    # Subtle silicon alignment grid
    body += '<g opacity=".14">'
    for x in range(28, WIDTH - 16, 28):
        for y in range(104, 332, 28):
            body += f'<circle cx="{x}" cy="{y}" r=".85" fill="{MUTED}"/>'
    body += '</g>'
    # Header row
    body += f'<g transform="translate(28 17) scale(.203125)">{mark(slug, uid=uid + "-m")}</g>'
    body += brand_title(92, 54, display, 30, weight=700, letter_spacing="-0.6")
    body += text(1170, 50, right_pipeline, 14, "#B4C7D6", weight=700, mono=True,
                 text_anchor="end", letter_spacing="0.8")
    # Crisp segmented hardware divider (no GIF gradient banding)
    body += (f'<rect x="28" y="82" width="360" height="2" rx="1" fill="{COPPER}" opacity="0.8"/>'
             f'<rect x="394" y="82" width="412" height="2" rx="1" fill="{BORDER}"/>'
             f'<rect x="812" y="82" width="360" height="2" rx="1" fill="{TEAL}" opacity="0.8"/>')

    # 3 Stage cards with active-card illumination
    for idx, (x, w, number, label) in enumerate(cards):
        is_active = idx == active_card
        accent = COPPER if idx == 0 else TEAL
        stroke = accent if is_active else BORDER
        sw = "2.2" if is_active else "1.4"
        pill_bg = (COPPER_SOFT if idx == 0 else TEAL_SOFT) if is_active else "#162434"
        pill_fg = accent if is_active else MUTED
        title_fg = PAPER if is_active else "#C2D1DD"
        body += f'<rect x="{x}" y="98" width="{w}" height="226" rx="14" fill="{PANEL}" stroke="{stroke}" stroke-width="{sw}"/>'
        if is_active:
            body += f'<rect x="{x + 14}" y="98" width="{w - 28}" height="3" rx="1.5" fill="{accent}"/>'
        body += f'<rect x="{x + 16}" y="112" width="32" height="22" rx="6" fill="{pill_bg}" stroke="{stroke}" stroke-width="1"/>'
        body += text(x + 32, 128, number, 12, pill_fg, weight=700, mono=True, text_anchor="middle")
        body += text(x + 58, 128, label, 13.5, title_fg, weight=700, letter_spacing="0.6")
    return body


def cli_bar(cmd: str, tag: str) -> str:
    body = f'<rect x="28" y="340" width="1144" height="42" rx="10" fill="{PANEL_WELL}" stroke="{BORDER}" stroke-width="1.5"/>'
    body += text(46, 366, "$", 15, TEAL, weight=700, mono=True)
    body += text(68, 366, cmd, 13.5, PAPER, mono=True)
    tag_w = max(116, len(tag) * 8.5 + 24)
    tx = 1160 - tag_w
    body += f'<rect x="{tx}" y="348" width="{tag_w}" height="26" rx="6" fill="{COPPER_SOFT}" stroke="{COPPER}" stroke-width="1" opacity="0.9"/>'
    body += text(tx + tag_w / 2, 365.5, tag, 12, COPPER, weight=700, mono=True, text_anchor="middle")
    return body


def stage_arrows(t: float, pairs: list[tuple[int, int, str, float]]) -> str:
    body = ""
    for start, end, color, offset in pairs:
        body += wire(f"M{start} 211 H{end - 8}", color, 2.5)
        body += wire(f"M{end - 15} 204 L{end - 6} 211 L{end - 15} 218", color, 2.5)
        body += pulse((start, 211), (end - 10, 211), ((t - offset) * 3.5) % 1, color)
    return body


def status_pill(cx: float, y: float, label: str, color: str = TEAL) -> str:
    pw = max(180, len(label) * 8.4 + 28)
    bg = COPPER_SOFT if color == COPPER else TEAL_SOFT
    return (
        f'<rect x="{cx - pw / 2:.1f}" y="{y - 17}" width="{pw:.1f}" height="24" rx="6" '
        f'fill="{bg}" stroke="{color}" stroke-width="1.2"/>'
        + text(cx, y, label, 12, color, weight=700, mono=True, text_anchor="middle", letter_spacing="0.8")
    )


def banner_rusteda(frame: int) -> str:
    """RustEDA: RTL + disk workspace -> native RustSys/RustROAD/RustSTA loop -> verified receipt."""
    t = frame / FRAMES
    stage = min(3, int(t * 4))
    active_card = 0 if stage == 0 else (1 if stage in (1, 2) else 2)
    cards = [
        (28, 304, "01", "RTL & WORKSPACE"),
        (398, 412, "02", "NATIVE ENGINE LOOP"),
        (876, 296, "03", "VERIFIED RECEIPT"),
    ]
    body = base_canvas("rusteda", "RustEDA", "RTL  →  SYNTH · P&R · STA  →  VERIFIED GDS", cards, active_card)

    code = [
        ("module ibex_core (", PAPER),
        ("  input  clk_i, rst_ni,", MUTED),
        ("  output instr_req_o", MUTED),
        (");", PAPER),
        ("  always_ff @(posedge clk_i)", COPPER),
        ("    if (!rst_ni) pc_q <= 0;", TEAL),
        ("endmodule", PAPER),
    ]
    revealed = min(len(code), 2 + int(t * 28))
    for i, (line, color) in enumerate(code):
        op = "1" if i < revealed else ".22"
        body += text(44, 162 + i * 20, line, 13, color, mono=True, opacity=op)
    body += text(44, 308, "workspace.lock · --base-rev rev0", 12, TEAL, weight=700, mono=True)
    body += stage_arrows(t, [(340, 390, COPPER, 0.05), (818, 868, TEAL, 0.30)])

    boxes = [
        (416, "RustSys", "RTL → cells", "ABC CEC", stage >= 0, stage == 0),
        (548, "RustROAD", "Place · CTS", "Route · GDS", stage >= 1, stage == 1),
        (680, "RustSTA", "RC Timing", "path1 · slack", stage >= 2, stage == 2),
    ]
    for bx, btitle, sub1, sub2, reached, current in boxes:
        stroke = COPPER if current and btitle == "RustSys" else (TEAL if reached else BORDER)
        sw = "2.4" if current else "1.8"
        body += f'<rect x="{bx}" y="152" width="112" height="78" rx="10" fill="{PANEL_WELL}" stroke="{stroke}" stroke-width="{sw}"/>'
        body += text(bx + 12, 177, btitle, 14.5, PAPER, weight=700)
        body += text(bx + 12, 198, sub1, 11.5, MUTED, mono=True)
        body += text(bx + 12, 217, sub2, 11.5, TEAL if reached else DIM, weight=700, mono=True)
    for sx, ex, col in [(528, 548, COPPER), (660, 680, TEAL)]:
        body += wire(f"M{sx} 191 H{ex}", col, 2.4)
        body += pulse((sx, 191), (ex, 191), (t * 4) % 1, col)

    # Closed-loop revision feedback trace
    fb_active = stage >= 2
    fb_color = COPPER if stage == 3 else (TEAL if fb_active else BORDER)
    body += wire("M736 230 V260 H472 V230", fb_color, 2.4)
    body += wire("M466 238 L472 230 L478 238", fb_color, 2.4)
    if fb_active:
        body += pulse((736, 260), (472, 260), ((t - 0.35) * 3) % 1, COPPER)
    for rx, rlabel in [(472, "rev1"), (604, "rev2"), (736, "rev3")]:
        body += f'<circle cx="{rx}" cy="260" r="5" fill="{INK}" stroke="{fb_color}" stroke-width="2.2"/>'
        body += text(rx, 279, rlabel, 11, COPPER if fb_active else MUTED, weight=700, mono=True, text_anchor="middle")

    body += status_pill(604, 309, [
        "SYNTHESIZE & PROVE CEC",
        "PLACE, CTS & ROUTE GDS",
        "EXTRACT RC & TIME PATHS",
        "COMMIT REVISION RECEIPT",
    ][stage], COPPER if stage == 0 else TEAL)

    body += text(894, 168, "rusteda.v1", 22, TEAL, weight=700, mono=True)
    body += text(1154, 167, "rev3", 14, COPPER, weight=700, mono=True, text_anchor="end")
    for i, (k, v, c) in enumerate([
        ("equivalence", "ABC CEC", TEAL),
        ("signoff", "DRC · LVS", TEAL),
        ("timing", "TT + SS RC", PAPER),
        ("outputs", "DEF · SPEF · GDS", COPPER),
    ]):
        y = 202 + i * 26
        body += text(894, y, k, 13, MUTED, mono=True)
        body += text(1154, y, v, 13.5, c, weight=700, mono=True, text_anchor="end")
    body += text(894, 308, "3 PDKs · 0 daemon · JSON", 12, TEAL, weight=700, mono=True)

    body += cli_bar("./rusteda flow exec --manifest compose/be/prefix-manifest.json --output run/out", "RTL → GDS")
    return svg(WIDTH, HEIGHT, body, "RustEDA: native RTL-to-GDS pipeline",
               "RTL flows through RustSys, RustROAD and RustSTA in a revisioned daemonless workspace to emit verified GDS and receipts.")


def banner_rustsys(frame: int) -> str:
    """RustSys: Verilog/SV -> AIG optimization & tech mapping -> mapped gates + ABC CEC."""
    t = frame / FRAMES
    stage = min(3, int(t * 4))
    active_card = 0 if stage == 0 else (1 if stage in (1, 2) else 2)
    cards = [
        (28, 326, "01", "RTL / SYSTEMVERILOG"),
        (420, 294, "02", "AIG OPT & MAP"),
        (780, 392, "03", "MAPPED NETLIST + LEC"),
    ]
    body = base_canvas("rustsys", "RustSys", "VERILOG  →  AIG OPT & MAP  →  PROVEN GATES", cards, active_card)

    code = [
        ("module enabled_and (", PAPER),
        ("  input  clk, en,", MUTED),
        ("  input  [7:0] a, b,", MUTED),
        ("  output reg [7:0] q", MUTED),
        (");", PAPER),
        ("  always @(posedge clk)", COPPER),
        ("    if (en) q <= a & b;", TEAL),
        ("endmodule", PAPER),
    ]
    revealed = min(len(code), 1 + int(t * 32))
    for i, (line, color) in enumerate(code):
        op = "1" if i < revealed else ".20"
        body += text(44, 160 + i * 20, line, 13.5, color, mono=True, opacity=op)
    if t < 0.24:
        row = max(0, revealed - 1)
        body += f'<rect x="{46 + min(26, len(code[row][0])) * 8.1}" y="{148 + row * 20}" width="7" height="15" fill="{TEAL}"/>'
    body += stage_arrows(t, [(362, 412, COPPER, 0.05), (722, 772, TEAL, 0.33)])

    nodes = [
        (456, 178), (456, 240), (502, 152), (502, 209),
        (502, 268), (558, 178), (558, 240), (616, 209), (674, 209),
    ]
    edges = [(0, 3), (1, 3), (2, 5), (3, 5), (3, 6), (4, 6), (5, 7), (6, 7), (7, 8)]
    energized = t >= 0.22
    for i, (a, b) in enumerate(edges):
        xa, ya = nodes[a]
        xb, yb = nodes[b]
        pruned = (a in (2, 4)) and t >= 0.40
        c = BORDER_SOFT if pruned else (TEAL if (energized and (i + frame // 4) % 3 != 0) else BORDER)
        body += wire(f"M{xa} {ya} L{xb} {yb}", c, 2.2)
    red_op = "0.18" if t >= 0.40 else "0.85"
    for i, (x, y) in enumerate(nodes):
        fade = red_op if i in (2, 4) else "1"
        fill = TEAL if energized and (i + frame // 3) % 4 == 0 else PANEL_WELL
        stroke = TEAL if energized and i not in (2, 4) else BORDER
        body += f'<circle cx="{x}" cy="{y}" r="8" fill="{fill}" stroke="{stroke}" stroke-width="2.2" opacity="{fade}"/>'
    body += status_pill(567, 308, ["ELABORATE RTL", "REWRITE AIG CUTS", "MAP STD CELLS", "PROVE EQUIVALENCE"][stage],
                        COPPER if stage == 0 else TEAL)

    active = t >= 0.50
    body += text(800, 176, "a", 13, MUTED, mono=True)
    body += text(800, 218, "b", 13, MUTED, mono=True)
    body += text(796, 148, "en", 12, MUTED, mono=True)
    body += text(794, 268, "clk", 12, MUTED, mono=True)
    body += wire("M826 172 H858 M826 214 H858", COPPER if active else BORDER, 2.4)
    body += (f'<path d="M858 158 H880 C912 158 912 228 880 228 H858 Z" '
             f'fill="{PANEL_WELL}" stroke="{COPPER if active else MUTED}" stroke-width="2.2"/>')
    body += text(873, 199, "&", 19, PAPER, weight=700, mono=True)
    body += text(880, 248, "AND×8", 11.5, MUTED, mono=True, text_anchor="middle")
    body += wire("M904 193 H924", TEAL if active else BORDER, 2.4)
    body += f'<path d="M924 156 L952 169 V226 L924 239 Z" fill="{PANEL_WELL}" stroke="{TEAL if active else MUTED}" stroke-width="2.2"/>'
    body += text(933, 203, "M", 12, PAPER, weight=700, mono=True)
    body += wire("M826 144 H938 V162", TEAL if active else BORDER, 2.2)
    body += wire("M952 197 H998 M826 263 H982 V236 H998", TEAL if active else BORDER, 2.2)
    body += f'<rect x="998" y="170" width="76" height="82" rx="7" fill="{PANEL_WELL}" stroke="{TEAL if active else MUTED}" stroke-width="2.2"/>'
    body += text(1010, 202, "D", 14, PAPER, weight=700, mono=True)
    body += text(1052, 202, "Q", 14, PAPER, weight=700, mono=True)
    body += f'<path d="M998 228 L1010 236 L998 244" fill="none" stroke="{MUTED}" stroke-width="1.8"/>'
    body += text(1036, 158, "DFF×8", 11.5, MUTED, mono=True, text_anchor="middle")
    body += wire("M1074 197 H1142 M1118 197 V282 H914 V218 H924", TEAL if active else BORDER, 2.4)
    body += f'<circle cx="1118" cy="197" r="3.5" fill="{TEAL if active else BORDER}"/>'
    body += text(1148, 202, "q", 14, TEAL, weight=700, mono=True)
    if active:
        body += pulse((1076, 197), (1140, 197), ((t - 0.50) * 6) % 1, TEAL)
        body += pulse((828, 263), (980, 263), ((t - 0.50) * 6) % 1, COPPER)
    body += status_pill(976, 308, "ABC CEC · EQUIVALENT" if stage == 3 else "SKY130 · GF180 · IHP",
                        TEAL if stage == 3 else COPPER)

    body += cli_bar("rustsys synth --top core --lib sky130_hd.lib --out mapped.v rtl.v", "RTL → gates")
    return svg(WIDTH, HEIGHT, body, "RustSys: bounded synthesis and equivalence",
               "Verilog RTL is elaborated, optimized on an AIG, technology-mapped to standard cells and formally proved equivalent.")


def banner_ruststa(frame: int) -> str:
    """RustSTA: Design inputs -> timing DAG propagation -> path1 report."""
    t = frame / FRAMES
    stage = min(3, int(t * 4))
    active_card = 0 if stage == 0 else (1 if stage in (1, 2) else 2)
    cards = [
        (28, 294, "01", "DESIGN INPUTS"),
        (388, 424, "02", "TIMING GRAPH & RC"),
        (878, 294, "03", "CRITICAL PATH"),
    ]
    body = base_canvas("ruststa", "RustSTA", "NETLIST + SPEF  →  PROPAGATE  →  SLACK", cards, active_card)

    for i, (name, label) in enumerate([
        ("mapped.v", "gate-level netlist"),
        ("cells.lib", "NLDM 1D–3D tables"),
        ("design.sdc", "clocks & constraints"),
        ("routed.spef", "extracted RC trees"),
    ]):
        y = 160 + 38 * i
        color = COPPER if (i == stage or stage >= 1) else MUTED
        body += wire(f"M46 {y - 10} H60 L67 {y - 3} V{y + 12} H46 Z", color, 2.0)
        body += text(82, y, name, 14.5, PAPER, weight=700, mono=True)
        body += text(82, y + 16, label, 11.5, MUTED)
    body += stage_arrows(t, [(330, 380, COPPER, 0.0), (820, 870, TEAL, 0.25)])

    critical = [
        ((464, 206), (524, 166)), ((524, 166), (602, 206)),
        ((602, 206), (682, 166)), ((682, 166), (736, 206)),
    ]
    other = [
        ((464, 206), (524, 250)), ((524, 250), (602, 206)),
        ((602, 206), (682, 250)), ((682, 250), (736, 206)),
    ]
    active = t >= 0.25
    for a, b in other:
        body += wire(f"M{a[0]} {a[1]} L{b[0]} {b[1]}", BORDER, 2.0)
    for i, (a, b) in enumerate(critical):
        color = TEAL if active else BORDER
        body += wire(f"M{a[0]} {a[1]} L{b[0]} {b[1]}", color, 3.2)
        if active:
            body += pulse(a, b, ((t - 0.25) * 4 - i * 0.23) % 1)
    for x, y in [(524, 166), (524, 250), (602, 206), (682, 166), (682, 250)]:
        color = TEAL if (active and y != 250) else BORDER
        body += f'<circle cx="{x}" cy="{y}" r="8.5" fill="{PANEL_WELL}" stroke="{color}" stroke-width="2.4"/>'
    for x, name, tag, col in [(416, "r0/Q", "launch", COPPER), (736, "r1/D", "capture", TEAL)]:
        body += f'<rect x="{x}" y="186" width="48" height="40" rx="6" fill="{PANEL_WELL}" stroke="{PAPER}" stroke-width="1.8"/>'
        body += wire(f"M{x} 214 L{x + 8} 219 L{x} 224", MUTED, 1.6)
        body += text(x + 24, 244, name, 12, PAPER, mono=True, text_anchor="middle")
        body += text(x + 24, 174, tag, 11.5, col, weight=700, text_anchor="middle")
    body += wire("M418 278 H456 V266 H496 V278 H536 V266 H576 V278 H616 V266 H656 V278 H696 V266 H782", COPPER, 2.0)
    body += status_pill(600, 309, [
        "BIND SPEF & LIBERTY",
        "PROPAGATE ARRIVALS",
        "RANK BOUNDED PATHS",
        "REPORT SLACK & DRV",
    ][stage], COPPER if stage == 0 else TEAL)

    body += text(896, 168, "path1", 24, TEAL, weight=700, mono=True)
    body += text(1154, 167, "setup", 14, COPPER, weight=700, mono=True, text_anchor="end")
    for i, (key, value, col) in enumerate([
        ("corners", "TT + SS", PAPER),
        ("wire model", "SPEF RC", PAPER),
        ("from", "r0/Q", COPPER),
        ("to", "r1/D", TEAL),
    ]):
        y = 202 + i * 26
        body += text(896, y, key, 13, MUTED, mono=True)
        body += text(1154, y, value, 13.5, col, weight=700, mono=True, text_anchor="end")
    body += text(896, 308, "Deterministic · 1/2/4 threads", 12, TEAL, weight=700, mono=True)

    body += cli_bar("ruststa run --workspace ./ws --base-rev rev1 --max-paths 5 --format json", "netlist → slack")
    return svg(WIDTH, HEIGHT, body, "RustSTA: static timing analysis",
               "Mapped netlist, Liberty, SDC and SPEF inputs feed a timing graph to propagate arrivals and report bounded paths.")


def banner_rustroad(frame: int) -> str:
    """RustROAD: Physical inputs -> Place/CTS/Route die grid -> DEF/SPEF/GDS."""
    t = frame / FRAMES
    stage = min(3, int(t * 4))
    active_card = 0 if stage == 0 else (1 if stage in (1, 2) else 2)
    cards = [
        (28, 294, "01", "PHYSICAL INPUTS"),
        (388, 424, "02", "PLACE · CTS · ROUTE"),
        (878, 294, "03", "SIGNOFF OUTPUTS"),
    ]
    body = base_canvas("rustroad", "RustROAD", "NETLIST + LEF  →  PLACE · CTS · ROUTE  →  GDSII", cards, active_card)

    for i, (name, label) in enumerate([
        ("mapped.v", "synthesized stdcells"),
        ("tech + cells.lef", "layers, vias & abstracts"),
        ("floorplan.json", "die area, rows & macros"),
    ]):
        y = 166 + 46 * i
        color = COPPER if (i == stage or stage >= 1) else MUTED
        body += wire(f"M46 {y - 10} H60 L67 {y - 3} V{y + 12} H46 Z", color, 2.0)
        body += text(82, y, name, 14.5, PAPER, weight=700, mono=True)
        body += text(82, y + 18, label, 12, MUTED)
    body += text(46, 308, "Exact i64 DBU · 0 float drift", 12, TEAL, weight=700, mono=True)
    body += stage_arrows(t, [(330, 380, COPPER, 0.05), (820, 870, TEAL, 0.30)])

    # Die viewport
    body += f'<rect x="410" y="148" width="380" height="134" rx="8" fill="{PANEL_WELL}" stroke="{BORDER}" stroke-width="1.5"/>'
    for ry in (156, 200, 244):
        body += wire(f"M418 {ry} H782", "#1D3040", 1.2)
        body += wire(f"M418 {ry + 26} H782", "#1D3040", 1.2)
        body += f'<rect x="422" y="{ry + 2}" width="32" height="22" rx="4" fill="{INK}" stroke="{BORDER}"/>'
        body += text(438, ry + 17, "TAP", 10, MUTED, mono=True, text_anchor="middle")
        body += f'<rect x="746" y="{ry + 2}" width="32" height="22" rx="4" fill="{INK}" stroke="{BORDER}"/>'
        body += text(762, ry + 17, "TAP", 10, MUTED, mono=True, text_anchor="middle")

    cts_active = t >= 0.22
    cts_col = COPPER if cts_active else BORDER
    body += wire("M410 190 H576 V202", cts_col, 2.4)
    body += wire("M576 224 V236 H490 V180", cts_col, 2.4)
    body += wire("M576 236 H694 V246", cts_col, 2.4)
    if cts_active:
        body += pulse((410, 190), (576, 190), ((t - 0.22) * 4) % 1, COPPER)
        body += pulse((576, 236), (694, 236), ((t - 0.22) * 4 - 0.3) % 1, COPPER)

    route_active = t >= 0.45
    r_col = TEAL if route_active else BORDER
    body += wire("M516 169 H540 M586 169 H604 M650 169 H662 V257 H672 M720 257 H738 V190 H790", r_col, 2.8)

    cells = [
        (466, 158, 50, "ff0", PAPER),
        (540, 158, 46, "u1", PAPER),
        (604, 158, 46, "u2", PAPER),
        (548, 202, 58, "clkbuf", COPPER if stage >= 1 else MUTED),
        (618, 202, 42, "u3", PAPER),
        (502, 246, 48, "u4", PAPER),
        (672, 246, 48, "ff1", PAPER),
    ]
    for cx, cy, cw, cname, ccol in cells:
        body += f'<rect x="{cx}" y="{cy}" width="{cw}" height="22" rx="4" fill="{INK}" stroke="{ccol}" stroke-width="1.8"/>'
        body += text(cx + cw / 2, cy + 15.5, cname, 11, PAPER, weight=700, mono=True, text_anchor="middle")

    for vx, vy in [(662, 169), (662, 257), (738, 257), (738, 190)]:
        body += f'<rect x="{vx - 3.5}" y="{vy - 3.5}" width="7" height="7" rx="1.5" fill="{PAPER if route_active else BORDER}"/>'
    if route_active:
        body += pulse((662, 169), (662, 257), ((t - 0.45) * 4) % 1, TEAL)
        body += pulse((738, 257), (738, 190), ((t - 0.45) * 4 - 0.4) % 1, TEAL)

    body += status_pill(600, 309, [
        "PLACE ROWS & WELL TAPS",
        "SYNTHESIZE CLOCK TREE",
        "ROUTE METAL & VIAS",
        "EXTRACT RC & STREAM GDS",
    ][stage], COPPER if stage == 0 else TEAL)

    body += text(896, 168, "chip.gds", 23, TEAL, weight=700, mono=True)
    body += text(1154, 167, "rev5", 14, COPPER, weight=700, mono=True, text_anchor="end")
    for i, (k, v, col) in enumerate([
        ("layout", "routed.def", PAPER),
        ("parasitics", "routed.spef", PAPER),
        ("checks", "DRC · tap · ant", TEAL),
        ("streamout", "DBU-exact GDS", COPPER),
    ]):
        y = 202 + i * 26
        body += text(896, y, k, 13, MUTED, mono=True)
        body += text(1154, y, v, 13, col, weight=700, mono=True, text_anchor="end")
    body += text(896, 308, "Single binary · no PGO", 12, TEAL, weight=700, mono=True)

    body += cli_bar("rustroad route --workspace ./ws --base-rev rev3 --config sky130-routing.json", "netlist → GDS")
    return svg(WIDTH, HEIGHT, body, "RustROAD: physical implementation to GDSII",
               "Standard cells are placed into rows with well taps, clock-tree buffered, routed on metal tracks, extracted and streamed to GDSII.")


def banner_rustspice(frame: int) -> str:
    """RustSpice: SPICE deck -> SoA/JIT LU + oscilloscope waveform -> waveforms & adjoint gradients."""
    t = frame / FRAMES
    stage = min(3, int(t * 4))
    active_card = 0 if stage == 0 else (1 if stage in (1, 2) else 2)
    cards = [
        (28, 294, "01", "SPICE NETLIST"),
        (388, 424, "02", "SOA · JIT LU · TRANSIENT"),
        (878, 294, "03", "WAVEFORMS & ∂V/∂θ"),
    ]
    body = base_canvas("rustspice", "RustSpice", "SPICE DECK  →  SOA & JIT LU  →  V(t) & ∂V/∂θ", cards, active_card)

    deck = [
        ("VDD vdd 0 DC 3.3", PAPER),
        ("VIN in1 0 PULSE(0 3.3)", COPPER),
        ("MP1 out in1 vdd PMOD", MUTED),
        ("MN1 out in1 0   NMOD", MUTED),
        ("CL1 out 0 20f", MUTED),
        (".tran 5p 2n", TEAL),
        (".adjoint V(out) d(W,R)", COPPER),
    ]
    revealed = min(len(deck), 2 + int(t * 28))
    for i, (line, color) in enumerate(deck):
        op = "1" if i < revealed else ".22"
        body += text(44, 162 + i * 20, line, 12.8, color, mono=True, opacity=op)
    body += text(44, 308, "Zero-copy lexer · f64 residual", 12, TEAL, weight=700, mono=True)
    body += stage_arrows(t, [(330, 380, COPPER, 0.05), (820, 870, TEAL, 0.30)])

    # Compute strip
    c1_stroke = COPPER if stage == 1 else (TEAL if stage >= 2 else BORDER)
    body += f'<rect x="410" y="148" width="380" height="44" rx="8" fill="{PANEL_WELL}" stroke="{c1_stroke}" stroke-width="1.8"/>'
    for px, pw, pill in [(420, 84, "SoA SIMD"), (512, 114, "Cranelift JIT"), (634, 68, "Metal"), (710, 70, "CUDA")]:
        body += f'<rect x="{px}" y="158" width="{pw}" height="24" rx="5" fill="{INK_HI}" stroke="{BORDER}"/>'
        body += text(px + pw / 2, 174.5, pill, 11.5, TEAL if stage >= 1 else MUTED, weight=700, mono=True, text_anchor="middle")

    # Oscilloscope viewport
    body += f'<rect x="410" y="202" width="380" height="82" rx="8" fill="{PANEL_WELL}" stroke="{TEAL if stage >= 2 else BORDER}" stroke-width="1.8"/>'
    for gy in (224, 243, 262):
        body += wire(f"M420 {gy} H780", "#1B2E3E", 1.1)
    body += wire("M426 264 H486 L498 220 H626 L638 264 H774", COPPER, 2.3)
    wave_active = t >= 0.22
    w_col = TEAL if wave_active else BORDER
    body += wire("M426 220 H490 C508 220 518 262 550 262 H630 C648 262 658 220 692 220 H774", w_col, 2.8)
    if wave_active:
        prog = ((t - 0.22) * 2.2) % 1
        wx = 426 + 348 * prog
        # Smooth analytical approximation of the inverter waveform for smooth probe tracking
        if prog < 0.19:
            wy = 220.0
        elif prog < 0.34:
            u = (prog - 0.19) / 0.15
            wy = 220.0 + 42.0 * (0.5 - 0.5 * math.cos(math.pi * u))
        elif prog < 0.60:
            wy = 262.0
        elif prog < 0.76:
            u = (prog - 0.60) / 0.16
            wy = 262.0 - 42.0 * (0.5 - 0.5 * math.cos(math.pi * u))
        else:
            wy = 220.0
        body += f'<circle cx="{wx:.1f}" cy="{wy:.1f}" r="9" fill="{TEAL}" opacity=".20"/>'
        body += f'<circle cx="{wx:.1f}" cy="{wy:.1f}" r="4.2" fill="{TEAL}"/>'
    body += text(428, 215, "V(in1)", 11, COPPER, weight=700, mono=True)
    body += text(772, 215, "V(out)", 11, TEAL, weight=700, mono=True, text_anchor="end")

    body += status_pill(600, 309, [
        "LOWER DEVICE AD IR",
        "ASSEMBLE SOA STAMPS",
        "FACTOR JIT SPARSE LU",
        "SOLVE V(t) & ADJOINT",
    ][stage], COPPER if stage == 0 else TEAL)

    body += text(896, 168, "V(t), ∂V/∂θ", 21, TEAL, weight=700, mono=True)
    body += text(1154, 167, "f64", 14, COPPER, weight=700, mono=True, text_anchor="end")
    for i, (k, v, col) in enumerate([
        ("analyses", ".op · .dc · .tran", PAPER),
        ("solver", "JIT Sparse LU", TEAL),
        ("adjoint", "1x L^T U^T", COPPER),
        ("bridge", "DLPack tensor", PAPER),
    ]):
        y = 202 + i * 26
        body += text(896, y, k, 13, MUTED, mono=True)
        body += text(1154, y, v, 13, col, weight=700, mono=True, text_anchor="end")
    body += text(896, 308, "CPU · CUDA · Metal", 12, TEAL, weight=700, mono=True)

    body += cli_bar("rustspice run ring_osc.sp --backend cpu && rustspice adjoint net.sp --target out", "netlist → ∂V/∂θ")
    return svg(WIDTH, HEIGHT, body, "RustSpice: differentiable SPICE simulation",
               "SPICE decks compile into SoA SIMD/GPU device stamps and sparse LU solvers to emit transient waveforms and adjoint gradients.")


def banner_common(frame: int) -> str:
    """RustEDA Common: Standard formats -> Arena IR & Mmap store -> Compute & CLI contract."""
    t = frame / FRAMES
    stage = min(3, int(t * 4))
    active_card = 0 if stage == 0 else (1 if stage in (1, 2) else 2)
    cards = [
        (28, 294, "01", "STANDARD FORMATS"),
        (388, 424, "02", "ARENA IR & MMAP STORE"),
        (878, 294, "03", "COMPUTE & CLI"),
    ]
    body = base_canvas("rusteda-common", "RustEDA Common", "FORMATS  →  ARENAS & MMAP  →  SOA COMPUTE", cards, active_card)

    for i, (name, label) in enumerate([
        (".v / .sv / .aig", "RTL, netlists & logic"),
        (".lib (NLDM 1–3D)", "SKY130 · GF180 · IHP"),
        (".sdc + .spef.gz", "clocks & RC parasitics"),
    ]):
        y = 166 + 46 * i
        color = COPPER if (i == stage or stage >= 1) else MUTED
        body += wire(f"M46 {y - 10} H60 L67 {y - 3} V{y + 12} H46 Z", color, 2.0)
        body += text(82, y, name, 14.5, PAPER, weight=700, mono=True)
        body += text(82, y + 18, label, 12, MUTED)
    body += text(46, 308, "Explicit diagnostics · 0 silent skips", 11.5, TEAL, weight=700, mono=True)
    body += stage_arrows(t, [(330, 380, COPPER, 0.05), (820, 870, TEAL, 0.30)])

    c1_stroke = COPPER if stage == 1 else (TEAL if stage >= 2 else BORDER)
    body += f'<rect x="410" y="148" width="380" height="58" rx="9" fill="{PANEL_WELL}" stroke="{c1_stroke}" stroke-width="2"/>'
    body += text(424, 170, "rusteda-core · Generational Arenas", 13, PAPER, weight=700, mono=True)
    for px, pw, pill in [(424, 62, "InstId"), (492, 56, "NetId"), (554, 56, "PinId"), (616, 62, "CellId"), (684, 94, "Interner")]:
        body += f'<rect x="{px}" y="179" width="{pw}" height="21" rx="5" fill="{INK_HI}" stroke="{BORDER}"/>'
        body += text(px + pw / 2, 194, pill, 10.5, TEAL if stage >= 1 else MUTED, weight=700, mono=True, text_anchor="middle")

    for ax in (520, 680):
        body += wire(f"M{ax} 206 V228", TEAL if stage >= 2 else BORDER, 2.2)
        if stage >= 1:
            body += pulse((ax, 206), (ax, 228), (t * 4) % 1, COPPER if stage == 1 else TEAL)

    c2_stroke = TEAL if stage >= 2 else BORDER
    body += f'<rect x="410" y="228" width="380" height="56" rx="9" fill="{PANEL_WELL}" stroke="{c2_stroke}" stroke-width="2"/>'
    body += text(424, 250, "rusteda-workspace · Mmap Revisions", 13, PAPER, weight=700, mono=True)
    body += text(424, 272, "workspace.lock · --base-rev · *.rbin", 12, TEAL if stage >= 2 else MUTED, mono=True)

    body += status_pill(600, 309, [
        "PARSE EDA FORMATS",
        "INTERN TYPED ARENAS",
        "MMAP SIDE-TABLES",
        "LOWER SOA / CSR VIEWS",
    ][stage], COPPER if stage == 0 else TEAL)

    body += text(896, 168, "SoA / CSR", 22, TEAL, weight=700, mono=True)
    body += text(1154, 167, "rusteda.v1", 13, COPPER, weight=700, mono=True, text_anchor="end")
    for i, (k, v, col) in enumerate([
        ("cpu_ref", "Rayon det. f64", PAPER),
        ("gpu", "CUDA / Metal", TEAL),
        ("envelope", "JSON + codes", PAPER),
        ("handles", "rev1 · path1", COPPER),
    ]):
        y = 202 + i * 26
        body += text(896, y, k, 13, MUTED, mono=True)
        body += text(1154, y, v, 13, col, weight=700, mono=True, text_anchor="end")
    body += text(896, 308, "Pinned foundation · 5 crates", 12, TEAL, weight=700, mono=True)

    body += cli_bar("rusteda -w ./ws --format json import --base-rev rev0 --lib sky130.lib --rtl top.v", "core · mmap")
    return svg(WIDTH, HEIGHT, body, "RustEDA Common: shared EDA foundation",
               "Standard EDA formats parse into generational arena IRs, memory-mapped workspace revisions and contiguous SoA/CSR compute views.")


def banner_studio(frame: int) -> str:
    """RustEDA Studio: Revisioned workspace -> interactive cross-probe -> shared CLI/GUI selection."""
    t = frame / FRAMES
    stage = min(3, int(t * 4))
    active_card = 0 if stage == 0 else (1 if stage in (1, 2) else 2)
    cards = [
        (28, 294, "01", "WORKSPACE HIERARCHY"),
        (388, 424, "02", "PATH & CONE CROSS-PROBE"),
        (878, 294, "03", "SHARED SELECTION"),
    ]
    body = base_canvas("rusteda-studio", "RustEDA Studio", "WORKSPACE  →  CROSS-PROBE  →  SHARED SELECTION", cards, active_card)

    tree = [
        ("ibex_core", PAPER, 0),
        ("├─ u_if_stage", MUTED, 1),
        ("├─ u_id_stage", COPPER if stage >= 1 else MUTED, 1),
        ("│  └─ u_alu", TEAL if stage >= 1 else MUTED, 2),
        ("└─ u_load_store", MUTED, 1),
    ]
    for i, (label, col, _indent) in enumerate(tree):
        body += text(44, 166 + i * 24, label, 13.5, col, weight=700 if col in (PAPER, TEAL, COPPER) else 400, mono=True)
    body += text(44, 308, "mmap read-only · rev3 live", 12, TEAL, weight=700, mono=True)
    body += stage_arrows(t, [(330, 380, COPPER, 0.05), (820, 870, TEAL, 0.30)])

    # Split workbench pane
    body += f'<rect x="410" y="148" width="380" height="136" rx="9" fill="{PANEL_WELL}" stroke="{TEAL if stage >= 1 else BORDER}" stroke-width="1.8"/>'
    body += wire("M588 148 V284", BORDER, 1.5)
    # Left pane: highlighted critical path cone
    body += text(424, 168, "CONE · path1", 11, MUTED, weight=700, mono=True)
    body += wire("M436 244 L478 202 L524 224 L564 190", TEAL if stage >= 1 else BORDER, 3.0)
    for nx, ny, col in [(436, 244, COPPER), (478, 202, PAPER), (524, 224, PAPER), (564, 190, TEAL)]:
        body += f'<circle cx="{nx}" cy="{ny}" r="7" fill="{INK}" stroke="{col}" stroke-width="2.4"/>'
    if stage >= 1:
        segs = [((436, 244), (478, 202)), ((478, 202), (524, 224)), ((524, 224), (564, 190))]
        p3 = (((t - 0.25) * 3.0) % 1.0) * 3.0
        si = min(2, int(p3))
        body += pulse(segs[si][0], segs[si][1], p3 - si, TEAL)
    # Right pane: cross-probed RTL source line
    body += text(602, 168, "ibex_alu.sv:142", 11, COPPER, weight=700, mono=True)
    if stage >= 2:
        body += f'<rect x="598" y="198" width="182" height="22" rx="4" fill="{TEAL_SOFT}" stroke="{TEAL}" stroke-width="1"/>'
    for i, (ln, col) in enumerate([
        ("141  adder_a = op_a;", MUTED),
        ("142  res_o = a + b;", TEAL if stage >= 2 else PAPER),
        ("143  cmp_o = res[31];", MUTED),
    ]):
        body += text(604, 190 + i * 24, ln, 12, col, weight=700 if i == 1 and stage >= 2 else 400, mono=True)

    body += status_pill(600, 309, [
        "LOAD MMAP REVISION",
        "TRACE CRITICAL CONE",
        "CROSS-PROBE RTL LINE",
        "SYNC SELECTION HANDLE",
    ][stage], COPPER if stage == 0 else TEAL)

    body += text(896, 168, "sel1", 24, TEAL, weight=700, mono=True)
    body += text(1154, 167, "@ rev3", 14, COPPER, weight=700, mono=True, text_anchor="end")
    for i, (k, v, col) in enumerate([
        ("focus", "path1 (u_alu)", PAPER),
        ("rtl", "ibex_alu:142", TEAL),
        ("mode", "GUI + --print", PAPER),
        ("contract", "CLI ↔ Studio", COPPER),
    ]):
        y = 202 + i * 26
        body += text(896, y, k, 13, MUTED, mono=True)
        body += text(1154, y, v, 13, col, weight=700, mono=True, text_anchor="end")
    body += text(896, 308, "Zero-daemon · shared rev", 12, TEAL, weight=700, mono=True)

    body += cli_bar("./rusteda studio --workspace ./ws --select path1", "inspect → act")
    return svg(WIDTH, HEIGHT, body, "RustEDA Studio: interactive layout and timing workbench",
               "Engineers and agents cross-probe hierarchy, timing cones and RTL through shared revision-bound selections.")


def banner_rustlayout(frame: int) -> str:
    """RustLayout: GDSII/OASIS/.rlay -> Hilbert BVH & GPU HLOD mask cache -> Interactive Viewer & XOR Diff."""
    t = frame / FRAMES
    stage = min(3, int(t * 4))
    active_card = 0 if stage == 0 else (1 if stage in (1, 2) else 2)
    cards = [
        (28, 294, "01", "MULTI-FORMAT INGEST"),
        (388, 424, "02", "HILBERT BVH & GPU HLOD"),
        (878, 294, "03", "WORKBENCH & XOR DIFF"),
    ]
    body = base_canvas(
        "rustlayout",
        "RustLayout",
        "GDSII · OASIS · RLAY  →  GPU HLOD  →  VIEW & XOR DIFF",
        cards,
        active_card,
    )

    for i, (name, label) in enumerate([
        ("chip.gds / .gds.gz", "parallel pread & unexpanded AREF"),
        ("chip.oas (SEMI P39)", "parallel CBLOCK inflate"),
        ("chip.rlay + .lyp", "zero-copy mmap & 32x32 stipples"),
    ]):
        y = 166 + 46 * i
        color = COPPER if (i == stage or stage >= 1) else MUTED
        body += wire(f"M46 {y - 10} H60 L67 {y - 3} V{y + 12} H46 Z", color, 2.0)
        body += text(82, y, name, 14, PAPER, weight=700, mono=True)
        body += text(82, y + 18, label, 11.5, MUTED)
    body += text(46, 308, "100% pure Rust · zero C/C++ FFI", 12, TEAL, weight=700, mono=True)
    body += stage_arrows(t, [(330, 380, COPPER, 0.05), (820, 870, TEAL, 0.30)])

    # Center card: live GPU multi-layer layout viewport with SRAM banks, metal tracks & optical zoom box
    body += f'<rect x="410" y="148" width="380" height="136" rx="9" fill="{PANEL_WELL}" stroke="{TEAL if stage >= 1 else BORDER}" stroke-width="1.6"/>'
    # Subtle coordinate grid
    for gx in range(446, 780, 38):
        body += wire(f"M{gx} 152 V280", "#142333", 1.0)
    for gy in (180, 214, 248):
        body += wire(f"M414 {gy} H786", "#142333", 1.0)

    # SRAM banks (left & right) + central wordline spine
    for bx in (424, 650):
        body += f'<rect x="{bx}" y="160" width="124" height="110" rx="4" fill="#132535" stroke="{BORDER}" stroke-width="1.4"/>'
        for row in range(4):
            ry = 168 + row * 24
            body += f'<rect x="{bx + 8}" y="{ry}" width="48" height="16" rx="2" fill="{COPPER_SOFT}" stroke="{COPPER}" stroke-width="1.2"/>'
            body += f'<rect x="{bx + 64}" y="{ry}" width="52" height="16" rx="2" fill="{TEAL_SOFT}" stroke="{TEAL}" stroke-width="1.2"/>'

    # Central wordline/routing spine
    body += f'<rect x="558" y="160" width="82" height="110" rx="4" fill="#101D2A" stroke="#2D465E" stroke-width="1.2"/>'
    for my in (176, 198, 220, 242, 260):
        body += wire(f"M548 {my} H650", COPPER if (my // 22) % 2 == 0 else TEAL, 2.0)
    for mx in (574, 598, 622):
        body += wire(f"M{mx} 166 V264", PAPER if stage >= 2 else MUTED, 1.5)

    # Animated zoom-box / pinch-zoom inspection window gliding across die
    phase = 0.5 - 0.5 * math.cos(t * math.tau)
    zx = 468 + 124 * phase
    zy = 172 + 24 * math.sin(t * math.tau)
    zw, zh = 122, 74
    body += f'<rect x="{zx:.1f}" y="{zy:.1f}" width="{zw}" height="{zh}" rx="4" fill="{TEAL}" opacity="0.10"/>'
    body += f'<rect x="{zx:.1f}" y="{zy:.1f}" width="{zw}" height="{zh}" rx="4" fill="none" stroke="{COPPER if stage == 1 else TEAL}" stroke-width="2.0"/>'
    # Snap reticle corners
    body += f'<circle cx="{zx + zw / 2:.1f}" cy="{zy + zh / 2:.1f}" r="4.0" fill="{COPPER}"/>'
    if stage >= 1:
        body += pulse((548, 198), (650, 198), ((t - 0.15) * 3.0) % 1.0, TEAL)
        body += pulse((548, 242), (650, 242), ((t - 0.45) * 3.0) % 1.0, COPPER)

    body += status_pill(600, 309, [
        "PARSE & HILBERT SORT",
        "TRAVERSE 4-WIDE BVH",
        "COMPOSITE MASK CACHE",
        "GPU VISUAL XOR DIFF",
    ][stage], COPPER if stage == 0 else TEAL)

    # Right card: interactive workbench capabilities
    body += text(896, 168, "wgpu", 24, TEAL, weight=700, mono=True)
    body += text(1154, 167, "Signal Forge", 13.5, COPPER, weight=700, mono=True, text_anchor="end")
    for i, (k, v, col) in enumerate([
        ("backends", "Metal / Vulkan / DX12", PAPER),
        ("precision", "16-bit split i64 DBU", PAPER),
        ("input", "Pinch-zoom & KLayout", TEAL),
        ("xor diff", "1-DBU live GPU diff", COPPER),
    ]):
        y = 202 + i * 26
        body += text(896, y, k, 13, MUTED, mono=True)
        body += text(1154, y, v, 12.5, col, weight=700, mono=True, text_anchor="end")
    body += text(896, 308, "Bounded VRAM · 0% idle GPU", 12, TEAL, weight=700, mono=True)

    body += cli_bar("rustlayout view chip.oas --lyp sky130A.lyp --diff ref.oas", "gds · oas → gpu")
    return svg(
        WIDTH,
        HEIGHT,
        body,
        "RustLayout: GPU-accelerated IC layout viewer and toolkit",
        "GDSII, gzipped GDSII, SEMI P39 OASIS and zero-copy RLAY caches feed Hilbert 4-wide BVH spatial indexes and a wgpu GPU renderer with real-time XOR diff.",
    )


def banner_rustrcx(frame: int) -> str:
    """RustRCX: GDSII/OASIS + PDK stack -> 2.5D/3D Field & 2D FVM -> SPICE, SPEF & RustLayout Overlay."""
    t = frame / FRAMES
    stage = min(3, int(t * 4))
    active_card = 0 if stage == 0 else (1 if stage in (1, 2) else 2)
    cards = [
        (28, 294, "01", "LAYOUT & PDK STACK"),
        (388, 424, "02", "2.5D / 3D FIELD & FVM"),
        (878, 294, "03", "VERIFIED PARASITICS"),
    ]
    body = base_canvas(
        "rustrcx",
        "RustRCX",
        "GDSII · PDK STACK  →  2.5D / 3D + FVM  →  SPICE · SPEF",
        cards,
        active_card,
    )

    for i, (name, label) in enumerate([
        ("chip.gds / .oas / .rlay", "exact i64 DBU & devices"),
        ("SKY130 · SG13G2 · GF180", "min · nom · max corners"),
        ("Magic .tech / OpenRCX", "multi-layer dielectric stack"),
    ]):
        y = 166 + 46 * i
        color = COPPER if (i == stage or stage >= 1) else MUTED
        body += wire(f"M46 {y - 10} H60 L67 {y - 3} V{y + 12} H46 Z", color, 2.0)
        body += text(82, y, name, 13.5, PAPER, weight=700, mono=True)
        body += text(82, y + 18, label, 11.5, MUTED)
    body += text(46, 308, "Zero external Tcl/KLayout deps", 11.5, TEAL, weight=700, mono=True)
    body += stage_arrows(t, [(330, 380, COPPER, 0.05), (820, 870, TEAL, 0.30)])

    # Center card: layered dielectric cross-section with M1/M2/M3 conductors, vias & animated E-field lines
    body += f'<rect x="410" y="148" width="380" height="136" rx="9" fill="{PANEL_WELL}" stroke="{TEAL if stage >= 1 else BORDER}" stroke-width="1.6"/>'
    # Dielectric strata bands
    body += f'<rect x="412" y="264" width="376" height="18" rx="3" fill="#122130"/>'
    body += text(420, 277, "SUBSTRATE (z = 0 · pwell / nwell)", 9.5, MUTED, weight=700, mono=True)
    for dy, dlabel in [(176, "SiO2 · M3"), (208, "SiO2 · M2"), (240, "PMD · M1")]:
        body += wire(f"M414 {dy} H786", "#182A3B", 1.0)
        body += text(780, dy - 3, dlabel, 9.0, DIM, mono=True, text_anchor="end")

    # Metal conductors across M1, M2, M3 (leaving right margin clear for dielectric labels)
    m1_bars = [(426, 236, 92, 14), (544, 236, 92, 14), (658, 236, 56, 14)]
    m2_bars = [(448, 200, 122, 16), (602, 200, 108, 16)]
    m3_bars = [(498, 164, 164, 16)]
    for x, y, w, h in m1_bars:
        body += f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="3" fill="{COPPER_SOFT}" stroke="{COPPER}" stroke-width="1.6"/>'
    for x, y, w, h in m2_bars:
        body += f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="3" fill="{TEAL_SOFT}" stroke="{TEAL}" stroke-width="1.6"/>'
    for x, y, w, h in m3_bars:
        body += f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="3" fill="#1C2E40" stroke="{PAPER}" stroke-width="1.6"/>'

    # Via plugs connecting M1 -> M2 -> M3
    for vx, vy, vh in [(472, 216, 20), (674, 216, 20), (534, 180, 20)]:
        body += f'<rect x="{vx}" y="{vy}" width="10" height="{vh}" fill="{PAPER}" opacity="0.85"/>'

    # Animated electrostatic coupling lines (overlap, sidewall, fringe) + 2D FVM sweep
    field_col = TEAL if stage >= 2 else COPPER
    # Vertical overlap field lines (M3 <-> M2, M2 <-> M1, M1 <-> Sub)
    for fx in (566, 622, 646):
        body += f'<path d="M{fx} 180 V200" fill="none" stroke="{field_col}" stroke-width="1.5" stroke-dasharray="3 3"/>'
    for fx in (458, 504, 616):
        body += f'<path d="M{fx} 216 V236" fill="none" stroke="{field_col}" stroke-width="1.5" stroke-dasharray="3 3"/>'
    for fx in (446, 578, 686):
        body += f'<path d="M{fx} 250 V264" fill="none" stroke="{COPPER}" stroke-width="1.4" stroke-dasharray="3 3"/>'
    # Lateral sidewall coupling between M2 wires & M1 wires
    body += f'<path d="M570 208 H602" fill="none" stroke="{TEAL}" stroke-width="2.0" stroke-dasharray="4 3"/>'
    body += f'<path d="M518 243 H544" fill="none" stroke="{COPPER}" stroke-width="2.0" stroke-dasharray="4 3"/>'

    if stage >= 1:
        p = ((t - 0.1) * 3.5) % 1.0
        body += pulse((570, 208), (602, 208), p, TEAL)
        body += pulse((518, 243), (544, 243), (p + 0.5) % 1.0, COPPER)
        body += pulse((622, 180), (622, 200), (p + 0.25) % 1.0, PAPER)
        body += pulse((578, 250), (578, 264), (p + 0.75) % 1.0, COPPER)

    # Animated 3D grid scan bar sweeping across the dielectric stack
    scan_x = 420 + 294 * (0.5 - 0.5 * math.cos(t * math.tau))
    body += f'<line x1="{scan_x:.1f}" y1="152" x2="{scan_x:.1f}" y2="262" stroke="{TEAL}" stroke-width="1.5" opacity="0.45"/>'

    body += status_pill(600, 309, [
        "BOOLEAN & DEVICES",
        "2.5D SHIELDED CAP",
        "3D FD/BEM & 2D FVM",
        "TICER & Y(JW) CHECK",
    ][stage], COPPER if stage == 0 else TEAL)

    # Right card: verified parasitic outputs & integrations
    body += text(896, 168, "SPICE · SPEF", 20, TEAL, weight=700, mono=True)
    body += text(1154, 167, "overlay.v1", 12.5, COPPER, weight=700, mono=True, text_anchor="end")
    for i, (k, v, col) in enumerate([
        ("2.5D + FVM", "shielded C & L-bend R", PAPER),
        ("3D native", "FD Laplace & BEM", TEAL),
        ("reduction", "TICER + Y(jw) ≤ 1%", PAPER),
        ("shared by", "RustROAD · RustLayout", COPPER),
    ]):
        y = 202 + i * 26
        body += text(896, y, k, 12.5, MUTED, mono=True)
        body += text(1154, y, v, 12.0, col, weight=700, mono=True, text_anchor="end")
    body += text(896, 308, "Pure Rust · #![deny(unsafe)]", 11.5, TEAL, weight=700, mono=True)

    body += cli_bar("rustrcx extract-gds chip.gds --pdk ihp-sg13g2 --engine hybrid --mode rcc --reduce ticer", "2.5d · 3d → rc")
    return svg(
        WIDTH,
        HEIGHT,
        body,
        "RustRCX: pure-Rust 2.5D and 3D parasitic extraction engine",
        "GDSII layouts and multi-corner PDK stacks feed polygon booleans, device recognition, 2.5D shielded capacitance, 3D FD/BEM field solvers, 2D FVM sheet resistance, and TICER reduction to emit SPICE, IEEE 1481 SPEF, and RustLayout overlays.",
    )


def banner_rustsram(frame: int) -> str:
    """RustSRAM: Memory Spec & PDK -> Bitcell Array & Drawn Periphery -> Verified Views & .lib."""
    t = frame / FRAMES
    stage = min(3, int(t * 4))
    active_card = 0 if stage == 0 else (1 if stage in (1, 2) else 2)
    cards = [
        (28, 294, "01", "SPEC & PDK KIT"),
        (388, 424, "02", "ARRAY & DRAWN PERIPHERY"),
        (878, 294, "03", "VERIFIED VIEWS"),
    ]
    body = base_canvas(
        "rustsram",
        "RustSRAM",
        "SPEC · PDK KIT  →  ARRAY · DRAWN SA  →  GDS · LEF · LIB",
        cards,
        active_card,
    )

    for i, (name, label) in enumerate([
        ("spec.toml", "1rw · 2rw · 1r1w · NrMw"),
        ("IHP SG13G2 v0.3.0", "43 SHA-256 pinned files"),
        ("6T/8T kit + drawn cells", "rs_pm · rs_rm · rs_sa · rs_rep"),
    ]):
        y = 166 + 46 * i
        color = COPPER if (i == stage or stage >= 1) else MUTED
        body += wire(f"M46 {y - 10} H60 L67 {y - 3} V{y + 12} H46 Z", color, 2.0)
        body += text(82, y, name, 13.5, PAPER, weight=700, mono=True)
        body += text(82, y + 18, label, 11.5, MUTED)
    body += text(46, 308, "No daemon · deterministic GDS", 11.5, TEAL, weight=700, mono=True)
    body += stage_arrows(t, [(330, 380, COPPER, 0.05), (820, 870, TEAL, 0.30)])

    # Center card: SRAM array (row decoder + 4x6 bitcell grid + replica col) over drawn periphery band
    body += f'<rect x="410" y="148" width="380" height="136" rx="9" fill="{PANEL_WELL}" stroke="{TEAL if stage >= 1 else BORDER}" stroke-width="1.6"/>'
    # Row decoder block on left
    body += f'<rect x="422" y="158" width="44" height="72" rx="4" fill="{COPPER_SOFT}" stroke="{COPPER}" stroke-width="1.5"/>'
    body += text(444, 189, "ROW", 9.5, PAPER, weight=700, mono=True, text_anchor="middle")
    body += text(444, 203, "DEC", 9.5, COPPER, weight=700, mono=True, text_anchor="middle")

    active_row = int((t * 4) % 4)
    # 4 wordlines x 6 bitcell columns + 1 replica column
    for r in range(4):
        wy = 167 + r * 17
        wl_col = COPPER if (stage >= 1 and r == active_row) else "#2B4358"
        body += wire(f"M466 {wy} H774", wl_col, 2.0 if r == active_row else 1.2)
    for c in range(6):
        cx = 486 + c * 40
        is_sel = (c % 2 == (active_row % 2))
        bl_col = TEAL if (stage >= 1 and is_sel) else "#24394B"
        body += wire(f"M{cx} 158 V244", bl_col, 1.8 if is_sel else 1.1)
        body += wire(f"M{cx + 12} 158 V244", bl_col, 1.3 if is_sel else 1.0)
        for r in range(4):
            wy = 167 + r * 17
            cell_fill = "#18363A" if (r == active_row and is_sel and stage >= 1) else "#122130"
            cell_stroke = TEAL if (r == active_row and is_sel and stage >= 1) else "#273D52"
            body += f'<rect x="{cx - 4}" y="{wy - 5}" width="20" height="10" rx="2" fill="{cell_fill}" stroke="{cell_stroke}" stroke-width="1.1"/>'

    # Replica timing column on right
    body += f'<rect x="738" y="158" width="38" height="72" rx="4" fill="{TEAL_SOFT}" stroke="{TEAL}" stroke-width="1.5"/>'
    body += text(757, 189, "REP", 9.5, TEAL, weight=700, mono=True, text_anchor="middle")
    body += text(757, 203, "RBL", 9.5, PAPER, weight=700, mono=True, text_anchor="middle")

    # Drawn periphery band below bitcell array: Precharge / Mux / Sense Amp / Control
    body += f'<rect x="422" y="242" width="166" height="32" rx="5" fill="#132435" stroke="{COPPER if stage >= 1 else BORDER}" stroke-width="1.4"/>'
    body += text(505, 262, "PCH · COL MUX · WR", 10.5, PAPER, weight=700, mono=True, text_anchor="middle")
    body += f'<rect x="598" y="242" width="178" height="32" rx="5" fill="{TEAL_SOFT if stage >= 2 else "#132435"}" stroke="{TEAL if stage >= 2 else BORDER}" stroke-width="1.5"/>'
    body += text(687, 262, "DRAWN SENSE AMP · SAE", 10.5, TEAL if stage >= 2 else PAPER, weight=700, mono=True, text_anchor="middle")

    if stage >= 1:
        p = ((t - 0.1) * 4.0) % 1.0
        wy = 167 + active_row * 17
        body += pulse((466, wy), (738, wy), p, COPPER)
        body += pulse((757, 167), (757, 242), (p + 0.3) % 1.0, TEAL)
        body += pulse((526, wy), (526, 242), (p + 0.5) % 1.0, TEAL)
        body += pulse((646, wy), (646, 242), (p + 0.5) % 1.0, PAPER)

    body += status_pill(600, 309, [
        "TILE & PLACE",
        "ROUTE & POLY FILL",
        "DRC / LVS + CONTROLS",
        "5-CORNER SPICE + .LIB",
    ][stage], COPPER if stage == 0 else TEAL)

    # Right card: verified views & release bundle
    body += text(896, 168, "GDS · LEF · LIB", 18.5, TEAL, weight=700, mono=True)
    body += text(1154, 167, "rusteda.v1", 12.5, COPPER, weight=700, mono=True, text_anchor="end")
    for i, (k, v, col) in enumerate([
        ("products", "1rw · 2rw · 1r1w · RF", PAPER),
        ("periphery", "Drawn SA & replica BL", TEAL),
        ("views", "GDS · LEF · CDL · .v/.lib", PAPER),
        ("gates", "DRC · LVS · 5-corner MC", COPPER),
    ]):
        y = 202 + i * 26
        body += text(896, y, k, 12.5, MUTED, mono=True)
        body += text(1154, y, v, 12.0, col, weight=700, mono=True, text_anchor="end")
    body += text(896, 308, "Pure Rust · #![deny(unsafe)]", 11.5, TEAL, weight=700, mono=True)

    body += cli_bar("rustsram compile -w ws --base-rev rev0 --spec sram_1024x32.toml && rustsram verify", "spec → gds · lib")
    return svg(
        WIDTH,
        HEIGHT,
        body,
        "RustSRAM: clean-room memory compiler for open PDKs",
        "TOML memory specifications and pinned PDK descriptions drive bitcell array tiling, drawn sense-amplifier periphery placement, track routing, DRC/LVS with defect controls, and 5-corner post-layout SPICE characterization into GDS, LEF, Verilog, and Liberty.",
    )


def banner_rustdrc(frame: int) -> str:
    """RustDRC: GDSII/OASIS + PDK Deck -> Hierarchical & Tiled Boolean/Antenna Engine -> RDB & Overlays."""
    t = frame / FRAMES
    stage = min(3, int(t * 4))
    active_card = 0 if stage == 0 else (1 if stage in (1, 2) else 2)
    cards = [
        (28, 294, "01", "GDSII / OASIS & DECK"),
        (388, 424, "02", "HIERARCHICAL + TILED DRC"),
        (878, 294, "03", "VERIFIED SIGNOFF"),
    ]
    body = base_canvas(
        "rustdrc",
        "RustDRC",
        "GDS / OASIS · PDK DECK  →  TILED BOOLEANS · ANTENNA  →  JSON · LYRDB",
        cards,
        active_card,
    )
    for i, (name, label) in enumerate([
        ("chip.gds / .oas", "Exact i64 DBU geometry"),
        ("rustdrc.deck.v1", "IHP · SKY130A · GF180MCU"),
        ("5 Check Suites", "main · antenna · density · LU"),
    ]):
        y = 166 + 46 * i
        color = COPPER if (i == stage or stage >= 1) else MUTED
        body += wire(f"M46 {y - 10} H60 L67 {y - 3} V{y + 12} H46 Z", color, 2.0)
        body += text(82, y, name, 13.5, PAPER, weight=700, mono=True)
        body += text(82, y + 18, label, 11.5, MUTED)
    body += text(46, 308, "Zero C++ · bit-exact 1T–8T", 11.5, TEAL, weight=700, mono=True)
    body += stage_arrows(t, [(330, 380, COPPER, 0.05), (820, 870, TEAL, 0.30)])

    # Center card: Hilbert halo-tile grid + spacing/enclosure & process-order antenna layers
    body += f'<rect x="410" y="148" width="380" height="136" rx="9" fill="{PANEL_WELL}" stroke="{TEAL if stage >= 1 else BORDER}" stroke-width="1.6"/>'
    active_tile = int((t * 8) % 8)
    for idx in range(8):
        col = idx % 4
        row = idx // 4
        tx = 424 + col * 88
        ty = 158 + row * 58
        lit = stage >= 1 and idx <= active_tile
        fill = "#153036" if (idx == active_tile and stage >= 1) else ("#112232" if lit else "#0D1824")
        stroke = TEAL if (idx == active_tile and stage >= 1) else (COPPER if lit else "#24394B")
        body += f'<rect x="{tx}" y="{ty}" width="78" height="48" rx="5" fill="{fill}" stroke="{stroke}" stroke-width="1.4"/>'
        body += f'<rect x="{tx + 10}" y="{ty + 10}" width="22" height="10" rx="2" fill="{COPPER}" opacity="0.75"/>'
        body += f'<rect x="{tx + 44}" y="{ty + 10}" width="24" height="10" rx="2" fill="{TEAL}" opacity="0.75"/>'
        body += f'<rect x="{tx + 14}" y="{ty + 28}" width="50" height="10" rx="2" fill="{PAPER}" opacity="0.55"/>'
    if stage >= 1:
        p = (t * 3.0) % 1.0
        body += pulse((424, 182), (776, 182), p, COPPER)
        body += pulse((424, 240), (776, 240), (p + 0.45) % 1.0, TEAL)
    body += status_pill(600, 309, [
        "HIERARCHICAL MASTER CACHE",
        "HILBERT HALO-TILE SCANLINE",
        "PROCESS-ORDER ANTENNA",
        "0 FALSE NEGATIVES",
    ][stage], COPPER if stage == 0 else TEAL)

    body += text(896, 168, "0 MISSED DRC", 18.5, TEAL, weight=700, mono=True)
    body += text(1154, 167, "rusteda.v1", 12.5, COPPER, weight=700, mono=True, text_anchor="end")
    for i, (k, v, col) in enumerate([
        ("mutants", "108 / 108 caught (3 PDK)", TEAL),
        ("referees", "0 FN vs KLayout & Magic", PAPER),
        ("outputs", "JSON · .lyrdb · overlay", PAPER),
        ("scale", "503k shapes · 0.40 s", COPPER),
    ]):
        y = 202 + i * 26
        body += text(896, y, k, 12.5, MUTED, mono=True)
        body += text(1154, y, v, 12.0, col, weight=700, mono=True, text_anchor="end")
    body += text(896, 308, "Exact DBU · rational antenna", 11.5, TEAL, weight=700, mono=True)
    body += cli_bar("rustdrc check --gds chip.gds --pdk ihp-sg13g2 --suite all --out-rdb drc.lyrdb --json", "gds → drc · lyrdb")
    return svg(
        WIDTH,
        HEIGHT,
        body,
        "RustDRC: hierarchical pure-Rust DRC and process-order antenna engine",
        "GDSII and OASIS layouts with strict PDK rule decks feed hierarchical master caching, Hilbert halo-tiled scanline booleans, and process-order antenna checking to emit deterministic JSON, KLayout RDB, and RustLayout overlays.",
    )


def banner_rustlvs(frame: int) -> str:
    """RustLVS: GDS/CDL + Powered Verilog -> Reduction & Hierarchical Isomorphism -> LVS + ERC."""
    t = frame / FRAMES
    stage = min(3, int(t * 4))
    active_card = 0 if stage == 0 else (1 if stage in (1, 2) else 2)
    cards = [
        (28, 294, "01", "LAYOUT & SCHEMATIC"),
        (388, 424, "02", "REDUCE & GRAPH MATCH"),
        (878, 294, "03", "LVS & ERC VERDICT"),
    ]
    body = base_canvas(
        "rustlvs",
        "RustLVS",
        "GDS / CDL · VERILOG  →  FINGER REDUCE · WL MATCH  →  LVS · ERC · OVERLAY",
        cards,
        active_card,
    )
    for i, (name, label) in enumerate([
        ("chip.gds / ext.cdl", "In-process RustRCX extract"),
        ("powered.v + cells.cdl", "Transistor-level schematic"),
        ("rustlvs.setup.v1", "IHP · SKY130A · GF180MCU"),
    ]):
        y = 166 + 46 * i
        color = COPPER if (i == stage or stage >= 1) else MUTED
        body += wire(f"M46 {y - 10} H60 L67 {y - 3} V{y + 12} H46 Z", color, 2.0)
        body += text(82, y, name, 13.5, PAPER, weight=700, mono=True)
        body += text(82, y + 18, label, 11.5, MUTED)
    body += text(46, 308, "Pure Rust · bit-exact 1T–4T", 11.5, TEAL, weight=700, mono=True)
    body += stage_arrows(t, [(330, 380, COPPER, 0.05), (820, 870, TEAL, 0.30)])

    # Center card: Bipartite layout vs schematic net/device graph matching
    body += f'<rect x="410" y="148" width="380" height="136" rx="9" fill="{PANEL_WELL}" stroke="{TEAL if stage >= 1 else BORDER}" stroke-width="1.6"/>'
    body += text(480, 168, "LAYOUT GRAPH", 10.5, COPPER, weight=700, mono=True, text_anchor="middle")
    body += text(720, 168, "SCHEMATIC GRAPH", 10.5, TEAL, weight=700, mono=True, text_anchor="middle")
    rows = [("M1..M4", "M_eff (W=4u)"), ("N_CLK", "clk_net"), ("N_Q", "q_out"), ("VDD/VSS", "Supply ERC")]
    for idx, (ltxt, rtxt) in enumerate(rows):
        ry = 186 + idx * 24
        matched = stage >= 1 and (idx < int((t * 6) % 5) or stage >= 2)
        body += f'<rect x="424" y="{ry - 10}" width="112" height="18" rx="4" fill="{COPPER_SOFT}" stroke="{COPPER}" stroke-width="1.2"/>'
        body += text(480, ry + 3, ltxt, 10.0, PAPER, weight=600, mono=True, text_anchor="middle")
        body += f'<rect x="664" y="{ry - 10}" width="112" height="18" rx="4" fill="{TEAL_SOFT}" stroke="{TEAL}" stroke-width="1.2"/>'
        body += text(720, ry + 3, rtxt, 10.0, PAPER, weight=600, mono=True, text_anchor="middle")
        body += wire(f"M538 {ry - 1} H662", TEAL if matched else "#294156", 1.8 if matched else 1.2)
        if matched:
            body += f'<circle cx="600" cy="{ry - 1}" r="4.5" fill="{TEAL}"/>'
    if stage >= 1:
        p = (t * 3.5) % 1.0
        body += pulse((538, 185), (662, 185), p, TEAL)
        body += pulse((538, 233), (662, 233), (p + 0.5) % 1.0, COPPER)
    body += status_pill(600, 309, [
        "MOS FINGER & R/C REDUCE",
        "HIERARCHICAL BIJECTION",
        "PROPERTY & ERC CHECKS",
        "EXACT WITNESS + DBU XY",
    ][stage], COPPER if stage == 0 else TEAL)

    body += text(896, 168, "8.6–10.7× KL LVS", 16.5, TEAL, weight=700, mono=True)
    body += text(1154, 167, "rusteda.v1", 12.5, COPPER, weight=700, mono=True, text_anchor="end")
    for i, (k, v, col) in enumerate([
        ("parity", "30 / 30 vs Netgen 1.5", TEAL),
        ("mutants", "60 / 60 caught (0 FP)", PAPER),
        ("full-chip", "2.55–6.38 s (0% GPU)", COPPER),
        ("checks", "LVS · ERC · overlay XY", PAPER),
    ]):
        y = 202 + i * 26
        body += text(896, y, k, 12.5, MUTED, mono=True)
        body += text(1154, y, v, 12.0, col, weight=700, mono=True, text_anchor="end")
    body += text(896, 308, "Zero Netgen/Magic required", 11.5, TEAL, weight=700, mono=True)
    body += cli_bar("rustlvs compare --layout chip.gds --schematic powered.v --pdk ihp-sg13g2 --erc --json", "gds + v → lvs · erc")
    return svg(
        WIDTH,
        HEIGHT,
        body,
        "RustLVS: clean-room hierarchical device-level LVS and ERC verifier",
        "Extracted layouts and powered Verilog schematics undergo parallel finger reduction, hierarchical graph isomorphism, property comparison, and electrical rule checks to emit deterministic JSON reports and RustLayout overlays.",
    )


def banner_rustsim(frame: int) -> str:
    """RustSim: Routed Netlist + Liberty + SDF -> 4-State Event Engine -> Timing Checks & VCD."""
    t = frame / FRAMES
    stage = min(3, int(t * 4))
    active_card = 0 if stage == 0 else (1 if stage in (1, 2) else 2)
    cards = [
        (28, 294, "01", "NETLIST · LIB · SDF"),
        (388, 424, "02", "4-STATE SDF ENGINE"),
        (878, 294, "03", "CHECKS & VCD TRACE"),
    ]
    body = base_canvas(
        "rustsim",
        "RustSim",
        "VERILOG · LIBERTY · IEEE 1497 SDF  →  4-STATE EVENT SIM  →  VCD · POWER",
        cards,
        active_card,
    )
    for i, (name, label) in enumerate([
        ("routed.v + tb.v", "4-state (0 / 1 / X / Z) logic"),
        ("cells.lib / UDPs", "IHP · SKY130A · GF180MCU"),
        ("routed.sdf (1497)", "min · typ · max back-annot."),
    ]):
        y = 166 + 46 * i
        color = COPPER if (i == stage or stage >= 1) else MUTED
        body += wire(f"M46 {y - 10} H60 L67 {y - 3} V{y + 12} H46 Z", color, 2.0)
        body += text(82, y, name, 13.5, PAPER, weight=700, mono=True)
        body += text(82, y + 18, label, 11.5, MUTED)
    body += text(46, 308, "1 fs integer time · O(1) VCD", 11.5, TEAL, weight=700, mono=True)
    body += stage_arrows(t, [(330, 380, COPPER, 0.05), (820, 870, TEAL, 0.30)])

    # Center card: Multi-signal waveform viewer with moving simulation cursor
    body += f'<rect x="410" y="148" width="380" height="136" rx="9" fill="{PANEL_WELL}" stroke="{TEAL if stage >= 1 else BORDER}" stroke-width="1.6"/>'
    # CLK waveform
    body += text(420, 174, "clk", 10.5, COPPER, weight=700, mono=True)
    body += wire("M456 176 H478 V160 H508 V176 H538 V160 H568 V176 H598 V160 H628 V176 H658 V160 H688 V176 H718 V160 H748 V176 H778", COPPER, 2.0)
    # Data bus
    body += text(420, 210, "bus", 10.5, PAPER, weight=700, mono=True)
    body += wire("M456 206 H488 L496 196 H574 L582 206 L590 196 H684 L692 206 H778", PAPER, 1.8)
    body += wire("M456 206 H488 L496 216 H574 L582 206 L590 216 H684 L692 206 H778", PAPER, 1.8)
    body += text(536, 210, "0x9C", 10.0, TEAL, weight=700, mono=True, text_anchor="middle")
    body += text(637, 210, "0xA4", 10.0, PAPER, weight=700, mono=True, text_anchor="middle")
    # SDF delayed output
    body += text(420, 248, "q_o", 10.5, TEAL, weight=700, mono=True)
    body += wire("M456 252 H516 L524 234 H612 L620 252 H708 L716 234 H778", TEAL, 2.2)
    # Animated time cursor
    cx = 458 + (t * 316)
    body += wire(f"M{cx:.1f} 154 V276", COPPER if stage == 0 else TEAL, 1.6)
    body += f'<circle cx="{cx:.1f}" cy="234" r="4" fill="{TEAL}"/>'
    body += text(600, 274, "SETUP · HOLD · RECOVERY · WIDTH · PERIOD", 9.5, MUTED, weight=600, mono=True, text_anchor="middle")
    body += status_pill(600, 309, [
        "ELABORATE & BIND SDF",
        "INERTIAL + TRANSPORT SIM",
        "TIMING CHECK MONITORS",
        "STREAM VCD → RUSTSTA",
    ][stage], COPPER if stage == 0 else TEAL)

    body += text(896, 168, "1.5–2.5× FASTER", 17.5, TEAL, weight=700, mono=True)
    body += text(1154, 167, "rusteda.v1", 12.5, COPPER, weight=700, mono=True, text_anchor="end")
    for i, (k, v, col) in enumerate([
        ("vs iverilog", "8,257 / 8,257 cycles", TEAL),
        ("sdf checks", "14 / 14 mutants caught", PAPER),
        ("speedup", "2.32× IHP · 2.46× SKY", COPPER),
        ("power flow", "VCD → RustSTA power", PAPER),
    ]):
        y = 202 + i * 26
        body += text(896, y, k, 12.5, MUTED, mono=True)
        body += text(1154, y, v, 12.0, col, weight=700, mono=True, text_anchor="end")
    body += text(896, 308, "Zero iverilog/vvp required", 11.5, TEAL, weight=700, mono=True)
    body += cli_bar("rustsim run --top tb --lib cells.lib --sdf routed.sdf --vcd act.vcd --json tb.v routed.v", "v + sdf → vcd")
    return svg(
        WIDTH,
        HEIGHT,
        body,
        "RustSim: pure-Rust 4-state Verilog and IEEE 1497 SDF gate-level simulator",
        "Gate-level Verilog netlists, Liberty libraries, and IEEE 1497 SDF timing files drive a 4-state event simulator with setup/hold timing monitors and streaming VCD output for RustSTA power analysis.",
    )


def banner_rustems(frame: int) -> str:
    t = frame / FRAMES
    stage = 0 if t < 0.24 else (1 if t < 0.50 else (2 if t < 0.76 else 3))
    active_card = 0 if stage == 0 else (1 if stage in (1, 2) else 2)
    cards = [
        (28, 294, "01", "GDSII · KICAD · WIRE"),
        (388, 424, "02", "3D PEEC · RWG · pFFT"),
        (878, 294, "03", ".SNP · VF · ADJOINTS"),
    ]
    body = base_canvas(
        "rustems",
        "RustEMS",
        "GDSII · KICAD PCB  →  3D PEEC / RWG-MPIE / pFFT  →  .SNP · ADJOINT",
        cards,
        active_card,
    )
    for i, (name, label) in enumerate([
        ("inductor.gds (IHP SG13G2)", "5 nm DBU spirals & baluns"),
        ("launch.kicad_pcb (RO4350B)", "4-layer GCPW + via fence"),
        ("bondwire.scene.json", "3D JEDEC arch + Palace .s2p"),
    ]):
        y = 166 + 46 * i
        color = COPPER if (i == stage or stage >= 1) else MUTED
        body += wire(f"M46 {y - 10} H60 L67 {y - 3} V{y + 12} H46 Z", color, 2.0)
        body += text(82, y, name, 13.5, PAPER, weight=700, mono=True)
        body += text(82, y + 18, label, 11.5, MUTED)
    body += text(46, 308, "Pure Rust · Zero External FEM", 11.5, TEAL, weight=700, mono=True)
    body += stage_arrows(t, [(330, 380, COPPER, 0.05), (820, 870, TEAL, 0.30)])

    # Center card: octagonal TopMetal2 spiral + propagating EM wavefronts + S-parameter trace
    body += f'<rect x="410" y="148" width="380" height="136" rx="9" fill="{PANEL_WELL}" stroke="{TEAL if stage >= 1 else BORDER}" stroke-width="1.6"/>'
    # Left half: octagonal spiral + glowing current pulses
    body += (
        f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
        f'<path d="M484 268 V248 H452 L438 234 V188 L452 174 H532 L546 188 V234 L532 248 H504 V268" stroke="{COPPER}" stroke-width="4.2"/>'
        f'<path d="M466 234 L456 224 V198 L466 188 H518 L528 198 V224 L518 234 H492 V268" stroke="{PAPER}" stroke-width="3.2" opacity="0.9"/>'
        f'</g>'
    )
    wave_r = 16 + 34 * ((t * 2.0) % 1.0)
    wave_op = max(0.08, 0.85 * (1.0 - ((t * 2.0) % 1.0)))
    body += f'<circle cx="492" cy="211" r="{wave_r:.1f}" fill="none" stroke="{TEAL}" stroke-width="1.8" opacity="{wave_op:.2f}"/>'
    body += f'<circle cx="484" cy="268" r="4" fill="{COPPER}"/>'
    body += f'<circle cx="504" cy="268" r="4" fill="{TEAL}"/>'
    body += text(492, 165, "TOPMETAL2 + SOMMERFELD", 8.8, MUTED, weight=700, mono=True, text_anchor="middle")

    # Right half: broadband S21 / S11 Smith-to-dB response curve (1-60 GHz) + adjoint marker
    body += f'<rect x="572" y="160" width="206" height="110" rx="5" fill="#0B1520" stroke="#1C3042" stroke-width="1.2"/>'
    for gy in (185, 212, 240):
        body += wire(f"M578 {gy} H772", "#162636", 1.0)
    # S21 curve (mint) and S11 notch at 28 GHz (copper)
    body += f'<path d="M582 224 C612 206 644 176 674 176 C704 176 734 196 768 214" fill="none" stroke="{TEAL}" stroke-width="2.4"/>'
    body += f'<path d="M582 184 C616 190 648 208 674 256 C700 208 730 194 768 188" fill="none" stroke="{COPPER}" stroke-width="2.0" stroke-dasharray="5 3"/>'
    # Sweeping frequency cursor
    fx = 582 + 186 * (0.5 - 0.5 * math.cos(t * math.tau))
    body += f'<line x1="{fx:.1f}" y1="164" x2="{fx:.1f}" y2="266" stroke="{PAPER}" stroke-width="1.2" opacity="0.5"/>'
    body += text(584, 173, "S21 (28G)", 9.0, TEAL, weight=700, mono=True)
    body += text(768, 173, "S11 -22dB", 9.0, COPPER, weight=700, mono=True, text_anchor="end")
    body += text(675, 265, "1 GHz ── 28 GHz ── 60 GHz", 8.5, DIM, mono=True, text_anchor="middle")

    body += status_pill(600, 309, [
        "PEEC & RWG MESH",
        "DCIM FULL-WAVE MPIE",
        "RECIPROCAL ADJOINT dS/dp",
        "PASSIVE VF + RUSTSPICE",
    ][stage], COPPER if stage == 0 else TEAL)

    # Right card: verified RF EM outputs & closed-loop RSI
    body += text(896, 168, ".sNp · dS/dp", 20, TEAL, weight=700, mono=True)
    body += text(1154, 167, "passive", 12.5, COPPER, weight=700, mono=True, text_anchor="end")
    for i, (k, v, col) in enumerate([
        ("vs Palace", "806×–7,767× faster", TEAL),
        ("adjoint", "< 1e-5 FD · 0 extra LU", PAPER),
        ("invariants", "Recip · Pass · Hamil. VF", PAPER),
        ("co-sim", "28G LNA & KiCad BPF RSI", COPPER),
    ]):
        y = 202 + i * 26
        body += text(896, y, k, 12.5, MUTED, mono=True)
        body += text(1154, y, v, 12.0, col, weight=700, mono=True, text_anchor="end")
    body += text(896, 308, "Pure Rust · #![deny(unsafe)]", 11.5, TEAL, weight=700, mono=True)

    body += cli_bar("rustems solve ind.gds --stackup ihp-sg13g2 --tier full-wave --afs --out ind.s2p", "em · adjoint → .sNp")
    return svg(
        WIDTH,
        HEIGHT,
        body,
        "RustEMS: pure-Rust 2.5D/3D layered-medium RF EM extraction and adjoint solver",
        "GDSII RFIC layouts, native KiCad RF PCBs, and 3D bondwires feed 3D thick-metal PEEC, conformal RWG-MPIE, stratified 2D pFFT, Apple Metal batched LU, and zero-factorization reciprocal adjoint sensitivities to emit strictly passive Touchstone .sNp networks and Hamiltonian Vector-Fitted SPICE macromodels.",
    )


def banner_rustschem(frame: int) -> str:
    t = frame / FRAMES
    stage = 0 if t < 0.25 else (1 if t < 0.55 else (2 if t < 0.80 else 3))
    active_card = 0 if stage == 0 else (1 if stage in (1, 2) else 2)
    cards = [
        (28, 294, "01", "PAPER & INK · AUTO-LAYOUT"),
        (388, 424, "02", "RUSTSPICE · RUSTEMS · ∂S/∂p"),
        (878, 294, "03", "BODE · SMITH · CDL/LVS"),
    ]
    body = base_canvas(
        "rustschem",
        "RustSchem",
        "SCHEMATIC IR · AUTO-LAYOUT  →  EM + SPICE CO-SIM  →  PLOTS · LVS",
        cards,
        active_card,
    )
    for i, (name, label) in enumerate([
        ("folded_cascode.rschem", "12-rule ERC · Razavi symmetry"),
        ("lna_28ghz_em.rschem", "Native RustEMS spirals + BPF"),
        ("xschem / Qucs-S / SPICE", "Clean-room bidirectional I/O"),
    ]):
        y = 166 + 46 * i
        color = COPPER if (i == stage or stage >= 1) else MUTED
        body += wire(f"M46 {y - 10} H60 L67 {y - 3} V{y + 12} H46 Z", color, 2.0)
        body += text(82, y, name, 13.5, PAPER, weight=700, mono=True)
        body += text(82, y + 18, label, 11.5, MUTED)
    body += text(46, 308, "Paper & Ink Light · 78 Symbols", 11.5, TEAL, weight=700, mono=True)
    body += stage_arrows(t, [(330, 380, COPPER, 0.05), (820, 870, TEAL, 0.30)])

    # Center card: crisp schematic diff-pair canvas + live Smith/Bode telemetry
    body += f'<rect x="410" y="148" width="380" height="136" rx="9" fill="{PANEL_WELL}" stroke="{TEAL if stage >= 1 else BORDER}" stroke-width="1.6"/>'
    # Left half: symmetric differential pair schematic with animated signal pulses
    body += (
        f'<g fill="none" stroke-linecap="round" stroke-linejoin="round">'
        f'<line x1="436" y1="176" x2="544" y2="176" stroke="{PAPER}" stroke-width="2.4"/>'
        f'<line x1="458" y1="176" x2="458" y2="232" stroke="{TEAL}" stroke-width="2.4"/>'
        f'<line x1="522" y1="176" x2="522" y2="232" stroke="{TEAL}" stroke-width="2.4"/>'
        f'<path d="M458 232 V248 H522 V232 M490 248 V268" stroke="{PAPER}" stroke-width="2.4"/>'
        f'<line x1="428" y1="214" x2="446" y2="214" stroke="{COPPER}" stroke-width="2.6"/>'
        f'<line x1="446" y1="202" x2="446" y2="226" stroke="{COPPER}" stroke-width="2.6"/>'
        f'<line x1="552" y1="214" x2="534" y2="214" stroke="{COPPER}" stroke-width="2.6"/>'
        f'<line x1="534" y1="202" x2="534" y2="226" stroke="{COPPER}" stroke-width="2.6"/>'
        f'</g>'
    )
    pulse_y = 180 + 48 * ((t * 2.0) % 1.0)
    body += f'<circle cx="458" cy="{pulse_y:.1f}" r="3.6" fill="{COPPER}"/>'
    body += f'<circle cx="522" cy="{pulse_y:.1f}" r="3.6" fill="{TEAL}"/>'
    body += f'<circle cx="490" cy="248" r="3.8" fill="{COPPER}"/>'
    body += text(490, 165, "RAZAVI SYMMETRY + OP", 8.8, MUTED, weight=700, mono=True, text_anchor="middle")

    # Right half: Smith chart + Bode curve preview
    body += f'<rect x="572" y="160" width="206" height="110" rx="5" fill="#0B1520" stroke="#1C3042" stroke-width="1.2"/>'
    body += f'<circle cx="628" cy="215" r="42" fill="none" stroke="#294257" stroke-width="1.4"/>'
    body += f'<circle cx="649" cy="215" r="21" fill="none" stroke="#1E3548" stroke-width="1.0"/>'
    body += f'<circle cx="628" cy="215" r="19" fill="none" stroke="{COPPER}" stroke-width="1.0" stroke-dasharray="3 2" opacity="0.7"/>'
    body += f'<path d="M628 215 Q644 185 662 204" fill="none" stroke="{TEAL}" stroke-width="2.2"/>'
    body += f'<line x1="686" y1="176" x2="686" y2="254" stroke="#22374A" stroke-width="1.1"/>'
    body += f'<line x1="686" y1="254" x2="770" y2="254" stroke="#22374A" stroke-width="1.1"/>'
    body += f'<path d="M688 188 H716 C734 188 746 212 768 244" fill="none" stroke="{COPPER}" stroke-width="2.2"/>'
    bx = 688 + 80 * (0.5 - 0.5 * math.cos(t * math.tau))
    body += f'<line x1="{bx:.1f}" y1="176" x2="{bx:.1f}" y2="254" stroke="{PAPER}" stroke-width="1.0" opacity="0.5"/>'
    body += text(628, 170, "SMITH 28G", 8.5, TEAL, weight=700, mono=True, text_anchor="middle")
    body += text(728, 170, "BODE PM/BW", 8.5, COPPER, weight=700, mono=True, text_anchor="middle")

    body += status_pill(600, 309, [
        "12-RULE ERC · A* ROUTER",
        "RUSTSPICE + RUSTEMS CO-SIM",
        "CHAINED ∂S/∂p · 1.75e-6 FD",
        "10M-PT PLOT · RUSTLVS 0 ERR",
    ][stage], COPPER if stage == 0 else TEAL)

    # Right card: verified Phase 0–6 metrics
    body += text(896, 168, "767 FPS · 25k", 19, TEAL, weight=700, mono=True)
    body += text(1154, 167, "Retina", 12.5, COPPER, weight=700, mono=True, text_anchor="end")
    for i, (k, v, col) in enumerate([
        ("25k GPU P50", "1.30 ms (Apple M6)", TEAL),
        ("10M waveform", "18.9 ms · 5.8k FPS", PAPER),
        ("tuner P50", "7.9 ms · RustSpice", PAPER),
        ("EM adjoint", "1.75e-6 vs FD", COPPER),
    ]):
        y = 202 + i * 26
        body += text(896, y, k, 12.5, MUTED, mono=True)
        body += text(1154, y, v, 12.0, col, weight=700, mono=True, text_anchor="end")
    body += text(896, 308, "Pure Rust · Apache-2.0", 11.5, TEAL, weight=700, mono=True)

    body += cli_bar("rustschem sim lna_28ghz_em.rschem --with-em && rustschem plot sp.s2p --kind smith", "schematic → .pdf · .s2p")
    return svg(
        WIDTH,
        HEIGHT,
        body,
        "RustSchem: pure-Rust light-theme schematic capture, EM+SPICE co-simulation, and scientific plotting",
        "Paper & Ink schematic capture with Razavi auto-layout, 12-rule ERC, native RustSpice and RustEMS co-simulation, chained EM+SPICE adjoints, 10M-point scientific plotting, and RustLVS cross-probing.",
    )


BANNERS = {
    "rusteda": banner_rusteda,
    "rustsys": banner_rustsys,
    "ruststa": banner_ruststa,
    "rustroad": banner_rustroad,
    "rustrcx": banner_rustrcx,
    "rustems": banner_rustems,
    "rustlayout": banner_rustlayout,
    "rustschem": banner_rustschem,
    "rustsram": banner_rustsram,
    "rustspice": banner_rustspice,
    "rustdrc": banner_rustdrc,
    "rustlvs": banner_rustlvs,
    "rustsim": banner_rustsim,
    "rusteda-common": banner_common,
    "rusteda-studio": banner_studio,
}


def raster(source: str, width: int = WIDTH, height: int = HEIGHT) -> Image.Image:
    """Rasterize SVG geometry to an RGB PIL Image using resvg, rsvg-convert, or cairosvg."""
    if shutil.which("resvg"):
        png = subprocess.run(
            ["resvg", "-w", str(width), "-h", str(height), "-", "-c"],
            input=source.encode(), capture_output=True, check=True, timeout=15,
        ).stdout
    elif shutil.which("rsvg-convert"):
        png = subprocess.run(
            ["rsvg-convert", "-w", str(width), "-h", str(height)],
            input=source.encode(), capture_output=True, check=True, timeout=15,
        ).stdout
    else:
        import cairosvg
        png = cairosvg.svg2png(bytestring=source.encode(), output_width=width, output_height=height)
    with Image.open(io.BytesIO(png)) as img:
        return img.convert("RGB")


def build_composite_palette(banner_fn) -> Image.Image:
    """Build a crisp 128-color palette spanning all active-card illumination phases."""
    samples = [raster(banner_fn(f)) for f in (8, 36, 72)]
    atlas = Image.new("RGB", (WIDTH, HEIGHT * len(samples)), INK)
    for i, sample in enumerate(samples):
        atlas.paste(sample, (0, i * HEIGHT))
    return atlas.quantize(colors=128, method=Image.Quantize.MEDIANCUT)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--static-only", action="store_true", help="Write SVG marks, wordmarks and static banners only")
    parser.add_argument("--product", action="append", help="Render only selected product names or slugs")
    parser.add_argument("--dest", type=Path, help="Override output assets directory when rendering a single product")
    args = parser.parse_args()
    if WIDTH * HEIGHT > MAX_PIXELS or not 1 <= FRAMES <= MAX_FRAMES:
        raise SystemExit("ASSET_BUDGET_EXCEEDED: configured dimensions or frames exceed hard caps")

    qa = ROOT / ".work" / "brand"
    qa.mkdir(parents=True, exist_ok=True)
    suite_logo_svg = svg(256, 256, mark("rusteda", uid="suite"), "RustEDA Signal Forge mark",
                         "A chamfered IC die frame surrounding a closed-loop copper and mint silicon forge core.")
    suite_wordmark_svg = wordmark("rusteda", "RustEDA", "AI-native RTL-to-GDS in Rust", "RTL → GDS")

    selected = [
        p for p in PRODUCTS
        if not args.product or p[0] in args.product or p[1] in args.product
    ]
    manifest = []
    for name, slug, display, subtitle, badge, default_dest in selected:
        dest = args.dest if (args.dest and len(selected) == 1) else default_dest
        dest.mkdir(parents=True, exist_ok=True)
        logo_svg = svg(256, 256, mark(slug, uid=f"logo-{slug}"), f"{display} mark", subtitle)
        wmark_svg = wordmark(slug, display, subtitle, badge)
        banner_fn = BANNERS[slug]
        poster_svg = banner_fn(68)

        (dest / f"{slug}-logo.svg").write_text(logo_svg)
        (dest / "rusteda-logo.svg").write_text(suite_logo_svg)
        (dest / "favicon.svg").write_text(logo_svg)
        (dest / f"{slug}-wordmark.svg").write_text(wmark_svg)
        if slug != "rusteda":
            (dest / "rusteda-wordmark.svg").write_text(suite_wordmark_svg)
        (dest / f"{slug}-banner.svg").write_text(poster_svg)

        if args.static_only:
            manifest.append({"name": name, "slug": slug, "static_only": True})
            continue

        palette = build_composite_palette(banner_fn)
        frames = []
        samples = []
        for frame in range(FRAMES):
            img = raster(banner_fn(frame))
            frames.append(img.quantize(palette=palette, dither=Image.Dither.NONE))
            if frame in (8, 28, 50, 72):
                samples.append(img.resize((600, 200), Image.Resampling.LANCZOS))

        gif_path = dest / f"{slug}-banner.gif"
        frames[0].save(
            gif_path, save_all=True, append_images=frames[1:],
            duration=FRAME_MS, loop=0, optimize=True, disposal=1,
        )
        gif_bytes = gif_path.stat().st_size
        if gif_bytes > MAX_GIF_BYTES:
            raise SystemExit(f"ASSET_BUDGET_EXCEEDED: {gif_path} ({gif_bytes} bytes) exceeds {MAX_GIF_BYTES}")

        contact = Image.new("RGB", (1200, 400), INK)
        for idx, sample in enumerate(samples):
            contact.paste(sample, ((idx % 2) * 600, (idx // 2) * 200))
        contact.save(qa / f"{slug}-contact-sheet.png")
        raster(poster_svg).save(qa / f"{slug}-banner-poster.png")

        manifest.append({
            "name": name,
            "slug": slug,
            "width": WIDTH,
            "height": HEIGHT,
            "frames": FRAMES,
            "banner_bytes": gif_bytes,
            "banner_sha256": hashlib.sha256(gif_path.read_bytes()).hexdigest(),
        })
        del frames, samples

    (qa / "assets-manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    main()
