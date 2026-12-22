#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# SPDX-FileCopyrightText: 2026 RustEDA contributors
"""Generate high-craft Signal Forge v2 architecture, Amdahl breakdown, and flow SVG diagrams."""
from __future__ import annotations

import html
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / "docs" / "assets"

# Signal Forge v2 palette (high contrast on both GitHub Light & Dark themes)
INK = "#0B121B"
INK_HI = "#111C29"
PANEL = "#121D2A"
PANEL_WELL = "#091018"
PANEL_HI = "#162435"
BORDER = "#273C4F"
BORDER_HI = "#33506A"
COPPER = "#F08A4B"
COPPER_SOFT = "#312018"
TEAL = "#4ADBC0"
TEAL_SOFT = "#112D2E"
BLUE = "#5BA4F5"
BLUE_SOFT = "#14263D"
PURPLE = "#9C84F7"
PURPLE_SOFT = "#211B3A"
AMBER = "#F2BC57"
AMBER_SOFT = "#332816"
CORAL = "#E85D5D"
CORAL_SOFT = "#381B1F"
PAPER = "#F5F2EA"
MUTED = "#9EB1C0"
DIM = "#6E8496"

SANS = "'Fira Sans','Inter','SF Pro Display','Segoe UI','DejaVu Sans',sans-serif"
MONO = "'JetBrains Mono','Hack','SF Mono','DejaVu Sans Mono',monospace"


def esc(s: str) -> str:
    return html.escape(s, quote=True)


def txt(
    x: float,
    y: float,
    value: str,
    size: float = 14,
    fill: str = PAPER,
    weight: int = 400,
    mono: bool = False,
    anchor: str = "start",
    letter_spacing: str | None = None,
) -> str:
    family = MONO if mono else SANS
    ls = f' letter-spacing="{letter_spacing}"' if letter_spacing else ""
    return (
        f'<text x="{x:.1f}" y="{y:.1f}" fill="{fill}" font-family="{family}" '
        f'font-size="{size}" font-weight="{weight}" text-anchor="{anchor}"{ls}>'
        f"{esc(value)}</text>"
    )


def pill(
    x: float,
    y: float,
    w: float,
    h: float,
    label: str,
    bg: str,
    stroke: str,
    fg: str,
    size: float = 11,
    mono: bool = True,
) -> str:
    return (
        f'<rect x="{x:.1f}" y="{y:.1f}" width="{w:.1f}" height="{h:.1f}" rx="{h / 2:.1f}" '
        f'fill="{bg}" stroke="{stroke}" stroke-width="1.2"/>'
        + txt(x + w / 2, y + h / 2 + size * 0.35, label, size, fg, weight=700, mono=mono, anchor="middle")
    )


def wrap_svg(width: int, height: int, body: str, title: str, desc: str) -> str:
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" '
        f'viewBox="0 0 {width} {height}" role="img" aria-labelledby="t d">\n'
        f"  <title id=\"t\">{esc(title)}</title>\n"
        f"  <desc id=\"d\">{esc(desc)}</desc>\n"
        f"{body}\n</svg>\n"
    )


