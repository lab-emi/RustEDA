---
title: RustEDA — Clean-Room Pure-Rust Open-Source RTL-to-GDS & EDA Suite
description: Complete 11-module pure-Rust open-source ASIC and EDA suite (OpenROAD, LibreLane, Yosys, OpenSTA, Magic, KLayout, Netgen, ngspice, OpenRAM, Icarus Verilog alternative) delivering 3.55x-8.39x faster RTL-to-GDS across IHP SG13G2, SKY130A, and GF180MCU D with zero Python.
hide:
  - toc
  - navigation
---

<div class="eda-home" markdown>

<p class="eda-eyebrow">CLEAN-ROOM · ZERO PYTHON · 11 MODULAR RUST ENGINES</p>

# From SystemVerilog to verified silicon, at native Rust speed.

<p class="eda-lead">A complete, deterministic, AI-agent-native open-source RTL-to-GDS suite written from scratch in Rust — delivering <strong>3.55×–8.39× faster chip flows</strong> across <strong>IHP SG13G2</strong>, <strong>SKY130A</strong>, and <strong>GF180MCU D</strong> with zero Python at runtime and 0 false negatives across 9 external referees.</p>

[Start building](development.md){ .md-button .md-button--primary }
[vs OpenROAD / LibreLane](comparisons.md){ .md-button }
[Three-PDK benchmarks](benchmarks/ibex-three-pdk.md){ .md-button }
[Explore all 11 modules](modules.md){ .md-button }

<div class="eda-metrics">
  <div>
    <strong>7.95× / 8.39×</strong>
    <span>Faster RTL-to-GDS vs LibreLane 3.0.17 on Ibex &amp; PicoRV32 (IHP SG13G2 · up to 4.8× less RAM)</span>
  </div>
  <div>
    <strong>3.55×</strong>
    <span>Clean single-binary SKY130A Ibex (499.6 vs 1,771.8 s · 631 MiB RSS · 0/0 DRC · 0 DRV)</span>
  </div>
  <div>
    <strong>11 Engines · 0 Python</strong>
    <span>Full native stack: RustSys, RustSTA, RustROAD, RustRCX, RustDRC, RustLVS, RustSim, RustSRAM, RustSpice, RustLayout</span>
  </div>
  <div>
    <strong>0 False Negatives</strong>
    <span>Audited live across 9 black-box referees (KLayout, Magic, Netgen, OpenSTA ≤ 0.30 ps, Yosys+ABC, Verilator, iverilog, ngspice)</span>
  </div>
</div>

## The RustEDA Ecosystem

Every RustEDA module runs **standalone** over standard EDA file formats (`SV-2017`, `Verilog`, `Liberty`, `SDC`, `LEF/DEF`, `SPEF`, `SDF`, `SPICE/CDL`, `VCD/SAIF`, `GDSII`, `OASIS`) or **end-to-end** through the zero-Python `rusteda flow run` DAG:

![Complete RustEDA ecosystem architecture map covering RustEDA CLI/Flow, RustEDA Studio, all 10 engine submodules, and RustEDA-Common](assets/rusteda-ecosystem.svg)

## Beating Amdahl's Law: Stage-by-Stage RTL-to-GDS Breakdown

Optimizing synthesis alone (`40×` faster) gives just **`1.04×`** end-to-end speedup because routing (`75.3%` of LibreLane's GDS time) and legacy external DRC/LVS signoff (`52.7%` of RustEDA's wall time before native `RustDRC`/`RustLVS`) dominate wall clock. RustEDA eliminates every serial bottleneck across the full pipeline:

