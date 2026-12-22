---
title: RustEDA — Clean-Room Pure-Rust Open-Source RTL-to-GDS, Analog/RF & Mixed-Signal EDA Suite
description: Complete 13-submodule pure-Rust open-source ASIC, RF/EM and mixed-signal EDA suite delivering 21.1x–28.9x same-host Apple M6 E2E speedup (8.7–18.8 s, 0% GPU / 100% CPU audited) vs native OpenROAD 26Q4 + Yosys + OpenSTA + KLayout + Magic + Netgen, plus RFIC PA (HB/PSS/load-pull + layout-EM) and mixed-signal flows across IHP SG13G2, SKY130A, and GF180MCU D.
hide:
  - toc
  - navigation
---

<div class="eda-home" markdown>

<p class="eda-eyebrow">CLEAN-ROOM · ZERO PYTHON · 13 RUST SUBMODULES · DIGITAL + RFIC + MIXED-SIGNAL · APPLE M6 VERIFIED</p>

# From SystemVerilog &amp; schematics to verified silicon, at native Rust speed.

<p class="eda-lead">A complete, deterministic, AI-agent-native open-source RTL-to-GDS, analog/RF, and mixed-signal EDA suite written from scratch in Rust — delivering <strong>21.1×–28.9× same-host digital E2E speedup</strong> (<strong>8.69–18.75 s</strong> vs. <strong>241.5–526.6 s</strong> for native Apple Silicon <code>OpenROAD 26Q4</code> + <code>Yosys 0.71</code> + <code>OpenSTA 3.2.0</code> + <code>KLayout 0.30</code> + <code>Magic 8.3</code> + <code>Netgen 1.5</code> on the exact same Apple M6 12-core Mac using SHA-256-identical PDKs, identical SDCs, and identical voltage corners, <strong>0% GPU / 100% CPU empirically audited</strong>, zero Python, <strong>14/14 mfg PASS</strong>), a verified <strong>20/20-gate mixed-signal flow</strong>, and an <strong>RFIC PA + layout-EM flow</strong> (<code>.hb</code>/<code>.pss</code>/load-pull, RF PCells, <code>rf-extract</code>/<code>rf-opt</code>) across <strong>IHP SG13G2</strong>, <strong>SKY130A</strong>, and <strong>GF180MCU D</strong>.</p>

[Start building](development.md){ .md-button .md-button--primary }
[Mixed-Signal Flow](mixed-signal.md){ .md-button }
[vs OpenROAD / LibreLane](comparisons.md){ .md-button }
[Apple M6 Benchmarks](benchmarks/multi-design.md){ .md-button }
[Explore all 13 submodules](modules.md){ .md-button }

<div class="eda-metrics">
  <div>
    <strong>21.1×–28.9×</strong>
    <span>Same-host Apple M6 (12T) E2E speedup vs. native OpenROAD 26Q4 stack (8.7–18.8 s · 0% GPU audited · 14/14 mfg)</span>
  </div>
  <div>
    <strong>12.8×–41.8×</strong>
    <span>Same-host RustROAD route+antenna vs. OpenROAD 26Q4 · 33.4×–53.4× same-GDS RustDRC vs. KLayout deep / Magic</span>
  </div>
  <div>
    <strong>+15.3%–+60.8% Fmax</strong>
    <span>Higher matched-corner SS Fmax &amp; 0/0/0 DRVs (vs. 14–2,945 slew DRVs in OpenROAD) · 1.07×–1.59× lower peak RSS</span>
  </div>
  <div>
    <strong>0% GPU E2E · Metal Kernels</strong>
    <span>E2E flow is 100% CPU (auto ≡ cpu SHA-256); Metal accelerates Ozaki 584 GF/s, Batch DC 2.3×, 250k IR, wgpu &amp; RustEMS LU</span>
  </div>
</div>

## The RustEDA Ecosystem