def build_ecosystem_svg() -> str:
    W, H = 1200, 740
    parts: list[str] = [
        "<defs>",
        '  <linearGradient id="eco-bg" x1="0" y1="0" x2="1" y2="1">',
        '    <stop offset="0%" stop-color="#111C2A"/>',
        '    <stop offset="100%" stop-color="#091018"/>',
        "  </linearGradient>",
        '  <linearGradient id="eco-line" x1="0" y1="0" x2="1" y2="0">',
        f'    <stop offset="0%" stop-color="{COPPER}"/>',
        f'    <stop offset="100%" stop-color="{TEAL}"/>',
        "  </linearGradient>",
        '  <marker id="arr-teal" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto">',
        f'    <path d="M1 1.5 L8.5 5 L1 8.5 Z" fill="{TEAL}"/>',
        "  </marker>",
        '  <marker id="arr-copper" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto">',
        f'    <path d="M1 1.5 L8.5 5 L1 8.5 Z" fill="{COPPER}"/>',
        "  </marker>",
        "</defs>",
        f'<rect x="2" y="2" width="{W - 4}" height="{H - 4}" rx="20" fill="url(#eco-bg)" stroke="{BORDER_HI}" stroke-width="2.5"/>',
        # Header
        f'<text x="32" y="46" font-family="{SANS}" font-size="25" font-weight="700" letter-spacing="-0.6">'
        f'<tspan fill="{COPPER}">Rust</tspan><tspan fill="{PAPER}">EDA</tspan>'
        f'<tspan dx="10" fill="{MUTED}" font-weight="500" font-size="18">·  Complete Clean-Room Open-Source EDA Ecosystem</tspan></text>',
        txt(32, 70, "13 independently versioned Rust submodules + Unified CLI/Flow, AMS & Studio  ·  Zero Python  ·  Zero daemons  ·  Deterministic receipts", 13.5, MUTED),
        pill(846, 24, 102, 26, "IHP SG13G2", TEAL_SOFT, TEAL, TEAL, 11),
        pill(956, 24, 96, 26, "SKY130A", COPPER_SOFT, COPPER, COPPER, 11),
        pill(1060, 24, 108, 26, "GF180MCU D", BLUE_SOFT, BLUE, BLUE, 11),
        f'<rect x="32" y="84" width="{W - 64}" height="2.5" rx="1.25" fill="url(#eco-line)" opacity="0.85"/>',
    ]

    # Top Layer: Orchestration & Workbench (y=102..182)
    parts.append(f'<rect x="32" y="102" width="554" height="78" rx="12" fill="{PANEL}" stroke="{COPPER}" stroke-width="1.6"/>')
    parts.append(pill(46, 113, 134, 22, "ORCHESTRATION", COPPER_SOFT, COPPER, COPPER, 10))
    parts.append(txt(192, 129, "RustEDA CLI, Flow & AMS", 16.5, PAPER, weight=700))
    parts.append(txt(570, 128, "Digital · RFIC · Mixed-Signal", 11, COPPER, weight=600, mono=True, anchor="end"))
    parts.append(txt(46, 152, "Declarative DAG, lock-step rusteda-ams co-sim, rf-extract/rf-opt & --base-rev receipts", 12, MUTED))
    parts.append(txt(46, 170, "0 Python subprocesses · 0 sv2v · 21.1–28.9× M6 E2E (0% GPU) · 20/20 AMS", 11.5, TEAL, weight=600, mono=True))

    parts.append(f'<rect x="614" y="102" width="554" height="78" rx="12" fill="{PANEL}" stroke="{TEAL}" stroke-width="1.6"/>')
    parts.append(pill(628, 113, 116, 22, "WORKBENCH", TEAL_SOFT, TEAL, TEAL, 10))
    parts.append(txt(756, 129, "RustEDA Studio", 16.5, PAPER, weight=700))
    parts.append(txt(1152, 128, "CLI / AI-Agent Sync", 11, TEAL, weight=600, mono=True, anchor="end"))
    parts.append(txt(628, 152, "Interactive hierarchy, critical timing cones & RTL cross-probing over shared mmap .rbin", 12, MUTED))
    parts.append(txt(628, 170, "Shared selection handles (rev3, path1, sel1) · zero-daemon live inspection", 11.5, TEAL, weight=600, mono=True))

    # Down arrows from Top Layer to Pipeline
    for ax in (170, 456, 744, 1030):
        parts.append(f'<line x1="{ax}" y1="180" x2="{ax}" y2="202" stroke="{BORDER_HI}" stroke-width="2" marker-end="url(#arr-teal)"/>')

    # 4-Column Engine Grid (y=204..616)
    col_w = 272
    col_gap = 16
    col_xs = [32 + i * (col_w + col_gap) for i in range(4)]

    # Column headers (4 columns × 3 engine submodules = 12 engine submodules + RustEDA-Common = 13)
    columns = [
        ("01 · CAPTURE, RTL & SIM", PURPLE, PURPLE_SOFT, [
            (
                "RustSchem",
                "vs Qucs-S / xschem",
                "Analog/RF & Mixed-Signal Capture",
                "78 symbols, 13 plots, RTL/VA sync",
                "CPU CLI/plot · Metal wgpu (767 FPS)",
                "",
                "4.4 ms CLI · 11.6 ms 4K · 4 PAs",
                PURPLE,
            ),
            (
                "RustSys",
                "vs Yosys + ABC + Verilator",
                "SV-2017 Synthesis, Lint & LEC",
                "Zero-sv2v SV-2017, --infer-sram,",
                "CPU E2E (0% GPU) · opt-in Metal",
                "",
                "1.1–6.6× Yosys · 33/33 lint · LEC",
                PURPLE,
            ),
            (
                "RustSim",
                "vs Icarus Verilog / vvp",
                "4-State Verilog & SDF Simulator",
                "IEEE 1497 SDF timing & O(1) VCD",
                "CPU-only (0% GPU) · 1 fs exact",
                "",
                "1.48–2.46× wall · 8,257 records",
                PURPLE,
            ),
        ]),
        ("02 · PHYSICAL, RF/EM & MEMORY", COPPER, COPPER_SOFT, [
            (
                "RustROAD",
                "vs OpenROAD 26Q4 + Magic",
                "Full Back-End PnR, PDN & GUI",
                "Macro-place, PDN, CTS, route, GDS",
                "CPU PnR · Metal IR (>=250k) / GUI",
                "",
                "13–42× route · 237× Magic · 706 FPS",
                COPPER,
            ),
            (
                "RustSRAM",
                "vs Prebuilt IHP / OpenRAM",
                "3-PDK SRAM & RegFile Compiler",
                "Drawn 1P/2P/1R1W/RF, 0 legacy",
                "CPU-only (0% GPU) · 8192×32",
                "",
                "94/94 1P & 58/58 2P · 0 losses",
                COPPER,
            ),
            (
                "RustEMS",
                "vs AWS Palace / openEMS",
                "2.5D/3D RFIC & KiCad PCB EM",
                "3D PEEC, RWG-MPIE, 2D pFFT, VF",
                "CPU sweeps/pFFT · Metal LU 3.28×",
                "",
                "29–7,767× Palace · LNA & BPF RSI",
                COPPER,
            ),
        ]),
        ("03 · TIMING, RCX & CIRCUIT", BLUE, BLUE_SOFT, [
            (
                "RustSTA",
                "vs OpenSTA 3.2.0",
                "Multi-Corner STA, SI & Power",
                "Exact CPPR, PVT×RC, crosstalk SI,",
                "CPU E2E · Metal 722k (8.1 ms)",
                "",
                "1.7–2.6× 3-corner · <=0.30 ps",
                BLUE,
            ),
            (
                "RustRCX",
                "vs Magic / KPEX / OpenRCX",
                "2.5D / 3D RCX & Field Solvers",
                "Sweepline DEF, hier. GDS, FVM,",
                "CPU 2.5D · Metal 3D-FD/BEM",
                "",
                "21–80× Magic · 115–263× KPEX",
                BLUE,
            ),
            (
                "RustSpice",
                "vs ngspice-47 (SPARSE/KLU)",
                "SPICE, OSDI & Large-Signal RF",
                "KLU, OSDI, HB/PSS/load-pull (CPU)",
                "Metal: Ozaki 584 GF/s & Batch DC",
                "",
                "69/69 wins (1.85–10.5×) · 2.3× DC",
                BLUE,
            ),
        ]),
        ("04 · SIGNOFF & LAYOUT", TEAL, TEAL_SOFT, [
            (
                "RustDRC",
                "vs KLayout 0.30 / Magic",
                "Hierarchical DRC & Antenna",
                "Hilbert halo-tiled booleans, ant.",
                "CPU E2E · Metal exact-u64 dens.",
                "",
                "28–67× KL/Magic · 0.40s 503k SRAM",
                TEAL,
            ),
            (
                "RustLVS",
                "vs KLayout LVS / Netgen",
                "Device-Level LVS & ERC",
                "Finger merge, hier. match & ERC",
                "CPU hier. · Metal flat 1-WL",
                "",
                "6.8–10.7× KL LVS · 30/30 · 60 mut",
                TEAL,
            ),
            (
                "RustLayout",
                "vs KLayout Viewer / Editor",
                "GPU GDS/OAS Viewer, RF & XOR",
                "Metal wgpu view · CPU edit & XOR",
                "3-PDK + RF PCells · 0.10 ms .rlay",
                "",
                "289 FPS GPU · 4.8–51× 4K · 20 XOR",
                TEAL,
            ),
        ]),
    ]

    for c_idx, (col_title, accent, soft_bg, cards) in enumerate(columns):
        cx = col_xs[c_idx]
        # Column container
        parts.append(f'<rect x="{cx}" y="204" width="{col_w}" height="414" rx="14" fill="{PANEL_WELL}" stroke="{BORDER}" stroke-width="1.5"/>')
        parts.append(f'<rect x="{cx + 1}" y="205" width="{col_w - 2}" height="32" rx="13" fill="{soft_bg}"/>')
        parts.append(txt(cx + col_w / 2, 226, col_title, 11.5, accent, weight=700, mono=True, anchor="middle", letter_spacing="0.6"))

        # Flow chevron between columns
        if c_idx < 3:
            ax1 = cx + col_w + 1
            ax2 = cx + col_w + col_gap - 2
            parts.append(f'<line x1="{ax1}" y1="410" x2="{ax2}" y2="410" stroke="{TEAL}" stroke-width="2.4" marker-end="url(#arr-teal)"/>')

        # Module cards inside column
        n = len(cards)
        avail_h = 368
        gap = 12
        card_h = (avail_h - gap * (n - 1)) / n
        top_y = 244
        for m_idx, (name, vs_txt, role, line1, line2, line3, metric, color) in enumerate(cards):
            cy = top_y + m_idx * (card_h + gap)
            parts.append(
                f'<rect x="{cx + 10}" y="{cy:.1f}" width="{col_w - 20}" height="{card_h:.1f}" rx="10" '
                f'fill="{PANEL}" stroke="{BORDER_HI}" stroke-width="1.3"/>'
            )
            # Left vertical accent bar
            parts.append(f'<rect x="{cx + 10}" y="{cy + 10:.1f}" width="3.5" height="{card_h - 20:.1f}" rx="1.75" fill="{color}"/>')

            # Two-tone module name
            suffix = name[4:]
            parts.append(
                f'<text x="{cx + 22}" y="{cy + 25:.1f}" font-family="{SANS}" font-size="16" font-weight="700">'
                f'<tspan fill="{COPPER}">Rust</tspan><tspan fill="{PAPER}">{esc(suffix)}</tspan></text>'
            )
            parts.append(txt(cx + col_w - 18, cy + 24, vs_txt, 9.5, DIM, weight=600, mono=True, anchor="end"))
            parts.append(txt(cx + 22, cy + 45, role, 12, PAPER, weight=600))
            parts.append(txt(cx + 22, cy + 64, line1, 11, MUTED))
            parts.append(txt(cx + 22, cy + 80, line2, 11, MUTED))
            if line3:
                parts.append(txt(cx + 22, cy + 104, line3, 10.6, PAPER, weight=500, mono=True))

            # Metric strip at bottom of card
            pill_y = cy + card_h - 28
            parts.append(
                f'<rect x="{cx + 20}" y="{pill_y:.1f}" width="{col_w - 40}" height="21" rx="5" '
                f'fill="{PANEL_WELL}" stroke="{BORDER}" stroke-width="1"/>'
            )
            parts.append(txt(cx + 28, pill_y + 14.5, metric, 10.0, TEAL, weight=700, mono=True))

    # Shared Foundation Bar (y=634..716)
    parts.append(f'<rect x="32" y="636" width="{W - 64}" height="82" rx="12" fill="{PANEL}" stroke="{BORDER_HI}" stroke-width="1.6"/>')
    parts.append(f'<rect x="32" y="636" width="6" height="82" rx="3" fill="{TEAL}"/>')
    parts.append(pill(50, 648, 134, 22, "SHARED FOUNDATION", TEAL_SOFT, TEAL, TEAL, 10))
    parts.append(
        f'<text x="196" y="664" font-family="{SANS}" font-size="17" font-weight="700">'
        f'<tspan fill="{COPPER}">Rust</tspan><tspan fill="{PAPER}">EDA-Common</tspan>'
        f'<tspan dx="10" fill="{MUTED}" font-size="12.5" font-weight="400">— Single pinned 5-crate Rust foundation (zero Rc&lt;RefCell&gt;, zero daemons, deterministic f64)</tspan></text>'
    )
    crates = [
        ("rusteda-core", "Generational arena IRs"),
        ("rusteda-formats", "Verilog · Lib · SDC · SPEF"),
        ("rusteda-workspace", "Mmap .rbin & --base-rev"),
        ("rusteda-compute", "SoA / CSR Rayon kernels"),
        ("rusteda-cli-common", "rusteda.v1 JSON & handles"),
    ]
    cw = 212
    for i, (cname, cdesc) in enumerate(crates):
        bx = 50 + i * (cw + 10)
        parts.append(f'<rect x="{bx}" y="678" width="{cw}" height="30" rx="6" fill="{PANEL_WELL}" stroke="{BORDER}" stroke-width="1"/>')
        parts.append(txt(bx + 10, 692, cname, 10.5, COPPER, weight=700, mono=True))
        parts.append(txt(bx + 10, 704, cdesc, 9.8, MUTED))

    return wrap_svg(
        W,
        H,
        "\n".join(parts),
        "RustEDA Complete Ecosystem Architecture",
        "All 13 clean-room Rust submodules (12 engine submodules plus RustEDA-Common) and RustEDA CLI/Flow, rusteda-ams, and Studio across schematic capture, synthesis/simulation, physical design/SRAM/EM, timing/extraction/SPICE, and physical signoff/layout.",
    )