![Amdahl's Law RTL-to-GDS stage-by-stage wall-clock breakdown comparing LibreLane 3.0.17 and RustEDA on Ibex IHP SG13G2 plus multi-PDK speedups](assets/rusteda-amdahl-breakdown.svg)

| Benchmark (RustEDA / LibreLane 3.0.17) | RTL to GDS (s) | Speedup | Area &amp; Power | SS Fmax (MHz) | Signoff Outcome |
| --- | ---: | ---: | --- | ---: | --- |
| **Ibex + 2 SRAMs** (IHP SG13G2, 3-block) | **219.6** / 1,745.5 | **7.95×** (`3.27×` signoff) | −9.1% area · −20.0% VCD | **43.42** / 24.86 | **9/9 PASS** (LL fails timing) |
| **Ibex + 2 OpenRAMs** (SKY130A, single binary, 3-block) | **499.6** / 1,771.8 | **3.55×** (`631 MiB` RSS) | −1.4% area · −35.3% vec. | **23.82** / 17.21 | **0/0 DRC · 0/0/0 DRV** (vs 3,035/381/64) · 14/13 ant. |
| **Ibex + 1 SRAM + fill** (GF180MCU D, 3-block) | **591.3** / 885.6 | **1.50×** (`1.53×` pub.) | −3.0% area · −3.3% VCD | **10.91** / 10.75 | **0/0 ant.** · LVS/Sim/ABC PASS · 1 vs 3 density |
| **`picorv32_top`** (IHP SG13G2, 50 ns) | **172.6** / 1,447.5 | **8.39×** (`4.1×` less RAM) | −21.8% power | **46.03** / 38.77 | **8/8 PASS** |
| **`aes_core`** (IHP SG13G2, 50 ns) | **291.6** / 1,931.3 | **6.62×** (`3.6×` less RAM) | −3.0% area · −11.8% WL | **64.12** / 37.63 | **8/8 PASS** |
| **`sha256_core`** (IHP SG13G2 / SKY130A) | **114.0** / 615.7<br>**249.5** / 397.0 | **5.40×**<br>**1.59×** | `4.8×` less RAM (IHP)<br>−16.9% power (SKY130) | **65.07** / 46.79<br>**37.03** / 33.01 | **8/8 PASS** (IHP)<br>**0/0 DRC**, LVS/ABC PASS (SKY130) |

[Phase 10 Pure-Rust Campaign →](benchmarks/phase10-pure-rust-campaign.md) ·
[Three-PDK Ibex Receipts →](benchmarks/ibex-three-pdk.md) ·
[Multi-Design Generalization →](benchmarks/multi-design.md) ·
[Tight-Clock Fmax →](benchmarks/tight-clock-fmax.md) ·
[Standalone Engine Benchmarks →](benchmarks.md)

## How the RTL-to-GDS Flow Works (Stages &amp; Iterative Loops)

Real silicon closure iterates across four tight feedback loops — pre-route `Place/CTS ↔ STA/Resizer` (`2–4×`), multi-pass `Detailed Route ↔ Antenna Repair`, post-route `RCX → STA/Power/IR ↔ ECO`, and parallel signoff (`LEC ×2`, `RustSim VCD → Power/IR`, `RustDRC`/`RustLVS` overlays):

![Six-stage RustEDA RTL-to-GDS flowchart showing owning modules and all four iterative closure loops](assets/rusteda-rtl2gds-flow.svg)

[Run a zero-Python flow →](flows.md) · [Tool-by-Tool Comparison Matrix →](comparisons.md) · [FAQ →](faq.md)

## All 11 Modular Rust Submodules + Flow &amp; Studio

<div class="grid cards" markdown>

- ![RustSys](modules/rustsys/assets/rustsys-logo.svg){ width="44" } **RustSys**

    33.8–47.4× faster synthesis (`6.6×` less RAM), native SV-2017 (`0` `sv2v`), `rustsys lint` (`33/33`), `--infer-sram`, and SAT/IC3 `rustsys lec` (`24/24` + `44/44` mutants).

    [Explore RustSys →](modules/rustsys/index.md)

- ![RustSim](modules/rustsim/assets/rustsim-logo.svg){ width="44" } **RustSim**

    1.58–2.41× faster 4-state Verilog &amp; IEEE 1497 SDF simulator vs `iverilog`/`vvp` (`8,257/8,257` cycles × 3 PDKs, `14/14` SDF mutants, `O(1)` VCD → `RustSTA`).

    [Explore RustSim →](modules/rustsim/index.md)

- ![RustROAD](modules/rustroad/assets/rustroad-logo.svg){ width="44" } **RustROAD**

    Auto `macro-place`, multi-VDD `pdn`, placement, CTS, in-memory `resize`, `7.8×` routing, antenna, IR-drop/EM, `159×` GDSII &amp; `106k–526k` scale in `≤ 541 MiB`.

    [Explore RustROAD →](modules/rustroad/index.md)

- ![RustSRAM](modules/rustsram/assets/rustsram-logo.svg){ width="44" } **RustSRAM**

    3-PDK self-sufficient memory compiler (`0` legacy calls): **94/94 1P** &amp; **58/58 2P** wins vs IHP prebuilt macros (`0` losses), `8192×32` banked mux-8 &amp; `--infer-sram`.

    [Explore RustSRAM →](modules/rustsram/index.md)

- ![RustSTA](modules/ruststa/assets/ruststa-logo.svg){ width="44" } **RustSTA**

    2.0× faster multi-corner STA (`≤ 0.27 ps` OpenSTA parity, 13–30% less RAM), Exact CPPR, generated clocks, SI/crosstalk, CCS, VCD/SAIF power &amp; `Arc<TimingLib>`.

    [Explore RustSTA →](modules/ruststa/index.md)

- ![RustRCX](modules/rustrcx/assets/rustrcx-logo.svg){ width="44" } **RustRCX**

    18–229× faster stdcell RCX vs Magic/KPEX, `41.2 ms` 53k-wire DEF, `0.388 s` hier. 30.8k-FET SRAM, native `3d-fd`/`3d-bem`, 2D FVM &amp; TICER.

    [Explore RustRCX →](modules/rustrcx/index.md)

- ![RustSpice](modules/rustspice/assets/rustspice-logo.svg){ width="44" } **RustSpice**

    1.47–11.5× faster vs ngspice-47 (`69/69`, `0` losses), `22/22` live 3-PDK OpenVAF OSDI (`≤ 0.089%`, `1.7–6.1×`), `874/874` PASS, adjoints, **672 GFLOP/s** Metal Ozaki-II FP64 & **1.56M corners/s** Metal DF64 batch DC.

    [Explore RustSpice →](modules/rustspice/index.md)

- ![RustDRC](modules/rustdrc/assets/rustdrc-logo.svg){ width="44" } **RustDRC**

    Hierarchical + Hilbert halo-tiled 3-PDK DRC, `109–229×` process-order antenna, exact-`u64` CPU/Metal density & latch-up (`108/108` mutants, `0` FN vs KLayout/Magic, `.lyrdb` export).

    [Explore RustDRC →](modules/rustdrc/index.md)

- ![RustLVS](modules/rustlvs/assets/rustlvs-logo.svg){ width="44" } **RustLVS**

    4.38× faster hierarchical device-level LVS & ERC vs Netgen 1.5.330 (`30/30` parity, `60/60` mutants, in-process `RustRCX` GDS LVS, Metal 1-WL large-graph refinement, DBU overlays).

    [Explore RustLVS →](modules/rustlvs/index.md)

- ![RustLayout](modules/rustlayout/assets/rustlayout-logo.svg){ width="44" } **RustLayout**

    Pure-Rust `wgpu` + Rayon CPU GDSII/OASIS viewer (`120–400+ FPS` GPU, `69 ms` cold CPU render), `0.048 ms` `.rlay` cache, `20/20` exact-DBU XOR & DRC/LVS/IR overlays.

    [Explore RustLayout →](modules/rustlayout/index.md)

- ![RustEDA](assets/rusteda-logo.svg){ width="44" } **RustEDA Flow**

    Zero-Python declarative `rusteda.design.v1` executor (`flow schema`, `steps`, `init-config`, `status`), unified `--device auto` propagation, `--base-rev` locking & `manufacturability.json`.

    [Run a flow →](flows.md)

- ![RustEDA Studio](workbench/assets/rusteda-studio-logo.svg){ width="44" } **RustEDA Studio**

    Zero-daemon hierarchy, timing cone & RTL cross-probing synced live over mmap `.rbin` snapshots with CLI/agent selection handles.

    [Open Studio →](workbench/index.md)

- ![RustEDA Common](modules/rusteda-common/assets/rusteda-common-logo.svg){ width="44" } **RustEDA Common**

    Pinned five-crate foundation: arenas, strict tri-PDK parsers, daemonless mmap workspaces, zero-dependency Metal/CUDA kernels & 6D `--device auto` scheduler with guaranteed CPU fallback.

    [Explore Foundation →](modules/rusteda-common/index.md)

</div>

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="assets/rusteda-banner.svg">
  <img src="assets/rusteda-banner.gif" alt="RustEDA native RTL-to-GDS pipeline: RTL and disk workspace feeding RustSys, RustROAD, and RustSTA to emit verified GDS and structured receipts" width="1200">
</picture>

## Interactive Amdahl's Law Calculator

Explore how tool time fraction ($f$) and aggregate speedup ($s$) determine real human-or-agent iteration speedup ($S_{\text{total}} = \frac{1}{(1 - f) + f / s}$):

<div class="eda-amdahl" role="group" aria-label="Illustrative Amdahl's law calculator">
  <label for="tool-fraction">Time spent in accelerated EDA stages <output id="fraction-value">85%</output></label>
  <input id="tool-fraction" type="range" min="0" max="99" step="1" value="85">
  <label for="tool-speedup">Aggregate tool speedup <output id="tool-value">8×</output></label>
  <input id="tool-speedup" type="range" min="1" max="50" step="1" value="8">
  <p><output id="iteration-speedup" aria-live="polite">3.90×</output> illustrative end-to-end iteration speedup</p>
  <small>1 / ((1 − f) + f / s). Illustrative model; see the measured Ibex stage breakdown above for receipt-backed numbers.</small>
</div>

[Measurement scope &amp; historical campaigns](benchmarks.md#measurement-scope) ·
[Qualification &amp; known limits](verification.md) ·
[Signal Forge v2 brand system](brand.md) ·
[LLM Index (`llms.txt`)](llms.txt)

</div>
