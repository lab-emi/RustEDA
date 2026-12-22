---
title: Signal Forge v2 Visual Identity
description: Unified Signal Forge v2 icon marks, color tokens, wordmarks, and 1200x400 animated banners across RustEDA, the engines and shared foundation, and RustEDA Studio.
---

# Signal Forge v2 visual identity

Every RustEDA repository — the suite, **all thirteen** core engine/foundation submodules, and RustEDA Studio (`15` brand families total) — shares one precision IC die architecture, palette, typography, and animation contract.

## Mark geometry

Each `256 × 256` emblem places a distinct hardware glyph inside a chamfered Pin-1 silicon package with copper input leads on the left and mint output leads on the right:

| Product | Mark | Hardware symbol | Category tag |
| --- | --- | --- | --- |
| **RustEDA** | ![RustEDA mark](assets/rusteda-logo.svg){ width="40" } | Closed-loop silicon forge core | `RTL → GDS` |
| **RustSys** | ![RustSys mark](../modules/RustSys/docs/assets/rustsys-logo.svg){ width="40" } | Logic gate with formal proof check | `SYNTHESIS` |
| **RustSTA** | ![RustSTA mark](../modules/RustSTA/docs/assets/ruststa-logo.svg){ width="40" } | Clock launch edge, slew ramp &amp; capture deadline | `TIMING` |
| **RustROAD** | ![RustROAD mark](../modules/RustROAD/docs/assets/rustroad-logo.svg){ width="40" } | Orthogonal multi-layer metal tracks &amp; vias | `PHYSICAL` |
| **RustRCX** | ![RustRCX mark](../modules/RustRCX/docs/assets/rustrcx-logo.svg){ width="40" } | Multi-layer metal bars, coupling capacitor &amp; sheet-resistance trace | `EXTRACTION` |
| **RustEMS** | ![RustEMS mark](../modules/RustEMS/docs/assets/rustems-logo.svg){ width="40" } | Planar octagonal RF spiral coil, concentric field waves &amp; S-parameter gradient arc | `EM SOLVER` |
| **RustSchem** | ![RustSchem mark](../modules/RustSchem/docs/assets/rustschem-logo.svg){ width="40" } | Differential pair gate/wire topology &amp; Paper &amp; Ink waveform badge | `SCHEMATIC` |
| **RustLayout** | ![RustLayout mark](../modules/RustLayout/docs/assets/rustlayout-logo.svg){ width="40" } | Overlapping stippled GDS masks &amp; optical zoom reticle | `LAYOUT / EDITOR` |
| **RustSRAM** | ![RustSRAM mark](../modules/RustSRAM/docs/assets/rustsram-logo.svg){ width="40" } | 6T bitcell array, wordline decoder rail &amp; differential sense amp | `SRAM COMPILER` |
| **RustSpice** | ![RustSpice mark](../modules/RustSpice/docs/assets/rustspice-logo.svg){ width="40" } | Step excitation, transient wave &amp; adjoint tangent | `SPICE + AD` |
| **RustDRC** | ![RustDRC mark](../modules/RustDRC/docs/assets/rustdrc-logo.svg){ width="40" } | Parallel mask bars, exact-DBU spacing caliper &amp; verified check shield | `DRC / ANTENNA` |
| **RustLVS** | ![RustLVS mark](../modules/RustLVS/docs/assets/rustlvs-logo.svg){ width="40" } | Balanced bipartite layout-vs-schematic comparison bridge &amp; equivalence lock | `LVS / ERC` |
| **RustSim** | ![RustSim mark](../modules/RustSim/docs/assets/rustsim-logo.svg){ width="40" } | Multi-channel clock, 4-state bus envelope &amp; SDF delayed output edge | `SIMULATION` |
| **RustEDA Common** | ![RustEDA Common mark](../modules/RustEDA-Common/docs/assets/rusteda-common-logo.svg){ width="40" } | Isometric arena, mmap &amp; compute planes | `FOUNDATION` |
| **RustEDA Studio** | ![RustEDA Studio mark](../apps/docs/assets/rusteda-studio-logo.svg){ width="40" } | Split die viewport &amp; cross-probed path | `WORKBENCH` |

## Color tokens

| Token | Hex | Role |
| --- | --- | --- |
| Ink | `#0B121B` | Primary canvas &amp; die substrate |
| Panel | `#121D2A` | Elevated stage cards |
| Border | `#273C4F` | Hairline bezels &amp; inactive traces |
| Paper | `#F5F2EA` | Primary text &amp; die symbols |
| Copper | `#F08A4B` | Inputs, actions &amp; `Rust` prefix |
| Mint | `#4ADBC0` | Verified outputs, active paths &amp; feedback |
| Slate | `#9EB1C0` | Secondary metadata |

## Wordmarks, Animated Banners & Technical Diagrams

- **Wordmarks** use a `760 × 176` dark-bezel card with `width="360"` (no HTML `height` attribute) so GitHub renders them crisply across light and dark themes.
- **Banners** use a `1200 × 400` (3:1) Signal Forge v2 canvas with an 8.4-second loop (`84` frames × `100 ms`, `< 750 KB` GIF) paired with a matching `1200 × 400` SVG poster via `<picture>` + `prefers-reduced-motion: reduce`.
- **Technical Diagrams** (`rusteda-ecosystem.svg`, `rusteda-amdahl-breakdown.svg`, `rusteda-rtl2gds-flow.svg`) are generated reproducibly by [`scripts/generate_diagrams.py`](../scripts/generate_diagrams.py) from receipt-backed metrics.

To regenerate the assets offline, run these commands.

```sh
python3 scripts/generate_brand.py
python3 scripts/generate_diagrams.py
rsvg-convert docs/assets/rusteda-preview.svg -o docs/assets/rusteda-og-card.png
```

All marks, wordmarks, banners, and diagrams are original vector artwork licensed under Apache-2.0. Product names and marks do not imply affiliation with any external tool, foundry, or benchmark design.