def build_amdahl_svg() -> str:
    W, H = 1200, 840
    parts: list[str] = [
        "<defs>",
        '  <linearGradient id="am-bg" x1="0" y1="0" x2="1" y2="1">',
        '    <stop offset="0%" stop-color="#111C2A"/>',
        '    <stop offset="100%" stop-color="#091018"/>',
        "  </linearGradient>",
        '  <pattern id="hatch-slate" width="8" height="8" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">',
        '    <rect width="8" height="8" fill="#3B4D5E"/>',
        '    <line x1="0" y1="0" x2="0" y2="8" stroke="#536A80" stroke-width="3"/>',
        "  </pattern>",
        "</defs>",
        f'<rect x="2" y="2" width="{W - 4}" height="{H - 4}" rx="20" fill="url(#am-bg)" stroke="{BORDER_HI}" stroke-width="2.5"/>',
        # Header
        txt(32, 42, "SAME-HOST APPLE M6 BENCHMARKS  ·  21.1×–28.9× PURE-RUST E2E", 21.5, PAPER, weight=700),
        txt(
            32,
            64,
            "Exact same Apple M6 (12 cores, 32 GiB UMA, macOS 27.3 arm64) · Identical PDK SHA-256, SDC & corners · 0% GPU (100% CPU, audited)",
            11.8,
            MUTED,
        ),
        pill(934, 22, 234, 28, "0% GPU (100% CPU) · SAME M6 HOST", TEAL_SOFT, TEAL, TEAL, 10.6),
        f'<line x1="32" y1="78" x2="{W - 32}" y2="78" stroke="{BORDER}" stroke-width="1.5"/>',
    ]

    # --- SECTION 1: Same-Host Apple M6 Wall-Clock Breakdown on ihp_aes_core (y=92..468) ---
    parts.append(f'<rect x="32" y="92" width="{W - 64}" height="376" rx="14" fill="{PANEL}" stroke="{BORDER}" stroke-width="1.4"/>')
    parts.append(txt(50, 118, "1. SAME-HOST APPLE M6 (12T) BREAKDOWN ON ihp_aes_core: 526.56 s → 18.75 s (28.1× FASTER E2E · 0% GPU)", 11.8, TEAL, weight=700, mono=True))

    # Axis scale: x=226 to x=1046 (820 px = 550 s)
    ax_x0 = 226.0
    ax_w = 820.0
    max_s = 550.0
    scale = ax_w / max_s

    # Vertical gridlines every 100s
    for sec in range(0, 551, 100):
        gx = ax_x0 + sec * scale
        parts.append(f'<line x1="{gx:.1f}" y1="130" x2="{gx:.1f}" y2="314" stroke="{BORDER}" stroke-width="1" stroke-dasharray="3 4"/>')
        parts.append(txt(gx, 330, f"{sec}s", 10.5, DIM, mono=True, anchor="middle"))

    C_SYNTH = PURPLE
    C_PLACE = AMBER
    C_ROUTE = CORAL
    C_STA_RCX = BLUE
    C_EXPORT = COPPER
    C_EXT = "url(#hatch-slate)"

    # Bar 1: Native Apple M6 Open-Source Stack (272.39 s RTL->GDS + 254.17 s signoff = 526.56 s)
    parts.append(txt(214, 160, "Native M6 OSS Stack", 13.5, PAPER, weight=700, anchor="end"))
    parts.append(txt(214, 177, "OpenROAD 26Q4 + KL DRC/LVS (12T)", 10.0, MUTED, anchor="end"))
    w_oss_rt = 263.197 * scale
    w_oss_oth = 9.196 * scale
    w_oss_sig = 254.167 * scale
    parts.append(f'<rect x="{ax_x0:.1f}" y="142" width="{w_oss_oth:.1f}" height="42" fill="{PURPLE}" stroke="{INK}" stroke-width="1.0"/>')
    parts.append(f'<rect x="{ax_x0 + w_oss_oth:.1f}" y="142" width="{w_oss_rt:.1f}" height="42" fill="{CORAL}" stroke="{INK}" stroke-width="1.2"/>')
    parts.append(txt(ax_x0 + w_oss_oth + w_oss_rt / 2, 161, "263.2 s  (50.0%)", 12.0, INK, weight=700, mono=True, anchor="middle"))
    parts.append(txt(ax_x0 + w_oss_oth + w_oss_rt / 2, 176, "OpenROAD 26Q4 Route + Ant", 9.8, INK, weight=600, anchor="middle"))
    x_sig0 = ax_x0 + w_oss_oth + w_oss_rt
    parts.append(f'<rect x="{x_sig0:.1f}" y="142" width="{w_oss_sig:.1f}" height="42" fill="{C_EXT}" stroke="{INK}" stroke-width="1.2"/>')
    parts.append(txt(x_sig0 + w_oss_sig / 2, 161, "254.2 s  (48.3%)", 12.0, PAPER, weight=700, mono=True, anchor="middle"))
    parts.append(txt(x_sig0 + w_oss_sig / 2, 176, "KLayout DRC/Ant (191s) + LVS (50s) + STA/RCX", 9.4, PAPER, weight=600, anchor="middle"))
    oss_end = x_sig0 + w_oss_sig
    parts.append(txt(oss_end + 10, 161, "526.6 s", 13.5, CORAL, weight=700, mono=True))
    parts.append(txt(oss_end + 10, 177, "(3.10 GiB · 170 ant)", 9.6, MUTED, mono=True))

    # Bar 2: Amdahl Ceiling if keeping external KLayout/OpenSTA signoff (11.70 s Rust GDS + 254.17 s OSS signoff = 265.87 s)
    parts.append(txt(214, 218, "Rust GDS + Ext. Signoff", 13.2, AMBER, weight=700, anchor="end"))
    parts.append(txt(214, 235, "Without native RustDRC/LVS", 10.0, MUTED, anchor="end"))
    w_hyb_gds = 11.696 * scale
    parts.append(f'<rect x="{ax_x0:.1f}" y="200" width="{w_hyb_gds:.1f}" height="42" fill="{BLUE}" stroke="{INK}" stroke-width="1.0"/>')
    parts.append(f'<rect x="{ax_x0 + w_hyb_gds:.1f}" y="200" width="{w_oss_sig:.1f}" height="42" fill="{C_EXT}" stroke="{INK}" stroke-width="1.2"/>')
    parts.append(txt(ax_x0 + w_hyb_gds + w_oss_sig / 2, 219, "254.2 s  (95.6% wall!)", 11.8, PAPER, weight=700, mono=True, anchor="middle"))
    parts.append(txt(ax_x0 + w_hyb_gds + w_oss_sig / 2, 234, "Amdahl ceiling without native RustDRC + RustLVS", 9.6, COPPER, weight=700, anchor="middle"))
    hyb_end = ax_x0 + w_hyb_gds + w_oss_sig
    parts.append(txt(hyb_end + 12, 218, "265.9 s  (capped at 1.98× E2E!)", 12.8, AMBER, weight=700, mono=True))
    parts.append(txt(hyb_end + 12, 235, "Even 23.3× faster RTL→GDS stalls behind legacy signoff", 10.2, MUTED))

    # Bar 3: Full-Stack Pure-Rust RustEDA (11.70 s RTL->GDS + 7.05 s parallel native signoff = 18.75 s)
    parts.append(txt(214, 278, "RustEDA Full-Stack", 14.0, TEAL, weight=700, anchor="end"))
    parts.append(txt(214, 295, "Same Apple M6 12T · 0% GPU", 10.2, TEAL, anchor="end"))
    w_re_gds = max(16.0, 11.696 * scale)
    w_re_sig = max(10.0, 7.054 * scale)
    parts.append(f'<rect x="{ax_x0:.1f}" y="260" width="{w_re_gds:.1f}" height="42" fill="{TEAL}" stroke="{TEAL}" stroke-width="1.0"/>')
    parts.append(f'<rect x="{ax_x0 + w_re_gds:.1f}" y="260" width="{w_re_sig:.1f}" height="42" fill="{COPPER}" stroke="{COPPER}" stroke-width="1.0"/>')
    re_end = ax_x0 + w_re_gds + w_re_sig
    parts.append(txt(re_end + 14, 278, "18.75 s  —  28.1× FASTER SAME-HOST E2E", 14.8, TEAL, weight=700, mono=True))
    parts.append(pill(re_end + 372, 260, 268, 24, "14/14 PASS · 0 KL DRC/Ant · +29.5% Fmax", TEAL_SOFT, TEAL, TEAL, 9.8))
    parts.append(txt(re_end + 14, 297, "11.70 s RTL→GDS (23.3×) + 7.05 s parallel native signoff (36.0×)  ·  auto ≡ cpu SHA-256  ·  0% GPU  ·  0 Python", 10.4, PAPER))

    # Zoom-in strip showing every stage inside the 18.75 s pure-Rust run (y=344..454)
    parts.append(f'<rect x="48" y="344" width="1104" height="110" rx="10" fill="{PANEL_WELL}" stroke="{BORDER_HI}" stroke-width="1.2"/>')
    parts.append(txt(62, 365, "ZOOM-IN — WHERE EVERY SECOND OF THE 18.75 s PURE-RUST RUN GOES (ihp_aes_core · 12T Apple M6 CPU · 0% GPU):", 10.5, PAPER, weight=700, mono=True))
    parts.append(txt(1138, 365, "Post-GDS signoff runs in parallel → 7.05 s wall", 10.0, TEAL, weight=700, mono=True, anchor="end"))

    zoom_cards = [
        ("Synth + Lint", "0.64 s", "6.6× Yosys 0.71 (3.99 s)", C_SYNTH),
        ("FP/Place/CTS/Rsz", "3.36 s", "1.17× OR · +29.5% Fmax", C_PLACE),
        ("Route + Antenna", "7.25 s", "36.3× OR (263s) · 0 ant", C_ROUTE),
        ("GDSII Streamout", "0.35 s", "3.4× KL · 237× Magic", C_EXPORT),
        ("Fused RustDRC ∥", "6.01 s", "31.7× KL (33.4× same GDS)", TEAL),
        ("RustLVS ∥ STA/RCX", "6.38 s", "7.8× KL LVS · 2.08× STA", C_STA_RCX),
    ]
    zw = 174
    zgap = 7
    for idx, (sname, sec_txt, detail, col) in enumerate(zoom_cards):
        zx = 62 + idx * (zw + zgap)
        parts.append(f'<rect x="{zx}" y="376" width="{zw}" height="66" rx="7" fill="{PANEL}" stroke="{BORDER}" stroke-width="1.1"/>')
        parts.append(f'<rect x="{zx + 9}" y="385" width="10" height="10" rx="2.5" fill="{col}"/>')
        parts.append(txt(zx + 25, 394, sname, 10.4, PAPER, weight=700))
        parts.append(txt(zx + 10, 415, sec_txt, 14.0, col, weight=700, mono=True))
        parts.append(txt(zx + 10, 432, detail, 9.4, MUTED, mono=True))

    # --- SECTION 2: Bottom Left (Amdahl Proof) & Bottom Right (All 4 Same-Host Apple M6 Results) ---
    parts.append(f'<rect x="32" y="482" width="536" height="332" rx="14" fill="{PANEL}" stroke="{BORDER}" stroke-width="1.4"/>')
    parts.append(txt(50, 508, "2. AMDAHL'S LAW ON SAME-HOST APPLE M6 (526.6 s BASE)", 12.0, COPPER, weight=700, mono=True))
    parts.append(txt(50, 529, "S_total = 1 / ((1 - f) + f / s)  applied to native M6 ihp_aes_core:", 11.2, MUTED))

    amdahl_rows = [
        ("Accelerate Synthesis only (6.6×)", "f = 0.76% of E2E · PnR + signoff unchanged", 1.01, "1.01×", DIM),
        ("Accelerate Route only (36.3×)", "f = 50.0% · KLayout DRC/LVS still 240 s", 1.95, "1.95×", AMBER),
        ("RTL→GDS 23.3×, keep ext. signoff", "Amdahl ceiling without native RustDRC/LVS", 1.98, "1.98×", COPPER),
        ("Full-Stack Pure-Rust (12T · 0% GPU)", "f = 100% · fused RustDRC + parallel LVS/STA", 28.1, "28.1×", TEAL),
    ]
    bar_max_w = 196.0
    for i, (title, sub, val, vlabel, col) in enumerate(amdahl_rows):
        ry = 550 + i * 56
        parts.append(txt(50, ry + 14, title, 11.4, PAPER if i < 3 else TEAL, weight=700))
        parts.append(txt(50, ry + 31, sub, 10.0, MUTED))
        bx = 294.0
        parts.append(f'<rect x="{bx}" y="{ry + 6}" width="{bar_max_w}" height="22" rx="5" fill="{PANEL_WELL}" stroke="{BORDER}" stroke-width="1"/>')
        bw = max(7.0, min(bar_max_w, (val / 30.0) * bar_max_w))
        parts.append(f'<rect x="{bx}" y="{ry + 6}" width="{bw:.1f}" height="22" rx="5" fill="{col}"/>')
        parts.append(txt(552, ry + 22, vlabel, 12.2, col if col != DIM else MUTED, weight=700, mono=True, anchor="end"))

    # GPU Disclosure Box
    parts.append(f'<rect x="50" y="776" width="500" height="24" rx="6" fill="{PANEL_WELL}" stroke="{BORDER}" stroke-width="1"/>')
    parts.append(txt(60, 792, "GPU Audit: E2E = 0% GPU (100% CPU). Metal = Ozaki 584 GF/s / Batch DC / 250k IR / 3D RCX / wgpu.", 9.0, TEAL, weight=600))

    # Right Panel: x=584..1168, y=482..814
    parts.append(f'<rect x="584" y="482" width="584" height="332" rx="14" fill="{PANEL}" stroke="{BORDER}" stroke-width="1.4"/>')
    parts.append(txt(602, 508, "3. ALL 4 SAME-HOST APPLE M6 DESIGNS & STAGE WINS (12T)", 12.0, TEAL, weight=700, mono=True))
    parts.append(txt(602, 529, "100% same Apple M6 host · 0% GPU (audited) · identical PDK SHA-256, SDC & corners", 10.4, MUTED))

    multi_rows = [
        ("picorv32_top (IHP E2E)", 28.9, "15.3 vs 442.7 s · 0 DRV*", TEAL),
        ("aes_core (IHP E2E)", 28.1, "18.8 vs 526.6 s · +30% F", TEAL),
        ("sha256_core (IHP E2E)", 27.8, "8.7 vs 241.5 s · -7.0% WL", TEAL),
        ("sha256_core (SKY130 E2E)", 21.1, "12.3 vs 259.2 s · 0 DRV", BLUE),
        ("RustDRC vs Magic (same GDS)", 53.4, "1.53 vs 81.8 s · 0/0", COPPER),
        ("RustDRC vs KL (same GDS)", 44.5, "2.31 vs 102.6 s · deep", COPPER),
        ("RustROAD Route (picorv32)", 41.8, "6.03 vs 252.1 s · 0 Ant", AMBER),
    ]
    r_bar_x = 786.0
    r_bar_max = 132.0
    for i, (name, mult, detail, col) in enumerate(multi_rows):
        ry = 548 + i * 34
        parts.append(txt(776, ry + 15, name, 11.0, PAPER, weight=600, anchor="end"))
        parts.append(f'<rect x="{r_bar_x}" y="{ry + 2}" width="{r_bar_max}" height="18" rx="4" fill="{PANEL_WELL}" stroke="{BORDER}" stroke-width="1"/>')
        bw = max(14.0, min(r_bar_max, (mult / 60.0) * r_bar_max))
        parts.append(f'<rect x="{r_bar_x}" y="{ry + 2}" width="{bw:.1f}" height="18" rx="4" fill="{col}"/>')
        parts.append(txt(976, ry + 15, f"{mult:.1f}×", 11.4, col, weight=700, mono=True, anchor="end"))
        parts.append(txt(1154, ry + 15, detail, 9.6, MUTED, mono=True, anchor="end"))

    parts.append(txt(602, 798, "* picorv32: 14/14 mfg PASS (LEC004 uninit cpuregs) · Receipt: apple-m6-same-host-20261222.json · 0% GPU E2E", 8.8, DIM, mono=True))

    return wrap_svg(
        W,
        H,
        "\n".join(parts),
        "Same-Host Apple M6 Benchmarks: 21.1x–28.9x Pure-Rust RTL-to-GDS Breakdown (0% GPU)",
        "Proportional same-host Apple M6 (12T, 0% GPU empirically audited) wall-clock breakdown on ihp_aes_core comparing native arm64 OpenROAD 26Q4 + Yosys + OpenSTA + KLayout DRC/LVS (526.56 s) against full-stack pure-Rust RustEDA (18.75 s, 28.1x E2E), with an 18.75 s stage zoom-in, Amdahl ceiling proof, and all four 21.1x–28.9x same-host multi-design and same-GDS signoff speedups.",
    )