Every RustEDA module runs **standalone** over standard EDA file formats (`SV-2017`, `Verilog`, `Liberty`, `SDC`, `LEF/DEF`, `SPEF`, `SDF`, `SPICE/CDL`, `Touchstone .sNp`, `VCD/SAIF`, `GDSII`, `OASIS`) or **end-to-end** through the zero-Python `rusteda flow run` DAG:

![Complete RustEDA ecosystem architecture map covering RustEDA CLI/Flow/AMS, RustEDA Studio, all 12 engine submodules, and RustEDA-Common with Apple M6 benchmarks and CPU vs Metal GPU tags](assets/rusteda-ecosystem.svg)

## Beating Amdahl's Law on the Exact Same Apple M6 Host

On `ihp_aes_core` (`526.56 s` native M6 open-source stack), **detailed routing (`263.2 s`, `50.0%`)** and **KLayout DRC + Antenna + full LVS (`240.2 s`, `45.6%`)** account for **`95.6%`** of total wall-clock time, while synthesis is just `0.76%`. Accelerating synthesis alone gives `1.01×`; accelerating RTL→GDS without native signoff hits an Amdahl wall at `1.98×`. Rebuilding **every stage** in pure Rust achieves **`28.1×` end-to-end (`18.75 s`, `0% GPU` empirically audited)**:

