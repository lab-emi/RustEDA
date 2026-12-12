---
title: RustEDA — Clean-Room Pure-Rust Open-Source RTL-to-GDS, Analog/RF & Mixed-Signal EDA Suite
description: Complete 13-module pure-Rust open-source ASIC, RF/EM and mixed-signal EDA suite delivering 21.8x–29.1x same-host Apple M6 E2E speedup (8.8–19.7 s, 0% GPU / 100% CPU) vs native OpenROAD 26Q4 + Yosys + OpenSTA + KLayout + Magic + Netgen, plus end-to-end RustSchem + rusteda-ams + RustLayout mixed-signal flows across IHP SG13G2, SKY130A, and GF180MCU D.
hide:
  - toc
  - navigation
---

<div class="eda-home" markdown>

<p class="eda-eyebrow">CLEAN-ROOM · ZERO PYTHON · 13 MODULAR RUST ENGINES · DIGITAL + MIXED-SIGNAL · APPLE M6 VERIFIED</p>

# From SystemVerilog &amp; schematics to verified silicon, at native Rust speed.

<p class="eda-lead">A complete, deterministic, AI-agent-native open-source RTL-to-GDS, analog/RF, and mixed-signal EDA suite written from scratch in Rust — delivering <strong>21.8×–29.1× same-host digital E2E speedup</strong> (<strong>8.83–19.72 s</strong> vs. <strong>238.5–521.7 s</strong> for native Apple Silicon <code>OpenROAD 26Q4</code> + <code>Yosys 0.71</code> + <code>OpenSTA 3.2.0</code> + <code>KLayout 0.30</code> + <code>Magic 8.3</code> + <code>Netgen 1.5</code> on the exact same Apple M6 12-core Mac, <strong>0% GPU / 100% CPU</strong>, zero Python, <strong>14/14 PASS</strong>) and a verified <strong>20/20-gate mixed-signal flow</strong> uniting <code>RustSchem</code> v2, lock-step <code>rusteda-ams</code> SPICE+HDL co-simulation, Tier 0–3 virtual analog abstracts, and custom 3-PDK layout in <code>RustLayout</code> across <strong>IHP SG13G2</strong>, <strong>SKY130A</strong>, and <strong>GF180MCU D</strong>.</p>

[Start building](development.md){ .md-button .md-button--primary }
[Mixed-Signal Flow](mixed-signal.md){ .md-button }
[vs OpenROAD / LibreLane](comparisons.md){ .md-button }
[Apple M6 Benchmarks](benchmarks/multi-design.md){ .md-button }
[Explore all 13 modules](modules.md){ .md-button }

<div class="eda-metrics">
  <div>
    <strong>21.8×–29.1×</strong>
    <span>Same-host Apple M6 (12T) E2E speedup vs. native OpenROAD 26Q4 stack (8.8–19.7 s · 0% GPU / 100% CPU · 14/14 PASS)</span>
  </div>
  <div>
    <strong>14.3×–42.3×</strong>
    <span>Same-host RustROAD route+antenna vs. OpenROAD 26Q4 · 28.5×–57.9× RustDRC vs. KLayout deep / Magic</span>
  </div>
  <div>
    <strong>+8.8%–+39.0% Fmax</strong>
    <span>Higher SS/TT Fmax &amp; 0/0/0 DRVs (vs. 1,807 &amp; 3,040 DRVs in OpenROAD) · 1.14×–1.56× lower peak RSS</span>
  </div>
  <div>
    <strong>0% GPU E2E · Metal Kernels</strong>
    <span>E2E flow is 100% CPU (auto ≡ cpu SHA-256); Metal GPU accelerates Ozaki-II 672 GFLOP/s, 250k IR 3.3×, 3D RCX 2.0× &amp; 400 FPS layout</span>
  </div>
</div>

## The RustEDA Ecosystem