def build_flow_svg() -> str:
    W, H = 1200, 708
    parts: list[str] = [
        "<defs>",
        '  <linearGradient id="fl-bg" x1="0" y1="0" x2="1" y2="1">',
        '    <stop offset="0%" stop-color="#111C2A"/>',
        '    <stop offset="100%" stop-color="#091018"/>',
        "  </linearGradient>",
        '  <marker id="f-teal" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto">',
        f'    <path d="M1 1.5 L8.5 5 L1 8.5 Z" fill="{TEAL}"/>',
        "  </marker>",
        '  <marker id="f-copper" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto">',
        f'    <path d="M1 1.5 L8.5 5 L1 8.5 Z" fill="{COPPER}"/>',
        "  </marker>",
        '  <marker id="f-blue" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto">',
        f'    <path d="M1 1.5 L8.5 5 L1 8.5 Z" fill="{BLUE}"/>',
        "  </marker>",
        "</defs>",
        f'<rect x="2" y="2" width="{W - 4}" height="{H - 4}" rx="20" fill="url(#fl-bg)" stroke="{BORDER_HI}" stroke-width="2.5"/>',
        # Header
        txt(32, 42, "HOW RUSTEDA'S RTL-TO-GDS FLOW WORKS: STAGES & ITERATIVE CLOSURE LOOPS", 21, PAPER, weight=700),
        txt(
            32,
            64,
            "Zero-Python declarative DAG (rusteda flow run --verify native) · Solid teal = forward data flow · Dashed copper = iterative closure loops",
            12.5,
            MUTED,
        ),
        pill(978, 22, 190, 28, "0 PYTHON · 4 CLOSURE LOOPS", COPPER_SOFT, COPPER, COPPER, 11),
        f'<line x1="32" y1="78" x2="{W - 32}" y2="78" stroke="{BORDER}" stroke-width="1.5"/>',
    ]

    # Card grid: 2 rows × 3 columns
    card_w = 344
    card_h = 204
    gx = 46
    xs = [36, 36 + card_w + gx, 36 + 2 * (card_w + gx)]
    y_row1 = 118
    y_row2 = 398

    def stage_card(
        x: float,
        y: float,
        num: str,
        title: str,
        modules: str,
        badge: str | None,
        badge_col: str,
        bullets: list[str],
        foot: str,
        accent: str,
    ) -> str:
        s = [
            f'<rect x="{x}" y="{y}" width="{card_w}" height="{card_h}" rx="13" fill="{PANEL}" stroke="{BORDER_HI}" stroke-width="1.5"/>',
            f'<rect x="{x}" y="{y}" width="{card_w}" height="34" rx="13" fill="{PANEL_HI}"/>',
            f'<rect x="{x}" y="{y + 22}" width="{card_w}" height="12" fill="{PANEL_HI}"/>',
            f'<line x1="{x}" y1="{y + 34}" x2="{x + card_w}" y2="{y + 34}" stroke="{BORDER}" stroke-width="1"/>',
            f'<circle cx="{x + 20}" cy="{y + 17}" r="11" fill="{accent}"/>',
            txt(x + 20, y + 21, num, 11.5, INK, weight=700, mono=True, anchor="middle"),
            txt(x + 38, y + 22, title, 13.5, PAPER, weight=700),
        ]
        if badge:
            bw = max(92, len(badge) * 6.8 + 16)
            s.append(pill(x + card_w - bw - 8, y + 6.5, bw, 21, badge, COPPER_SOFT if badge_col == COPPER else TEAL_SOFT, badge_col, badge_col, 9.5))
        # Module strip
        s.append(txt(x + 14, y + 54, modules, 11, TEAL, weight=700, mono=True))
        # Bullets
        for idx, b in enumerate(bullets):
            by = y + 76 + idx * 24
            s.append(f'<circle cx="{x + 18}" cy="{by - 4}" r="2.8" fill="{accent}"/>')
            s.append(txt(x + 28, by, b, 11.6, PAPER if idx == 0 else MUTED, weight=600 if idx == 0 else 400))
        # Footer note
        s.append(f'<rect x="{x + 10}" y="{y + card_h - 32}" width="{card_w - 20}" height="23" rx="6" fill="{PANEL_WELL}" stroke="{BORDER}" stroke-width="1"/>')
        s.append(txt(x + 18, y + card_h - 17, foot, 10.2, COPPER if "Loop" in foot or "Runs" in foot else MUTED, weight=600, mono=True))
        return "\n".join(s)

    # Row 1: Stages 1, 2, 3
    parts.append(stage_card(
        xs[0], y_row1, "1", "RTL Lint, Synthesis & SRAM",
        "RustSys + RustSRAM", "LEC #1", TEAL,
        [
            "Raw SV-2017 lint & synthesis (zero sv2v)",
            "Macro-aware timing opt (--goal delay)",
            "--infer-sram compiles hard SRAM macros",
            "Post-synth formal LEC vs golden RTL",
        ],
        "Runs once (LEC #1 of 2; #2 after routing)",
        PURPLE,
    ))
    parts.append(stage_card(
        xs[1], y_row1, "2", "Floorplan, Macros & PDN",
        "RustROAD", "SINGLE PASS", TEAL,
        [
            "Die/core bounds & standard-cell rows",
            "Auto macro-place (SA + halo + cut-rows)",
            "Well-tap & endcap insertion (latch-up)",
            "Multi-VDD PDN rings, straps & via stacks",
        ],
        "Generates exact-i64 DBU physical canvas",
        COPPER,
    ))
    parts.append(stage_card(
        xs[2], y_row1, "3", "Place, CTS & Timing ECO",
        "RustROAD + RustSTA", "LOOP 1 · ×2–4", COPPER,
        [
            "Electrostatic global & legal placement",
            "Clock-tree synthesis (CTS) & buffering",
            "Incremental multi-corner STA (Arc<Lib>)",
            "In-memory resizer: DRV + setup + hold",
        ],
        "Loop 1: Place/CTS ↔ STA/Resizer (×2–4)",
        AMBER,
    ))

    # Row 2: Stages 4, 5, 6
    parts.append(stage_card(
        xs[0], y_row2, "4", "Routing & Antenna",
        "RustROAD", "LOOP 2 · MULTI-PASS", COPPER,
        [
            "Global congestion-aware track assignment",
            "Multi-pass rip-up & reroute detailed route",
            "Process-order antenna ratio verification",
            "Diode & metal layer-jumper local repair",
        ],
        "Loop 2: Rip-up/reroute ↔ close-antenna",
        CORAL,
    ))
    parts.append(stage_card(
        xs[1], y_row2, "5", "RCX, Signoff STA & IR/EM",
        "RustRCX + RustSTA + RustROAD", "LOOP 3 · ECO", COPPER,
        [
            "2.5D/3D parasitic extraction → IEEE SPEF",
            "Multi-corner STA: CPPR, SI/crosstalk, CCS",
            "VCD/SAIF activity-annotated power report",
            "Static & transient IR-drop + EM solver",
        ],
        "Loop 3: Post-route ECO if STA/IR fails",
        BLUE,
    ))
    parts.append(stage_card(
        xs[2], y_row2, "6", "GDSII & Signoff",
        "RustDRC · RustLVS · RustSim · Layout", "LOOP 4 · SIGNOFF", TEAL,
        [
            "DBU-exact GDSII, LEF & metal-fill export",
            "RustDRC (main/ant/LU) + RustLVS (ERC)",
            "RustSys LEC #2 (routed netlist vs RTL)",
            "RustSim SDF sim + RustLayout XOR/overlays",
        ],
        "Runs in parallel → manufacturability.json",
        TEAL,
    ))

    # Forward arrows Row 1: 1 -> 2 -> 3
    parts.append(f'<line x1="{xs[0] + card_w}" y1="{y_row1 + 102}" x2="{xs[1] - 4}" y2="{y_row1 + 102}" stroke="{TEAL}" stroke-width="2.6" marker-end="url(#f-teal)"/>')
    parts.append(f'<line x1="{xs[1] + card_w}" y1="{y_row1 + 102}" x2="{xs[2] - 4}" y2="{y_row1 + 102}" stroke="{TEAL}" stroke-width="2.6" marker-end="url(#f-teal)"/>')

    # Clean snake transition from Stage 3 (bottom) -> Stage 4 (top)
    s3_mid = xs[2] + card_w / 2
    s4_mid = xs[0] + card_w / 2
    parts.append(
        f'<path d="M{s3_mid:.1f} {y_row1 + card_h} V356 H{s4_mid:.1f} V{y_row2 - 5}" '
        f'fill="none" stroke="{TEAL}" stroke-width="2.6" stroke-linejoin="round" marker-end="url(#f-teal)"/>'
    )
    parts.append(pill(512, 344, 176, 22, "placed & timing-closed DEF", PANEL_WELL, TEAL, TEAL, 10))

    # Forward arrows Row 2: 4 -> 5 -> 6
    parts.append(f'<line x1="{xs[0] + card_w}" y1="{y_row2 + 102}" x2="{xs[1] - 4}" y2="{y_row2 + 102}" stroke="{TEAL}" stroke-width="2.6" marker-end="url(#f-teal)"/>')
    parts.append(f'<line x1="{xs[1] + card_w}" y1="{y_row2 + 102}" x2="{xs[2] - 4}" y2="{y_row2 + 102}" stroke="{TEAL}" stroke-width="2.6" marker-end="url(#f-teal)"/>')

    # Loop 1 self-feedback arc above Stage 3
    parts.append(
        f'<path d="M{xs[2] + 245} {y_row1} C{xs[2] + 245} {y_row1 - 24} {xs[2] + 95} {y_row1 - 24} {xs[2] + 95} {y_row1 - 3}" '
        f'fill="none" stroke="{COPPER}" stroke-width="2.2" stroke-dasharray="5 4" marker-end="url(#f-copper)"/>'
    )
    parts.append(txt(xs[2] + 170, y_row1 - 22, "STA ↔ In-Memory Resizer (×2–4)", 10, COPPER, weight=700, mono=True, anchor="middle"))

    # Loop 2 self-feedback arc below Stage 4
    parts.append(
        f'<path d="M{xs[0] + 250} {y_row2 + card_h} C{xs[0] + 250} {y_row2 + card_h + 26} {xs[0] + 94} {y_row2 + card_h + 26} {xs[0] + 94} {y_row2 + card_h + 4}" '
        f'fill="none" stroke="{COPPER}" stroke-width="2.2" stroke-dasharray="5 4" marker-end="url(#f-copper)"/>'
    )
    parts.append(txt(xs[0] + 172, y_row2 + card_h + 34, "Rip-up / Reroute ↔ Antenna Repair", 10, COPPER, weight=700, mono=True, anchor="middle"))

    # Loop 3 feedback arc: Stage 5 -> Stage 4 (post-route ECO reroute)
    parts.append(
        f'<path d="M{xs[1] + 92} {y_row2} C{xs[1] + 55} {y_row2 - 28} {xs[0] + card_w - 25} {y_row2 - 28} {xs[0] + card_w - 42} {y_row2 - 4}" '
        f'fill="none" stroke="{COPPER}" stroke-width="2" stroke-dasharray="5 4" marker-end="url(#f-copper)"/>'
    )
    parts.append(txt(xs[1] - 22, y_row2 - 26, "Post-route ECO", 9.8, COPPER, weight=700, mono=True, anchor="middle"))

    # Cross-stage VCD feedback arc: Stage 6 (RustSim VCD) -> Stage 5 (RustSTA Power & IR-drop)
    parts.append(
        f'<path d="M{xs[2] + 94} {y_row2 + card_h} C{xs[2] + 50} {y_row2 + card_h + 28} {xs[1] + card_w - 20} {y_row2 + card_h + 28} {xs[1] + card_w - 52} {y_row2 + card_h + 4}" '
        f'fill="none" stroke="{BLUE}" stroke-width="2.1" stroke-dasharray="5 4" marker-end="url(#f-blue)"/>'
    )
    parts.append(txt(xs[2] - 24, y_row2 + card_h + 34, "RustSim VCD → Power & IR-drop", 10, BLUE, weight=700, mono=True, anchor="middle"))

    # Loop 4 signoff feedback indicator on Stage 6 top
    parts.append(
        f'<path d="M{xs[2] + 245} {y_row2} C{xs[2] + 245} {y_row2 - 24} {xs[2] + 95} {y_row2 - 24} {xs[2] + 95} {y_row2 - 3}" '
        f'fill="none" stroke="{COPPER}" stroke-width="2" stroke-dasharray="5 4" marker-end="url(#f-copper)"/>'
    )
    parts.append(txt(xs[2] + 170, y_row2 - 22, "DRC/LVS overlays → fix & re-signoff", 9.8, COPPER, weight=700, mono=True, anchor="middle"))

    # Bottom Legend Bar (y=652..690)
    parts.append(f'<rect x="36" y="652" width="{W - 72}" height="38" rx="9" fill="{PANEL_WELL}" stroke="{BORDER}" stroke-width="1.2"/>')
    parts.append(f'<line x1="54" y1="671" x2="86" y2="671" stroke="{TEAL}" stroke-width="2.6" marker-end="url(#f-teal)"/>')
    parts.append(txt(94, 675, "Forward stage", 11, PAPER, weight=600))
    parts.append(f'<line x1="204" y1="671" x2="236" y2="671" stroke="{COPPER}" stroke-width="2.2" stroke-dasharray="5 4" marker-end="url(#f-copper)"/>')
    parts.append(txt(244, 675, "Iterative closure loop (repeats until clean)", 11, PAPER, weight=600))
    parts.append(f'<line x1="504" y1="671" x2="536" y2="671" stroke="{BLUE}" stroke-width="2.2" stroke-dasharray="5 4" marker-end="url(#f-blue)"/>')
    parts.append(txt(544, 675, "VCD → Power/IR feedback", 11, PAPER, weight=600))
    parts.append(txt(1148, 675, "Repeats: LEC (×2) · STA (×4–6) · Route/Ant", 10.4, TEAL, weight=700, mono=True, anchor="end"))

    return wrap_svg(
        W,
        H,
        "\n".join(parts),
        "RustEDA RTL-to-GDS Flow and Iterative Closure Loops",
        "Six-stage flowchart of RustEDA's zero-Python RTL-to-GDS pipeline showing which module owns each stage and highlighting the four iterative loops: pre-route STA/resizer ECOs, detailed routing and antenna closure, post-route RCX/STA/IR ECOs, and parallel signoff with VCD feedback.",
    )


def main() -> None:
    ASSETS.mkdir(parents=True, exist_ok=True)
    outputs = {
        ASSETS / "rusteda-ecosystem.svg": build_ecosystem_svg(),
        ASSETS / "rusteda-amdahl-breakdown.svg": build_amdahl_svg(),
        ASSETS / "rusteda-rtl2gds-flow.svg": build_flow_svg(),
    }
    for path, content in outputs.items():
        path.write_text(content)
        print(f"Wrote {path.relative_to(ROOT)} ({len(content):,} bytes)")


if __name__ == "__main__":
    main()