![Same-host Apple M6 Amdahl's Law breakdown on ihp_aes_core: 526.56 s native OpenROAD 26Q4 + Yosys + OpenSTA + KLayout DRC/LVS vs 18.75 s RustEDA (28.1x E2E, 0% GPU), stage zoom-in, Amdahl proof, and all four 21.1x–28.9x same-host multi-design speedups](assets/rusteda-amdahl-breakdown.svg)

### Same-Host Apple M6 Multi-Design Campaign (`12T` · `0% GPU / 100% CPU` · 2026-12-22)

All four cores ran sequentially via [`scripts/bench_m6_same_host.py`](../scripts/bench_m6_same_host.py) on the **exact same Apple M6 Mac** (`12` cores, `32 GiB` UMA, `macOS 27.3 arm64`) on identical RTL, SHA-256-identical PDK/SCL (`sg13g2_stdcell` &amp; `sky130_fd_sc_hd`), identical SDC constraints (`50.0 ns` clock + `set_max_fanout 16` on SKY130A), and identical Liberty voltage corners ([full report &amp; honest QoR trade-offs](benchmarks/multi-design.md)):

| Target (`PDK` / `SCL`) | Native M6 Open-Source E2E (GDS) | RustEDA M6 12T E2E (GDS) | **Same-Host Speedup (E2E / GDS)** | Peak RSS (RustEDA / OSS) | Compute / GPU | QoR &amp; Signoff Audit (Same OpenSTA 3.2.0) |
| --- | ---: | ---: | ---: | ---: | :---: | --- |
| **`ihp_picorv32_top`** (`ihp-sg13g2`) | `442.66 s` (`258.33 s`) | **`15.30 s`** (`9.79 s`) | **`28.9×`** / **`26.4×`** | **`2,369`** / `3,630 MiB` (`1.53×`) | **0% GPU (CPU)** | **`+15.3%`** SS 1.35V Fmax · **`0/0/0` DRVs** vs `1,672/18/1` · `0/0` KL DRC/Ant · KL LVS &amp; CEC PASS (`14/14` mfg; `flow_ok=false` due to strict `LEC004`) |
| **`ihp_aes_core`** (`ihp-sg13g2`) | `526.56 s` (`272.39 s`) | **`18.75 s`** (`11.70 s`) | **`28.1×`** / **`23.3×`** | **`2,977`** / `3,174 MiB` (`1.07×`) | **0% GPU (CPU)** | **`+29.5%`** SS 1.35V Fmax · **`0/0/0` DRVs** vs `107/124/4` · **`0`** vs `170` KL Ant · `6.6×` synth (`14/14`, `flow_ok`) |
| **`ihp_sha256_core`** (`ihp-sg13g2`) | `241.52 s` (`124.83 s`) | **`8.69 s`** (`5.76 s`) | **`27.8×`** / **`21.7×`** | **`1,440`** / `2,290 MiB` (`1.59×`) | **0% GPU (CPU)** | **`−7.0%` WL** · **`+60.8%`** SS 1.35V Fmax · **lower power** · **`0/0/0` DRVs** · **`0`** vs `24` KL Ant (`14/14`, `flow_ok`) |
| **`sky130_sha256_core`** (`sky130A`) | `259.21 s` (`148.62 s`) | **`12.29 s`** (`8.81 s`) | **`21.1×`** / **`16.9×`** | **`1,285`** / `1,790 MiB` (`1.39×`) | **0% GPU (CPU)** | **`+45.7%`** SS 1.60V Fmax · **`0/0/0` DRVs** vs `2,945/243/0` · `0/0` Magic · Netgen PASS (`14/14`, `flow_ok`) |

[Same-Host Multi-Design Report →](benchmarks/multi-design.md) ·
[Phase 10 Pure-Rust Campaign →](benchmarks/phase10-pure-rust-campaign.md) ·
[Full Apple M6 Benchmarks &amp; GPU Matrix →](benchmarks.md)

## How the RTL-to-GDS Flow Works (Stages &amp; Iterative Loops)

Real silicon closure iterates across four tight feedback loops — pre-route `Place/CTS ↔ STA/Resizer` (`2–4×`), multi-pass `Detailed Route ↔ Antenna Repair`, post-route `RCX → STA/Power/IR ↔ ECO`, and parallel signoff (`LEC ×2`, `RustSim VCD → Power/IR`, `RustDRC`/`RustLVS` overlays):

![Six-stage RustEDA RTL-to-GDS flowchart showing owning modules and all four iterative closure loops](assets/rusteda-rtl2gds-flow.svg)

[Run a zero-Python flow →](flows.md) · [Mixed-Signal Analog + Digital Flow →](mixed-signal.md) · [Tool-by-Tool Comparison Matrix →](comparisons.md) · [FAQ →](faq.md)

## All 13 Modular Rust Submodules + Flow, `rusteda-ams` &amp; Studio

<div class="grid cards" markdown>

- ![RustSchem](modules/rustschem/assets/rustschem-logo.svg){ width="44" } **RustSchem** *(CPU CLI/plot · Metal `wgpu` canvas)*

    Analog/RF &amp; mixed-signal v2 schematic capture: 78 symbols, 13 plot modes, 93 expr fns, Paper &amp; Ink SVG/PDF/4K PNG (`10.8 ms` CPU), `1.30 ms` P50 @ 25k devices (`767 FPS` Metal), Razavi auto-layout (`9.13 ms`), 4 flagship 28 GHz PAs, live RTL/VA import, `RustSpice`/`RustEMS`/`rusteda-ams` co-sim &amp; `6.1×–27.7×` vs `qucs-s`.

    [Explore RustSchem →](modules/rustschem/index.md)

- ![RustSys](modules/rustsys/assets/rustsys-logo.svg){ width="44" } **RustSys** *(CPU · opt-in Metal cut-map)*

    **1.08×–6.61×** vs native Yosys 0.71+ABC (`0.48–0.60 s` on Apple M6, `0% GPU`), native SV-2017 (`0` `sv2v`), `rustsys lint` (`33/33`), `--infer-sram`, and SAT/IC3 `rustsys lec` (`24/24` + `44/44` mutants).

    [Explore RustSys →](modules/rustsys/index.md)

- ![RustSim](modules/rustsim/assets/rustsim-logo.svg){ width="44" } **RustSim** *(CPU · 0% GPU)*

    **1.48×–2.46×** faster wall (`1.52×–2.04×` sim) 4-state Verilog &amp; IEEE 1497 SDF simulator vs `iverilog`/`vvp` (`8,257/8,257` records × 3 PDKs, `14/14` SDF suite, `O(1)` VCD → `RustSTA`).

    [Explore RustSim →](modules/rustsim/index.md)

- ![RustROAD](modules/rustroad/assets/rustroad-logo.svg){ width="44" } **RustROAD** *(CPU PnR · Metal `ir-drop ≥250k` &amp; `wgpu` GUI)*

    **12.8×–41.8×** faster route+antenna vs native OpenROAD 26Q4 (`3.07–7.25 s`), **`237×`** vs Magic GDS, auto `macro-place`, multi-VDD `pdn`, automatic Metal 250k-node IR-drop (`3.30×`), native `wgpu` GUI (`706 / 554 FPS` synthetic 100k/526k), &amp; `106k–526k` scale in `≤ 541 MiB`.

    [Explore RustROAD →](modules/rustroad/index.md)

- ![RustSRAM](modules/rustsram/assets/rustsram-logo.svg){ width="44" } **RustSRAM** *(CPU · 0% GPU)*

    3-PDK self-sufficient memory compiler (`0` legacy calls): **94/94 1P** (`14` unmeasured) &amp; **58/58 2P** (`2` unmeasured) wins vs IHP prebuilt macros (`0` losses), `8192×32` banked mux-8 &amp; `--infer-sram`.

    [Explore RustSRAM →](modules/rustsram/index.md)

- ![RustSTA](modules/ruststa/assets/ruststa-logo.svg){ width="44" } **RustSTA** *(CPU E2E · Metal 722k kernel)*

    **1.73×–2.61×** faster 3-corner signoff (`1.09–3.13 s` vs `3× OpenSTA 3.2.0`), **`≤ 0.30 ps`** Phase 10 parity, Exact CPPR, generated clocks, SI/crosstalk, CCS, VCD/SAIF power &amp; `Arc<TimingLib>`.

    [Explore RustSTA →](modules/ruststa/index.md)

- ![RustRCX](modules/rustrcx/assets/rustrcx-logo.svg){ width="44" } **RustRCX** *(CPU 2.5D · Metal `3d-fd`/`3d-bem`)*

    **21×–80×** Magic &amp; **115×–263×** KPEX stdcell RCX (`5.0–14.3 ms`), `42.5 ms` 53k-wire DEF, `0.173 s` hier. device-only 30.8k-FET SRAM (`6.18 s` flat 2.5D+FVM), native Metal `3d-fd`/`3d-bem`, 2D FVM &amp; TICER.

    [Explore RustRCX →](modules/rustrcx/index.md)

- ![RustEMS](modules/rustems/assets/rustems-logo.svg){ width="44" } **RustEMS (v0.2)** *(CPU sweeps/`pFFT` · Metal batched LU `3.28×`)*

    **55–308 ms** 3D thick-metal RFIC PEEC (**806×–7,767×** vs stored 3D Palace O2; `29×–194×` RWG), `0.16°–1.69°` tline/CPW &amp; `3.15°` coupler phase, `12k`-unk 16-port `pFFT` (`9.52 s`), `11/11` Hamiltonian VF, **28 GHz SiGe LNA (`|ΔS21| = 0.106 dB`)** &amp; **KiCad BPF (`0.034 dB`) RSI**.

    [Explore RustEMS →](modules/rustems/index.md)

- ![RustSpice](modules/rustspice/assets/rustspice-logo.svg){ width="44" } **RustSpice** *(CPU SPICE · Metal Ozaki/Batch)*

    **1.85×–10.52×** faster CPU vs `ngspice-47` (**`69/69`** wins, median `2.97×`, `0` losses under default `--device auto`), `22/22` OSDI (`≤ 0.089%`), `.hb`/`.pss`/load-pull/SOA RF, **583.7 GFLOP/s** Metal Ozaki-II FP64 &amp; **1.35M–1.39M corners/s** Metal DF64 batch DC.

    [Explore RustSpice →](modules/rustspice/index.md)

- ![RustDRC](modules/rustdrc/assets/rustdrc-logo.svg){ width="44" } **RustDRC** *(CPU DRC · Metal density)*

    **33.4×–44.5×** vs KLayout deep &amp; **53.4×** vs Magic on identical GDS (`1.53–6.01 s`, fused `--suite-out`), **`0.396 s`** 503k-shape SRAM, `58×–132×` process-order antenna, exact-`u64` density &amp; latch-up (`108/108` mutants, `0` FN).

    [Explore RustDRC →](modules/rustdrc/index.md)

- ![RustLVS](modules/rustlvs/assets/rustlvs-logo.svg){ width="44" } **RustLVS** *(CPU hier. · Metal flat 1-WL)*

    **8.6×–10.7×** vs official KLayout full LVS on identical IHP GDS (`2.55–6.38 s`; `6.8×–8.7×` vs OSS GDS), `1.79×` vs Netgen compare on SKY130, `30/30` parity, `60/60` mutants, index-matched bus pairing &amp; DBU overlays.

    [Explore RustLVS →](modules/rustlvs/index.md)

- ![RustLayout](modules/rustlayout/assets/rustlayout-logo.svg){ width="44" } **RustLayout** *(Metal `wgpu` · CPU CLI/edit/XOR)*

    Pure-Rust `wgpu` + Rayon CPU GDSII/OASIS viewer (**272–289 FPS** Retina GPU on `1–2 GiB`), editable `.rlayout` analog/RF workbench (3-PDK + RF PCells, EM ports, RF router, SDL/ECO, Tier 2 LEF), `1.34×–11.95×` parse, fair 4K CPU render (`4.75×–7.08×` exact / `6.07×–12.1×` merged from GDS vs 12T KLayout), `0.10 ms` `.rlay` cache &amp; `20/20` exact-DBU XOR.

    [Explore RustLayout →](modules/rustlayout/index.md)

- ![RustEDA](assets/rusteda-logo.svg){ width="44" } **RustEDA Flow &amp; `rusteda-ams`** *(CPU · 0% GPU)*

    Zero-Python declarative `rusteda.design.v1` executor, RFIC `rf-extract`/`rf-opt`, Tier 0–3 Virtual Abstracts &amp; `rusteda sync`, lock-step `RustSpice`+`RustSim` co-simulation (`20/20` gates, `4 fs` crossing), `--base-rev` locking &amp; `manufacturability.json`.

    [Run a flow →](flows.md) · [Mixed-Signal →](mixed-signal.md)

- ![RustEDA Studio](workbench/assets/rusteda-studio-logo.svg){ width="44" } **RustEDA Studio** *(CPU)*

    Zero-daemon hierarchy, timing cone &amp; RTL cross-probing synced live over mmap `.rbin` snapshots with CLI/agent selection handles.

    [Open Studio →](workbench/index.md)

- ![RustEDA Common](modules/rusteda-common/assets/rusteda-common-logo.svg){ width="44" } **RustEDA Common** *(CPU / Metal / CUDA)*

    Pinned five-crate foundation: arenas, strict tri-PDK parsers, daemonless mmap workspaces, lazy-probe zero-dependency Metal/CUDA kernels &amp; calibrated 6D `--device auto` scheduler with guaranteed CPU fallback.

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
  <label for="tool-speedup">Aggregate tool speedup <output id="tool-value">28×</output></label>
  <input id="tool-speedup" type="range" min="1" max="60" step="1" value="28">
  <p><output id="iteration-speedup" aria-live="polite">28.00×</output> illustrative end-to-end iteration speedup</p>
  <small>1 / ((1 − f) + f / s). Illustrative model; see the measured same-host Apple M6 526.56 s → 18.75 s (28.1×, 0% GPU) ihp_aes_core stage breakdown above for receipt-backed numbers.</small>
</div>

[Full Apple M6 Benchmarks &amp; GPU Audit](benchmarks.md) ·
[Qualification &amp; known limits](verification.md) ·
[Signal Forge v2 brand system](brand.md) ·
[LLM Index (`llms.txt`)](llms.txt)

</div>