Every RustEDA module runs **standalone** over standard EDA file formats (`SV-2017`, `Verilog`, `Liberty`, `SDC`, `LEF/DEF`, `SPEF`, `SDF`, `SPICE/CDL`, `VCD/SAIF`, `GDSII`, `OASIS`) or **end-to-end** through the zero-Python `rusteda flow run` DAG:

![Complete RustEDA ecosystem architecture map covering RustEDA CLI/Flow, RustEDA Studio, all 10 engine submodules, and RustEDA-Common with Apple M6 benchmarks and CPU vs Metal GPU tags](assets/rusteda-ecosystem.svg)

## Beating Amdahl's Law on the Exact Same Apple M6 Host

On `ihp_aes_core` (`521.67 s` native M6 open-source stack), **detailed routing (`253.1 s`, `48.5%`)** and **KLayout DRC + Antenna + LVS (`243.6 s`, `46.7%`)** account for **`95.2%`** of total wall-clock time, while synthesis is just `0.75%`. Accelerating synthesis alone gives `1.01×`; accelerating RTL→GDS without native signoff hits an Amdahl wall at `1.92×`. Rebuilding **every stage** in pure Rust achieves **`26.5×` end-to-end (`19.72 s`, `0% GPU`)**:

![Same-host Apple M6 Amdahl's Law breakdown on ihp_aes_core: 521.67 s native OpenROAD 26Q4 + Yosys + OpenSTA + KLayout + Netgen vs 19.72 s RustEDA (26.5x E2E, 0% GPU), stage zoom-in, Amdahl proof, and all four 21.8x–29.1x same-host multi-design speedups](assets/rusteda-amdahl-breakdown.svg)

### Same-Host Apple M6 Multi-Design Campaign (`12T` · `0% GPU / 100% CPU`)

All four cores ran sequentially on the **exact same Apple M6 Mac** (`12` cores, `32 GiB` UMA, `macOS 27.2.1 arm64`) on identical RTL, PDK/SCL (`sg13g2_stdcell` & `sky130_fd_sc_hd`), die/core area, and `50.0 ns` clock — with zero Python overhead on either stack and exact LibreLane 3.0.17 PDN, dynamic `PL_TARGET_DENSITY = util + 0.10`, and RCX rules ([full report & honest QoR trade-offs](benchmarks/multi-design.md)):

| Target (`PDK` / `SCL`) | Native M6 Open-Source E2E (GDS) | RustEDA M6 12T E2E (GDS) | **Same-Host Speedup (E2E / GDS)** | Peak RSS (RustEDA / OSS) | Compute / GPU | QoR & Signoff Audit (Same OpenSTA 3.2.0) |
| --- | ---: | ---: | ---: | ---: | :---: | --- |
| **`ihp_picorv32_top`** (`ihp-sg13g2`) | `450.64 s` (`264.09 s`) | **`15.47 s`** (`9.79 s`) | **`29.1×`** / **`27.0×`** | **`2,299`** / `3,108 MiB` (`1.35×`) | **0% GPU (CPU)** | **`+22.7%`** SS 1.08V / **`+37.3%`** TT Fmax · **`0/0/0` DRVs** vs `1,807/0/1` · `0/0` KL DRC/Ant |
| **`ihp_sha256_core`** (`ihp-sg13g2`) | `238.51 s` (`118.75 s`) | **`8.83 s`** (`5.81 s`) | **`27.0×`** / **`20.4×`** | **`1,441`** / `2,088 MiB` (`1.45×`) | **0% GPU (CPU)** | **`−3.8%` WL** · **`+8.8%`** SS 1.35V / TT Fmax · **`0/0/0` DRVs** · **`0`** vs `42` KL Ant |
| **`ihp_aes_core`** (`ihp-sg13g2`) | `521.67 s` (`262.30 s`) | **`19.72 s`** (`12.44 s`) | **`26.5×`** / **`21.1×`** | **`2,631`** / `3,006 MiB` (`1.14×`) | **0% GPU (CPU)** | **`+37.9%`** SS 1.35V / **`+39.0%`** TT Fmax · **`0`** vs `172` KL Ant · `4.0×` synth |
| **`sky130_sha256_core`** (`sky130A`) | `264.19 s` (`148.52 s`) | **`12.14 s`** (`8.64 s`) | **`21.8×`** / **`17.2×`** | **`1,133`** / `1,768 MiB` (`1.56×`) | **0% GPU (CPU)** | **`+34.8%`** SS Fmax · **`0/0/0` DRVs** vs `3,040/194/0` · lower TT power · `0/0` Magic |

[Same-Host Multi-Design Report →](benchmarks/multi-design.md) ·
[Phase 10 Pure-Rust Campaign →](benchmarks/phase10-pure-rust-campaign.md) ·
[Full Apple M6 Benchmarks & GPU Matrix →](benchmarks.md)

## How the RTL-to-GDS Flow Works (Stages & Iterative Loops)

Real silicon closure iterates across four tight feedback loops — pre-route `Place/CTS ↔ STA/Resizer` (`2–4×`), multi-pass `Detailed Route ↔ Antenna Repair`, post-route `RCX → STA/Power/IR ↔ ECO`, and parallel signoff (`LEC ×2`, `RustSim VCD → Power/IR`, `RustDRC`/`RustLVS` overlays):

![Six-stage RustEDA RTL-to-GDS flowchart showing owning modules and all four iterative closure loops](assets/rusteda-rtl2gds-flow.svg)

[Run a zero-Python flow →](flows.md) · [Mixed-Signal Analog + Digital Flow →](mixed-signal.md) · [Tool-by-Tool Comparison Matrix →](comparisons.md) · [FAQ →](faq.md)

## All 13 Modular Rust Submodules + Flow, `rusteda-ams` &amp; Studio

<div class="grid cards" markdown>

- ![RustSchem](modules/rustschem/assets/rustschem-logo.svg){ width="44" } **RustSchem** *(CPU CLI/plot · Metal `wgpu` canvas)*

    Analog/RF &amp; mixed-signal v2 schematic capture: Paper &amp; Ink SVG/PDF/4K PNG (`10.3 ms` CPU), `1.29 ms` P50 @ 25k devices (Metal), Razavi auto-layout (`8.09 ms`), live RTL (`112 ms` sync) &amp; Verilog-A/OSDI import, `RustSpice`/`RustEMS`/`rusteda-ams` co-sim &amp; 7-mode/Mixed Plot.

    [Explore RustSchem →](modules/rustschem/index.md)

- ![RustSys](modules/rustsys/assets/rustsys-logo.svg){ width="44" } **RustSys** *(CPU · opt-in Metal cut-map)*

    **1.03×–4.00×** vs native Yosys 0.71+ABC (`0.47–0.98 s` on Apple M6), native SV-2017 (`0` `sv2v`), `rustsys lint` (`33/33`), `--infer-sram`, and SAT/IC3 `rustsys lec` (`24/24` + `44/44` mutants).

    [Explore RustSys →](modules/rustsys/index.md)

- ![RustSim](modules/rustsim/assets/rustsim-logo.svg){ width="44" } **RustSim** *(CPU · 0% GPU)*

    **1.58×–2.41×** faster 4-state Verilog &amp; IEEE 1497 SDF simulator vs `iverilog`/`vvp` (`8,257/8,257` cycles × 3 PDKs, `14/14` SDF mutants, `O(1)` VCD → `RustSTA`).

    [Explore RustSim →](modules/rustsim/index.md)

- ![RustROAD](modules/rustroad/assets/rustroad-logo.svg){ width="44" } **RustROAD** *(CPU PnR · Metal `ir-drop ≥250k`)*

    **14.3×–42.3×** faster route+antenna vs native OpenROAD 26Q4 (`3.08–7.51 s`), **`217×`** vs Magic GDS, auto `macro-place`, multi-VDD `pdn`, **`3.30×`** Metal 250k-node IR-drop (`92.7 ms`), &amp; `106k–526k` scale in `≤ 541 MiB`.

    [Explore RustROAD →](modules/rustroad/index.md)

- ![RustSRAM](modules/rustsram/assets/rustsram-logo.svg){ width="44" } **RustSRAM** *(CPU · 0% GPU)*

    3-PDK self-sufficient memory compiler (`0` legacy calls): **94/94 1P** &amp; **58/58 2P** wins vs IHP prebuilt macros (`0` losses), `8192×32` banked mux-8 &amp; `--infer-sram`.

    [Explore RustSRAM →](modules/rustsram/index.md)

- ![RustSTA](modules/ruststa/assets/ruststa-logo.svg){ width="44" } **RustSTA** *(CPU E2E · Metal 722k kernel)*

    **1.70×–2.30×** faster 3-corner signoff (`1.22–3.30 s` vs `3× OpenSTA 3.2.0`), **`≤ 0.30 ps` / `≤ 0.02%`** Fmax parity, Exact CPPR, generated clocks, SI/crosstalk, CCS, VCD/SAIF power &amp; `Arc<TimingLib>`.

    [Explore RustSTA →](modules/ruststa/index.md)

- ![RustRCX](modules/rustrcx/assets/rustrcx-logo.svg){ width="44" } **RustRCX** *(CPU 2.5D · Metal `3d-fd`/`3d-bem`)*

    **18×–229×** faster stdcell RCX vs Magic/KPEX, `41.2 ms` 53k-wire DEF, `0.388 s` hier. 30.8k-FET SRAM, native Metal `3d-fd` (`2.0×`) &amp; `3d-bem` (`1.42×`), 2D FVM &amp; TICER.

    [Explore RustRCX →](modules/rustrcx/index.md)

- ![RustEMS](modules/rustems/assets/rustems-logo.svg){ width="44" } **RustEMS (v0.2)** *(CPU sweeps/`pFFT` · Metal batched LU `3.39×`)*

    **78–293 ms** 3D thick-metal RFIC PEEC (**755×–7,175×** vs 3D AWS Palace O2, `0.69%–1.23%` Q / `-0.47%` SRF), `0.16°–1.69°` RWG-MPIE phase, `12k`-unk 16-port `pFFT` (`9.4 s`), `11/11` Hamiltonian VF, **28 GHz SiGe LNA (`|ΔS21| = 0.106 dB`)** &amp; **KiCad BPF (`0.034 dB`) RSI**.

    [Explore RustEMS →](modules/rustems/index.md)

- ![RustSpice](modules/rustspice/assets/rustspice-logo.svg){ width="44" } **RustSpice** *(CPU SPICE · Metal Ozaki/Batch)*

    **1.47×–11.5×** faster CPU vs `ngspice-47` (`69/69`, `0` losses), `22/22` live 3-PDK OpenVAF OSDI (`≤ 0.089%`, `1.71×–6.05×`), `874/874` PASS, adjoints, **672 GFLOP/s** Metal Ozaki-II FP64 &amp; **1.56M corners/s** Metal DF64 batch DC.

    [Explore RustSpice →](modules/rustspice/index.md)

- ![RustDRC](modules/rustdrc/assets/rustdrc-logo.svg){ width="44" } **RustDRC** *(CPU DRC · Metal density)*

    **28.5×–35.7×** faster vs KLayout deep &amp; **57.9×** vs Magic (`1.84–6.21 s`, fused `--suite-out`), `109×–229×` process-order antenna, exact-`u64` density &amp; latch-up (`108/108` mutants, `0` FN).

    [Explore RustDRC →](modules/rustdrc/index.md)

- ![RustLVS](modules/rustlvs/assets/rustlvs-logo.svg){ width="44" } **RustLVS** *(CPU hier. · Metal flat 1-WL)*

    **6.6×–9.9×** faster full-chip 88k–190k-FET GDS LVS (`2.44–6.72 s`) vs KLayout deep ext + Netgen, `4.38×` vs Netgen on SRAM (`30/30` parity, `60/60` mutants, SKY130 parallel-finger PASS, DBU overlays).

    [Explore RustLVS →](modules/rustlvs/index.md)

- ![RustLayout](modules/rustlayout/assets/rustlayout-logo.svg){ width="44" } **RustLayout** *(Metal `wgpu` · CPU CLI/edit/XOR)*

    Pure-Rust `wgpu` + Rayon CPU GDSII/OASIS viewer (**120–400+ FPS** Metal GPU, `69.2 ms` CPU render), editable `.rlayout` custom analog/RF workbench (3-PDK DRC-0 PCells, SDL/ECO, A* router, Tier 2 LEF), `0.048 ms` `.rlay` cache, `20/20` exact-DBU XOR &amp; `rusteda.focus.v1`.

    [Explore RustLayout →](modules/rustlayout/index.md)

- ![RustEDA](assets/rusteda-logo.svg){ width="44" } **RustEDA Flow &amp; `rusteda-ams`** *(CPU · 0% GPU)*

    Zero-Python declarative `rusteda.design.v1` executor, Tier 0–3 Virtual Abstracts &amp; `rusteda sync`, lock-step `RustSpice`+`RustSim` mixed-signal co-simulation (`20/20` gates, `4 fs` crossing), `--base-rev` locking &amp; `manufacturability.json`.

    [Run a flow →](flows.md) · [Mixed-Signal →](mixed-signal.md)

- ![RustEDA Studio](workbench/assets/rusteda-studio-logo.svg){ width="44" } **RustEDA Studio** *(CPU)*

    Zero-daemon hierarchy, timing cone &amp; RTL cross-probing synced live over mmap `.rbin` snapshots with CLI/agent selection handles.

    [Open Studio →](workbench/index.md)

- ![RustEDA Common](modules/rusteda-common/assets/rusteda-common-logo.svg){ width="44" } **RustEDA Common** *(CPU / Metal / CUDA)*

    Pinned five-crate foundation: arenas, strict tri-PDK parsers, daemonless mmap workspaces, zero-dependency Metal/CUDA kernels &amp; 6D `--device auto` scheduler with guaranteed CPU fallback.

    [Explore Foundation →](modules/rusteda-common/index.md)

</div>

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="assets/rusteda-banner.svg">
  <img src="assets/rusteda-banner.gif" alt="RustEDA native RTL-to-GDS pipeline: RTL and disk workspace feeding RustSys, RustROAD, and RustSTA to emit verified GDS and structured receipts" width="1200">
</picture>

## Interactive Amdahl's Law Calculator

Explore how tool time fraction ($f$) and aggregate speedup ($s$) determine real human-or-agent iteration speedup ($S_{\text{total}} = \frac{1}{(1 - f) + f / s}$):

<div class="eda-amdahl" role="group" aria-label="Illustrative Amdahl's law calculator">
  <label for="tool-fraction">Time spent in accelerated EDA stages <output id="fraction-value">100%</output></label>
  <input id="tool-fraction" type="range" min="0" max="100" step="1" value="100">
  <label for="tool-speedup">Aggregate tool speedup <output id="tool-value">27×</output></label>
  <input id="tool-speedup" type="range" min="1" max="60" step="1" value="27">
  <p><output id="iteration-speedup" aria-live="polite">27.00×</output> illustrative end-to-end iteration speedup</p>
  <small>1 / ((1 − f) + f / s). Illustrative model; see the measured same-host Apple M6 521.67 s → 19.72 s (26.5×, 0% GPU) ihp_aes_core stage breakdown above for receipt-backed numbers.</small>
</div>

[Full Apple M6 Benchmarks &amp; GPU Audit](benchmarks.md) ·
[Qualification &amp; known limits](verification.md) ·
[Signal Forge v2 brand system](brand.md) ·
[LLM Index (`llms.txt`)](llms.txt)

</div>
