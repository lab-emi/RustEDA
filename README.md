<p align="center">
  <img src="docs/assets/rusteda-wordmark.svg" alt="RustEDA — AI-native RTL-to-GDS in Rust" width="360">
</p>

<p align="center">
  <strong>Clean-room, 100% pure-Rust open-source RTL-to-GDS, Analog/RF &amp; Mixed-Signal ASIC suite — 21.8×–29.1× faster end-to-end than the native OpenROAD 26Q4 + Yosys + OpenSTA + KLayout + Magic + Netgen stack on the exact same Apple M6 host (8.8–19.7 s · 0% GPU / 100% CPU · zero Python), plus end-to-end schematic-to-signoff mixed-signal co-simulation &amp; custom 3-PDK analog layout.</strong><br>
  13 modular Rust engines · Three open PDKs (<code>IHP SG13G2</code> · <code>SKY130A</code> · <code>GF180MCU D</code>) · 14.3×–42.3× faster routing &amp; 28.5×–57.9× faster DRC · Mixed-Signal <code>rusteda-ams</code> + <code>RustSchem</code> + <code>RustLayout</code> · Audited by 11 external referees<br><br>
  <a href="https://lab-emi.github.io/RustEDA/">Documentation</a> ·
  <a href="#the-rusteda-ecosystem">Ecosystem</a> ·
  <a href="#benchmarks-same-host-apple-m6-beating-amdahls-law">Same-Host Benchmarks</a> ·
  <a href="#4-mixed-signal-analog--digital-flow-2020-gates-verified">Mixed-Signal Flow</a> ·
  <a href="#gpu-participation-cpu-only-e2e-vs-metal-gpu-kernels">CPU vs. GPU Audit</a> ·
  <a href="#how-the-rtl-to-gds-flow-works-stages--iterative-loops">Flow &amp; Loops</a> ·
  <a href="#quick-start">Quick Start</a> ·
  <a href="https://lab-emi.github.io/RustEDA/comparisons/">vs OpenROAD</a> ·
  <a href="https://lab-emi.github.io/RustEDA/llms.txt">llms.txt</a> ·
  <a href="LICENSE">Apache-2.0</a>
</p>

---

## The RustEDA Ecosystem

**RustEDA** is a complete, clean-room **open-source ASIC design and EDA suite written in Rust** — a fast, deterministic, single-binary alternative to legacy C++/Tcl/Python open-source silicon flows (**LibreLane / OpenLane**, **Yosys + ABC**, **OpenROAD**, **OpenSTA**, **OpenRCX**, **Magic**, **KLayout**, **Netgen**, **Icarus Verilog**, **OpenRAM**, and **ngspice**). Every engine runs **standalone** over standard formats (`SystemVerilog`, `Verilog`, `Liberty`, `SDC`, `LEF/DEF`, `SPEF`, `SDF`, `SPICE/CDL`, `VCD/SAIF`, `GDSII`, `OASIS`) or **end-to-end** through `rusteda flow run`.

<p align="center">
  <img src="docs/assets/rusteda-ecosystem.svg" alt="Complete RustEDA ecosystem map: RustEDA CLI/Flow, RustEDA Studio, all 10 engine submodules (RustSys, RustSim, RustROAD, RustSRAM, RustSTA, RustRCX, RustSpice, RustDRC, RustLVS, RustLayout), and the shared RustEDA-Common foundation with Apple M6 same-host benchmarks and CPU vs Metal GPU tags" width="1200">
</p>

| Component | Role in the Flow | Replaces / Compares With | Headline Same-Host Apple M6 Result | Compute / GPU | Repo |
| --- | --- | --- | --- | :---: | --- |
| **RustEDA CLI, Flow & `rusteda-ams`** | Zero-Python declarative DAG (`rusteda.design.v1`), Tier 0–3 Virtual Abstracts & `rusteda sync`, lock-step SPICE+HDL `rusteda-ams` co-sim, fused DRC & parallel signoff, `--base-rev` locking & JSON receipts | LibreLane / OpenLane / commercial AMS | **`0` Python**, **`8.83–19.72 s` E2E (`21.8×–29.1×` same-host M6)**, `14/14` & `16/16` PASS; **`20/20`** Mixed-Signal gates (`4 fs` crossing, `2.86%` idle overhead) | **CPU (0% GPU)** | [`apps/`](docs/flows.md) |
| **RustEDA Studio** | Interactive hierarchy, critical timing cones, RTL cross-probing & bi-directional `rusteda.focus.v1` | Custom GUI glue | Zero-daemon live mmap `.rbin` sync (`rev3`, `path1`, `sel1`) & 3-tool semantic focus | **CPU** | [`apps/`](apps/docs/index.md) |
| **[RustSchem](https://github.com/lab-emi/RustSchem)** | Analog/RF & mixed-signal v2 schematic capture, Paper & Ink SVG/PDF/4K PNG, Razavi auto-layout, live RTL & Verilog-A/OSDI import, `RustSpice`/`RustEMS`/`rusteda-ams` co-sim, 7-mode + Mixed Plot, direct GDS LVS & xschem/Qucs-S/CDL interop | xschem / Qucs-S / Virtuoso Schematic | **`3.34 ms`** startup, **`10.3 ms`** 4K PNG (CPU), **`1.29 ms`** P50 @ 25k devices (Metal), **`8.09 ms`** auto-layout, `112 ms` warm RTL sync, `18.6 ms` warm OSDI cache, `6.4e-15` AC vs `ngspice-47` | **CPU** *(CLI/render/plot)* · **Metal GPU** *(`wgpu` canvas)* | [`modules/RustSchem`](modules/RustSchem) |
| **[RustSys](https://github.com/lab-emi/RustSys)** | Raw SV-2017 synthesis, RTL lint, `--infer-sram` & SAT/IC3 formal LEC | Yosys + ABC + `sv2v` + Verilator lint | **`1.03×–4.00×`** vs native Yosys 0.71+ABC (`0.47–0.98 s`), `33/33` lint, `24/24` LEC | **CPU (0% GPU)** *(opt-in Metal)* | [`modules/RustSys`](modules/RustSys) |
| **[RustSim](https://github.com/lab-emi/RustSim)** | 4-state Verilog + IEEE 1497 SDF gate-level sim & `O(1)` streaming VCD | Icarus Verilog (`iverilog`/`vvp`) | **`1.58×–2.41×`** faster, `8,257/8,257` cycles × 3 PDKs, `14/14` SDF mutants | **CPU (0% GPU)** | [`modules/RustSim`](modules/RustSim) |
| **[RustROAD](https://github.com/lab-emi/RustROAD)** | Auto `macro-place`, multi-VDD `pdn`, placement, CTS, in-memory `resize`, route, antenna, IR/EM & GDSII | OpenROAD + Magic streamout/LEF | **`14.3×–42.3×`** route+ant vs OpenROAD 26Q4, **`217×`** Magic GDS, `106k/526k` scale | **CPU** *(Metal `ir-drop` `≥250k`)* | [`modules/RustROAD`](modules/RustROAD) |
| **[RustSRAM](https://github.com/lab-emi/RustSRAM)** | 3-PDK drawn-periphery SRAM (`1P`/`2P`/`1R1W`) & multi-port regfile compiler | OpenRAM / fixed prebuilt IP | **`94/94`** 1P & **`58/58`** 2P wins (`0` losses), `0` legacy calls, `8192×32` | **CPU (0% GPU)** | [`modules/RustSRAM`](modules/RustSRAM) |
| **[RustSTA](https://github.com/lab-emi/RustSTA)** | Multi-corner STA, Exact CPPR, generated clocks, PVT×RC, SI/crosstalk, CCS & VCD/SAIF power | OpenSTA | **`1.70×–2.30×`** 3-corner signoff (`1.22–3.30 s`), **`≤ 0.30 ps` / `≤ 0.02%`** Fmax parity | **CPU** *(Metal 722k kernel)* | [`modules/RustSTA`](modules/RustSTA) |
| **[RustRCX](https://github.com/lab-emi/RustRCX)** | 2.5D track-sweepline DEF & hier. GDS extraction, native 3D FD/BEM, 2D FVM & TICER | OpenRCX / Magic / KPEX / FasterCap | **`18×–229×`** stdcells, **`41.2 ms`** 53k DEF, **`0.388 s`** 30.8k-FET SRAM | **CPU** *(Metal `3d-fd`/`3d-bem`)* | [`modules/RustRCX`](modules/RustRCX) |
| **[RustEMS](https://github.com/lab-emi/RustEMS)** | Differentiable 2.5D/3D EM (3D thick-metal PEEC, conformal RWG-MPIE, stratified 2D `pFFT`, AAA AFS, Hamiltonian VF) for RFICs, bondwires & KiCad RF PCBs | AWS Palace / openEMS / Sonnet | **`78–293 ms`** IC (**`755×–7,175×`** vs 3D Palace O2), `0.69%–1.23%` Q / `-0.47%` SRF, `0.16°–1.69°` phase, `12k`-unk `pFFT` (`9.4 s`), **28 GHz LNA (`\|ΔS21\| = 0.106 dB`) & KiCad BPF (`0.034 dB`) RSI** | **CPU** *(Metal batched LU `3.39×`)* | [`modules/RustEMS`](modules/RustEMS) |
| **[RustSpice](https://github.com/lab-emi/RustSpice)** | Differentiable SPICE, live 3-PDK OpenVAF OSDI, KLU-class LU, discrete adjoints & Metal FP64 | ngspice-47 (SPARSE 1.3 & KLU) | **`1.47×–11.5×`** (`69/69`, `0` losses), `22/22` OSDI (`≤ 0.089%`), **`672 GFLOP/s`** FP64 | **CPU** + **Metal GPU** *(Ozaki/Batch)* | [`modules/RustSpice`](modules/RustSpice) |
| **[RustDRC](https://github.com/lab-emi/RustDRC)** | Hierarchical + Hilbert halo-tiled GDSII/OASIS DRC, fused `--suite-out`, antenna, density & latch-up | KLayout DRC / Magic DRC | **`28.5×–35.7×`** vs KLayout deep, **`57.9×`** vs Magic (`1.84–6.21 s`), `108/108` mut., `0` FN | **CPU (0% GPU)** *(Metal density)* | [`modules/RustDRC`](modules/RustDRC) |
| **[RustLVS](https://github.com/lab-emi/RustLVS)** | Hierarchical device-level LVS (GDS/CDL vs powered Verilog) & ERC | Netgen / KLayout LVS | **`6.6×–9.9×`** IHP 88k–190k-FET GDS LVS (`2.44–6.72 s`), **`4.38×`** SRAM, `30/30` parity | **CPU** *(Metal flat 1-WL)* | [`modules/RustLVS`](modules/RustLVS) |
| **[RustLayout](https://github.com/lab-emi/RustLayout)** | Pure-Rust `wgpu` + Rayon CPU GDSII/OASIS viewer, editable `.rlayout` custom analog/RF workbench (3-PDK PCells, live DRC, SDL/ECO, A* router, Tier 2 LEF export), `.rlay` cache, exact-DBU XOR & `rusteda.focus.v1` overlays | KLayout Viewer / Editor / XOR | **`120–400+ FPS`** Retina GPU, `69.2 ms` CPU render, `0.048 ms` reopen, `20/20` XOR, **100%** 3-PDK PCells `RustDRC` 0 + `RustRCX` recovered, 0-DBU XOR GDS export & 512-step undo | **Metal GPU** *(view)* · **CPU** *(CLI/edit/XOR)* | [`modules/RustLayout`](modules/RustLayout) |
| **[RustEDA-Common](https://github.com/lab-emi/RustEDA-Common)** | Pinned 5-crate foundation: arenas, tri-PDK parsers, mmap `.rbin`, Metal/CUDA compute & `--device auto` | Shared C++/Tcl/OpenDB glue | Zero `Rc<RefCell>`, zero daemons, 6D `--device auto` (safe CPU fallback), `rusteda.v1` JSON | **CPU / Metal / CUDA** | [`modules/RustEDA-Common`](modules/RustEDA-Common) |

---

## Benchmarks: Same-Host Apple M6 & Beating Amdahl's Law

All benchmarks across this repository are measured **exclusively on a single quiet Apple M6 Mac** (`12` cores, `32 GiB` UMA, `macOS 27.2.1 arm64`, LLVM `rustc 1.100.0`) with **zero cross-host comparisons**, **zero Docker**, and **zero Python wrapper overhead** penalizing the open-source competitor.

By **Amdahl's Law** ($S_{\text{total}} = \frac{1}{(1 - f) + f / s}$), accelerating synthesis alone yields just **`1.01×`** end-to-end speedup on `ihp_aes_core` because **detailed routing (`48.5%`)** and **KLayout DRC + Antenna + LVS (`46.7%`)** account for **`95.2%`** of the native open-source stack's `521.67 s` runtime. Rebuilding **every stage** in pure Rust breaks both walls simultaneously:

<p align="center">
  <img src="docs/assets/rusteda-amdahl-breakdown.svg" alt="Same-host Apple M6 (12T, 0% GPU) Amdahl's Law breakdown on ihp_aes_core: 521.67 s native OpenROAD 26Q4 + Yosys + OpenSTA + KLayout + Netgen vs 19.72 s RustEDA (26.5x E2E), stage zoom-in, Amdahl ceiling proof, and all four 21.8x–29.1x same-host multi-design speedups" width="1200">
</p>

### 1. Same-Host Apple M6 Head-to-Head Across 4 Designs & 2 PDKs (`12T` · `0% GPU` / `100% CPU`)

Both RustEDA and the native `arm64` open-source stack (`Verilator 5.054` + `Yosys 0.71/ABC` + official unmodified `OpenROAD 26Q4` + `OpenRCX` + `OpenSTA 3.2.0` + `KLayout 0.30.13` `deep`/`no_recommended=true` + `Magic 8.3.703` `drc(full)` + `Netgen 1.5.330`, configured with LibreLane 3.0.17's exact official PDK `tracks.info`, dynamic `PL_TARGET_DENSITY = util + 0.10`, official PDN pitches, and `nom.calibre`/`IHP_rcx_patterns` RCX rules) ran sequentially on the **exact same Apple M6 Mac** (`50.0 ns` clock, `12` threads; receipt: [`apple-m6-same-host-20261207.json`](docs/benchmarks/apple-m6-same-host-20261207.json)):

| Target (`PDK` / `SCL`) | Native M6 Open-Source E2E (RTL→GDS) | RustEDA M6 12T E2E (RTL→GDS) | **Same-Host Speedup (E2E / GDS)** | Peak RSS (RustEDA / OSS) | Compute / GPU | QoR & Independent OpenSTA 3.2.0 / Signoff Audit |
| --- | ---: | ---: | ---: | ---: | :---: | --- |
| **`ihp_picorv32_top`** (`ihp-sg13g2` / `sg13g2_stdcell`) | `450.64 s` (`264.09 s`) | **`15.47 s`** (`9.79 s`) | **`29.1×`** / **`27.0×`** | **`2,299`** / `3,108 MiB` (`1.35×`) | **0% GPU (CPU)** | **`+22.7%`** SS 1.08V / **`+37.3%`** TT Fmax, **`0/0/0` DRVs** vs `1,807/0/1`, `0/0` KL DRC/Ant, LVS & CEC PASS¹ |
| **`ihp_sha256_core`** (`ihp-sg13g2` / `sg13g2_stdcell`) | `238.51 s` (`118.75 s`) | **`8.83 s`** (`5.81 s`) | **`27.0×`** / **`20.4×`** | **`1,441`** / `2,088 MiB` (`1.45×`) | **0% GPU (CPU)** | **`−3.8%` WL**, **`+8.8%`** SS 1.35V / TT Fmax, **`0/0/0` DRVs** vs `0/0/1`, **`0`** vs `42` KL Ant, LVS & CEC PASS |
| **`ihp_aes_core`** (`ihp-sg13g2` / `sg13g2_stdcell`) | `521.67 s` (`262.30 s`) | **`19.72 s`** (`12.44 s`) | **`26.5×`** / **`21.1×`** | **`2,631`** / `3,006 MiB` (`1.14×`) | **0% GPU (CPU)** | **`+37.9%`** SS 1.35V / **`+39.0%`** TT Fmax, `0/0/0` DRVs @ 1.35V, **`0`** vs `172` KL Ant, LVS & CEC PASS |
| **`sky130_sha256_core`** (`sky130A` / `sky130_fd_sc_hd`) | `264.19 s` (`148.52 s`) | **`12.14 s`** (`8.64 s`) | **`21.8×`** / **`17.2×`** | **`1,133`** / `1,768 MiB` (`1.56×`) | **0% GPU (CPU)** | **`+34.8%`** SS Fmax, **`0/0/0` DRVs** vs `3,040/194/0`, lower TT power (`3.40` vs `3.46 mW`), `0/0` Magic, Netgen PASS |

¹ *Honest QoR trade-offs:* RustEDA wins decisively on **Fmax (`+8.8%` to `+39.0%`)**, **DRV closure (`0/0/0` vs `1,807` / `3,040` violations)**, **external antenna closure (`0` vs `42–172`)**, **peak RSS (`1.14×–1.56×` lower)**, and **`21.8×–29.1×` turnaround**, while native OpenROAD+Yosys produces `4.1%–13.9%` smaller non-filler cell area (and shorter WL on 3 of 4 designs) because RustEDA's resizer adds buffer/upsize area to eliminate DRVs and boost Fmax. On `ihp_picorv32_top`, strict `rustsys lec` reports `LEC004` on uninitialized `cpuregs` (`2,143/2,143` state bits, `0` CEX); `--assume-full-case --uninitialized-dont-care` and live Yosys 0.71 post-PnR CEC both pass. Full tables in [Same-Host Apple M6 Multi-Design Report](docs/benchmarks/multi-design.md).

### 2. Stage-by-Stage Same-Host Apple M6 Speedups (`ihp_aes_core`, `12T`, `0% GPU`)

| Pipeline Stage | Native M6 Open-Source Stack | Share of OSS E2E | RustEDA (M6 12T) | Same-Host Speedup | Compute / GPU |
| --- | ---: | ---: | ---: | ---: | :---: |
| **Synthesis + Lint** (`Yosys 0.71+ABC` vs `RustSys`) | `4.00 s` | `0.8%` | **`1.00 s`** | **4.0×** | CPU (0% GPU) |
| **Floorplan, Place, CTS & Resizer** (`OpenROAD 26Q4` vs `RustROAD`) | `4.00 s` | `0.8%` | **`3.47 s`** | **1.15×** | CPU (0% GPU) |
| **Global + Detailed Route & Antenna** (`OpenROAD 26Q4` vs `RustROAD`) | **`253.12 s`** | **`48.5%`** | **`7.51 s`** | **33.7×** | CPU (0% GPU) |
| **GDSII Streamout** (`KLayout` vs `RustROAD`; `Magic` on SKY130: `217×`) | `1.19 s` | `0.2%` | **`0.35 s`** | **3.4×** | CPU (0% GPU) |
| **Subtotal — RTL to GDS** | **`262.30 s`** | `50.3%` | **`12.44 s`** | **21.1×** | **CPU (0% GPU)** |
| **RCX + Power + IR Drop** (`OpenRCX+PSM` vs `RustRCX`/`RustROAD`) | `5.77 s` | `1.1%` | **`4.22 s`** | **1.37×** | CPU (0% GPU) |
| **3-Corner Signoff STA** (`3× OpenSTA 3.2.0` vs `RustSTA`) | `6.10 s` | `1.2%` | **`3.30 s`** | **1.85×** | CPU (0% GPU) |
| **Full-Chip DRC + Antenna** (`KLayout 0.30` deep vs fused `RustDRC`) | **`189.02 s`** | **`36.2%`** | **`6.21 s`** | **30.5×** | CPU (0% GPU) |
| **Full-Chip Device LVS** (`KLayout deep ext + Netgen` vs `RustLVS+RCX`) | **`54.55 s`** | **`10.5%`** | **`6.72 s`** | **8.1×** | CPU (0% GPU) |
| **Total End-to-End** *(RustEDA runs post-GDS signoff in parallel)* | **`521.67 s`** | `100%` | **`19.72 s`** | **26.5×** | **CPU (0% GPU)** |

### 3. Pure-Rust 3-PDK Closure, 9-Referee Parity & 100k–526k Scale (Phase 10 · Same Apple M6 Mac)

In [Phase 10](docs/benchmarks/phase10-pure-rust-campaign.md) (measured on this exact Apple M6 Mac, **`0% GPU / 100% CPU`**, `python_subprocesses == 0`, `sv2v_invocations == 0`), the declarative flow was verified across **IHP SG13G2**, **SKY130A**, and **GF180MCU D**:

- **Live Integrated Full-Stack SoC (`infer_sram + macro_place + pdn`)**: Closed **`16/16` PASS** in **`21.91 s`** and **`59.02 MiB` peak RSS** (`0/103` DRC, `0/28` antenna, `0` LVS mismatches, `0` PDN violations, `0.1225%` IR drop, `71.2 µW` VCD-annotated power). Raw SV-2017 `--infer-sram` cut stdcells **24.6×–81.1×** and VCD power **127.7×** vs behavioral flip-flops.
- **0 False Negatives Across 9 External Referees** (`15` primary + `6` larger multi-thousand-cell SV-2017 chips, `≤ 601.3 MiB` RSS): `KLayout 0.30.13`, `Magic 8.3.703`, `Netgen 1.5.330` (`15/15` LVS), `OpenSTA 3.2.0` (`20/20` clocked corners within **`0.2978 ps`**), `Yosys 0.71` + `ABC 1.01` (`30/30` LEC), `Verilator 5.054` (`15/15`), `iverilog 13.0`/`vvp` (`15/15`), and `ngspice-47` (`22/22` live 3-PDK OpenVAF OSDI fixtures `≤ 0.089%` at `1.71×–6.05×` speedup).
- **100k–526k Hierarchical Scale (`RustROAD`)**: `106,161` stdcells + 16 foundry SRAMs (`333,250` placed cells w/ fillers) placed in **`3.24 s @ 4T`** (`540.5 MiB` peak RSS, bit-exact `1/2/4T`); `526,080` equivalent cells (`20×` hardened `25k`-cell `export-lef` blocks + `25.6k` top glue) placed in **`1.16 s`** (`356.4 MiB` peak RSS). Auto `rustroad macro-place` beat hand-placed references by **−2.0% to −25.5% HPWL** and **+18.0% to +19.9% Fmax** (`0/103` DRC).

[Full Apple M6 Benchmarks](docs/benchmarks.md) · [Same-Host Multi-Design Report](docs/benchmarks/multi-design.md) · [Phase 10 3-PDK Campaign](docs/benchmarks/phase10-pure-rust-campaign.md)

### 4. Mixed-Signal Analog + Digital Flow (`20/20` Gates Verified · Same Apple M6 Mac)

RustEDA closes a complete **pure-Rust mixed-signal IC flow** uniting **`RustSchem` v2** (live SystemVerilog RTL + Verilog-A/OSDI import, packed buses, coordinate-invariant `elec_rev`, stacked Mixed Plot), **`rusteda-ams`** (in-process lock-step `RustSpice::TransientSession` + `RustSim::DigitalSession` on a `1 fs` master timeline with double-buffered OSDI rollback to `≤ 1e-12 V`), **Tier 0–3 Virtual Analog Abstracts** in `RustROAD` (`PinUse::Analog`, `NetClass`, `rustroad pin-plan`), and **custom 3-PDK layout in `RustLayout`** (`.rlayout` editing, DRC-0 PCells, non-destructive SDL/ECO, Tier 2 LEF `abstract-export`, bi-directional `rusteda.focus.v1`). All `20/20` gates pass on LLVM `--release` binaries ([Mixed-Signal Flow Guide](docs/mixed-signal.md) · [Receipt](docs/benchmarks/mixed-signal-receipt.json)):

- **8-Bit IHP SG13G2 SAR ADC (`Bench B`) — All 4 Views `256/256` Codes (`DNL = 0`, `INL = 0`)**: Functional SV + OpenVAF OSDI (`324.8 ms`), Transistor PSP103 (`8.87 s`), Timed Routed IHP Gates + SPEF→SDF 3.0 (`13.30 s`, `rustsys lec` formal equivalent), and **Post-Layout Extracted PEX** (`RustLayout` 47-device GDS → `RustRCX` strict-15-port 2.5D PEX + Routed SDF, `167.55 s` 256-pt + 5/5 exact TICER `rcc`).
- **Full-Chip Signoff & Zero-Churn Tier 1 → Tier 3 Promotion**: Virtual P&R closes with **zero drawn analog polygons** across all 3 PDKs (reducing pin HPWL by **28.6%–36.2%**; hard-blocking `< Tier 3` macros at signoff with `RSCHEM_VIRTUAL_MACRO_UNRESOLVED`). Promoting the DRC/LVS/PEX-verified `sar_analog` macro via `rusteda abstract promote --run-checks` and `rusteda sync --target road` closes full-chip signoff (**`29/29`** steps green, full-chip `RustDRC` **`0/103`** main / **`0/28`** ant / **`0/2`** latchup, full-chip `RustLVS` **PASS** `1,681` devices / `812/812` nets) with **0 edits to `design.json`** and **0 P&R re-runs (`7/7` cached)**.
- **Co-Simulation Precision, Overhead, Scale & 3-PDK Parity**: `Bench A` RC+Schmitt achieves **`4 fs`** smooth / **`607 fs`** prod crossing error and **`10/10`** byte-identical `[1, 4, 8]T` runs; `Bench C` Digitally-Assisted LDO (RTL + Routed IHP Gates + SDF, formal LEC equivalent) regulates **`0.9033 V`** (`trim_code = 42`) with **`2.86%`** idle (`≤ 5%`) and **`11.92%`** active (`≤ 20%`) overhead; scales to **1,024** bridge lanes (`9.3 ms`) and **5.44M** digital events (`351.7 ms`); `Bench D` verifies bidirectional open-drain + `AMS_BIDIR_CONTENTION`; foundry transistor sweeps hit **`256/256`** codes across **IHP SG13G2 (`1.2 V`), SKY130A (`1.8 V`), and GF180MCU D (`3.3 V`)**.

---

## GPU Participation: CPU-Only E2E vs. Metal GPU Kernels

Every RustEDA binary defaults to **`--device auto`** (honoring `$RUSTEDA_DEVICE`, backed by `rusteda-compute`'s 6-dimensional `HardwareProfile × WorkloadProfile` scheduler with guaranteed pure-Rust CPU fallback). On this **Apple M6 Mac (`12C CPU + Apple M6 Metal GPU, 32 GiB UMA`)**:

- **End-to-End Multi-Design RTL-to-GDS Pipeline (`21.8×–29.1×` speedup above) → `0% GPU` (`100% pure-Rust CPU`):** Verified empirically by running both `--device auto` and `--device cpu` across all four chips — producing **bit-identical GDSII and SPEF SHA-256 hashes** (`auto` vs `cpu`: `8.83/9.13 s`, `15.47/16.19 s`, `19.72/19.91 s`, `12.14/12.26 s`). For `≤ 20k`-cell chips, `rusteda-compute` intentionally stays on multi-core CPU to avoid GPU dispatch overhead.
- **Standalone / Large-Scale Kernels Using Apple M6 Metal GPU (explicitly separated from E2E):**
  - **`RustSpice` (Metal GPU)**: Fused Barrett **Ozaki-II FP64 DGEMM** reaches **`672.0 GFLOP/s`** (`204.5 ms` @ $n=4096$, **`1.81×`** vs 12T CPU / **`10.67×`** vs 1T, `1.51e-15` rel. err) and **Metal DF64 Batched DC Newton** hits **`1.56M corners/s`** (`84.1 ms` / `131k` corners, **`2.64×`** vs 12T CPU, `0` fallbacks). *(Standalone transient/OSDI SPICE `69/69` wins & `22/22` OSDI are **100% CPU, 0% GPU**.)*
  - **`RustROAD` (Metal GPU on `≥ 250k`-node PDNs)**: Mixed-precision **Metal CSR-PCG `ir-drop`** solves 250k-node PDNs in **`92.7 ms`** (**`3.30×`** vs 12T CPU / **`4.02×`** vs 2T, `1.11e-16 V` diff). *(All PnR stages & in-flow `< 250k`-node IR-drop are **100% CPU, 0% GPU**.)*
  - **`RustRCX` (Metal GPU on 3D field solvers)**: Metal multi-RHS **`3d-fd`** PCG (**`2.0×`** vs 12T / **`8.5×`** vs 1T on 112k-grid 16-net solve) and **`3d-bem`** batched matvec (**`1.42×`** vs 12T on 2,016 panels). *(In-flow 2.5D DEF/GDS extraction is **100% CPU, 0% GPU**.)*
  - **`RustEMS` (Metal GPU on batched dense complex LU)**: Metal batched simdgroup complex LU + `f64` iterative refinement (`batch = 8`, `N = 1,536–2,560`) solves in **`119.1–392.5 ms`** vs `297.5–1,329.1 ms` 12T CPU (**`2.50×–3.39×`**, `max rel err = 3.40e-14`). *(Multi-frequency IC/PCB sweeps, 16-port `pFFT`, and both 28 GHz LNA & KiCad BPF RSI loops run **100% CPU, 0% GPU**.)*
  - **`RustSchem` (`wgpu` Metal GPU for interactive/multi-frame canvas)**: **`1.29 ms` P50 (`777 FPS`)** with 25k devices at Retina `3024×1964` (`0.51 ms` at 1k). *(CLI startup `3.34 ms`, SVG/PDF/4K PNG `4.3–10.3 ms`, auto-layout `8.09 ms`, 10M-pt mipmap plotter, and `rusteda-ams` co-sim are **100% CPU, 0% GPU**.)*
  - **`RustLayout` (`wgpu` Metal GPU for interactive/multi-frame rendering)**: **`120–400+ FPS`** Retina 3K (**`4.68×`** render / **`11.1×`** layer toggle vs 12T CPU). *(Cold single-frame CLI `render` `69.2 ms`, GDS/OASIS parsing, `.rlayout` editing/PCells/SDL, and exact-DBU XOR are **100% CPU, 0% GPU**.)*
  - **`RustSTA` / `RustLVS` / `RustSys` / `RustDRC` (large/opt-in Metal kernels)**: `RustSTA` 722k-node Metal DF64/F32 resident kernel (`10.2 ms`, `1.19×` vs 12T), `RustLVS` 36k-FET flat Metal 1-WL (`622.4 ms`, `1.09×` vs 12T, `> 2×` WL1 stage), `RustSys` opt-in Metal priority-cut map (`1.64×` vs 1T), and `RustDRC` exact-`u64` sliding-window density. *(All standard E2E runs stay **100% CPU, 0% GPU**.)*
  - **`RustSim` & `RustSRAM`**: **100% CPU (0% GPU)**.

---

## How the RTL-to-GDS Flow Works (Stages & Iterative Loops)

A real ASIC RTL-to-GDS flow is **not a single straight line** — several stages execute multiple times inside iterative closure loops until timing, electrical limits (DRVs), routing congestion, antenna ratios, IR drop, and physical DRC/LVS all converge simultaneously.

<p align="center">
  <img src="docs/assets/rusteda-rtl2gds-flow.svg" alt="Six-stage RustEDA RTL-to-GDS flowchart showing owning modules (RustSys, RustSRAM, RustROAD, RustSTA, RustRCX, RustDRC, RustLVS, RustSim, RustLayout) and all four iterative closure loops plus VCD activity feedback" width="1200">
</p>

| Stage | What Happens | Owning Module(s) | Repeats / Iterative Loop Behavior | Legacy Equivalent |
| --- | --- | --- | --- | --- |
| **1. Front-End, Auto-SRAM & LEC #1** | Lints raw SystemVerilog-2017, elaborates & synthesizes AIGs into PDK standard cells (`--goal delay` or `area`), infers behavioral RAMs into compiled hard SRAM macros (`--infer-sram`), and proves post-synth equivalence vs golden RTL. | `RustSys` + `RustSRAM` | Runs once; **`RustSys lec` runs 2× total** (Run #1 post-synth, Run #2 post-route). | `sv2v` + `Verilator` + `Yosys` + `ABC` + `OpenRAM` |
| **2. Floorplan, Macro Place & PDN** | Resolves die/core area and standard-cell rows, runs simulated-annealing auto macro placement (`macro-place`) with halos & `cut-rows`, inserts well-taps/endcaps, and builds single- or multi-VDD power grids (`pdn`). | `RustROAD` | Single deterministic pass generating the exact-`i64` DBU physical canvas (or re-run on floorplan iteration). | `OpenROAD` floorplan / macro-place / PDN |
| **3. Place, CTS & Timing ECO** *(Loop 1)* | Runs electrostatic global placement + legalization, builds balanced clock trees (CTS), evaluates multi-corner TT/SS/FF timing, and resizes/buffers cells to fix setup, hold, max-cap, max-slew & fanout DRVs. | `RustROAD` + `RustSTA` | **Repeats 2–4×** (`Place/CTS ↔ STA ↔ In-Memory Resizer`) sharing zero-clone `Arc<TimingLib>` in memory (`3.04×–3.15×` faster per ECO loop). | `OpenROAD` GPL/DPL/CTS/Resizer + `OpenSTA` |
| **4. Routing & Antenna Closure** *(Loop 2)* | Runs congestion-aware global routing, multi-pass rip-up & reroute detailed routing (`0` routing DRC), process-order antenna checks, and diode / metal layer-jumper repair (`close-antenna`). | `RustROAD` | **Multi-pass rip-up & reroute** + **antenna closure loop** until `0` antenna violations (**`14.3×–42.3×` faster** than OpenROAD 26Q4 on Apple M6). | `OpenROAD` GRT / TritonRoute / RepairAntennas |
| **5. RCX, Signoff STA, Power & IR/EM** *(Loop 3)* | Extracts 2.5D/3D interconnect R & C to IEEE 1481 SPEF, runs full signoff STA (multi-corner TT/SS/FF + Exact CPPR + SI/crosstalk + CCS), computes VCD/SAIF power, and solves static/transient IR-drop & EM. | `RustRCX` + `RustSTA` + `RustROAD` | **Post-route ECO loop**: if real extracted SPEF or IR-drop exposes any timing/DRV/power-grid failure, loops back to targeted ECO buffering/rerouting. | `OpenRCX` + `OpenSTA` + `OpenROAD PSM` |
| **6. GDSII Export & Parallel Signoff** *(Loop 4)* | Streams DBU-exact GDSII/LEF/metal-fill, then verifies layout & netlist in parallel: **LEC #2** (`RustSys`), gate+SDF sim (`RustSim` → streams VCD back into Stage 5 Power & IR-drop!), fused `RustDRC` (`main+ant+LU`), device `RustLVS`, and exact-DBU XOR + heatmap overlays (`RustLayout`). | `RustROAD` + `RustDRC` + `RustLVS` + `RustSim` + `RustLayout` + `RustSys` | Runs in parallel (`--verify native` or `--verify referee`), emitting `manufacturability.json` + `rustlayout.overlay.v1` coordinates. | `Magic` + `KLayout` + `Netgen` + `iverilog` + `ABC` |

---

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/rusteda-banner.svg">
  <img src="docs/assets/rusteda-banner.gif" alt="RustEDA native RTL-to-GDS pipeline: RTL and disk workspace feeding RustSys, RustROAD, and RustSTA to emit verified GDS and structured receipts" width="1200">
</picture>

---

## Built for Silicon Engineers & AI Agents

1. **Zero-Python, zero-daemon closed loops with self-documenting schemas**: Generate validated starter configs in one command (`rusteda flow init-config`, `rusteda flow schema`, `rusteda flow steps`, `rustroad schema`, `rustsram schema` / `init-spec`), run end-to-end with content-addressed step caching (`--from`, `--to`, `--only`, `--skip`), and inspect results via `rusteda flow status` (read-only exit code `0`, separating setup/hold timing from DRV-only findings). Blind AI-agent RTL-to-GDS benchmarks dropped turns by **51.6%** (`31 → 15` turns) with **10/10** engines passing standalone.
2. **Unified CLI & Task-/Hardware-Aware `--device auto` (Guaranteed CPU Fallback)**: All **13** modular engines plus `rusteda` / `rusteda-ams` share global `--device <auto|cpu|gpu|metal|cuda>` (default **`auto`**, honoring `$RUSTEDA_DEVICE`), `--threads 0` (all logical CPUs), `--format <text|json>`, `-q`/`--quiet`, `-v`/`--verbose`, and case-insensitive PDK aliases. `--device auto` keeps small/latency-bound E2E stages on CPU (`0% GPU`), engages **Apple Silicon Metal** or **NVIDIA CUDA** on GPU-favorable standalone/large kernels, and **always falls back safely to pure-Rust CPU** whenever neither Metal nor CUDA is present.
3. **Optimistic concurrency & honest, hash-bound receipts**: Every mutating command acquires `workspace.lock`, requires `--base-rev <rev>` (`REVISION_CONFLICT` on stale state), emits bounded `rusteda.v1` JSON with shell-safe handles (`rev3`, `path1`, `sel1`), shares live mmap `.rbin` views with `RustEDA Studio`, and records SHA-256 hashes, analysis scope, and explicit `unverified` verdicts whenever a check is omitted or a budget cap is reached.

[Flow Guide](docs/flows.md) · [RustEDA vs OpenROAD / LibreLane](docs/comparisons.md) · [FAQ](docs/faq.md) · [Executor Source](apps/crates/apps/rusteda-flow/src/exec/mod.rs)

---

## Quick Start

Baseline requirements: Linux or macOS (`arm64` / `x86_64`), Git, and Rust `>= 1.100.0` (works with any Cargo installation on `PATH` or `CARGO` — `rustup` is optional; Python 3.11+ is only needed for the optional `./dev` wrapper & docs build, while **zero Python is required at RTL-to-GDS runtime**).

```sh
# 1. Clone the superproject and all 13 engine submodules
git clone --recurse-submodules https://github.com/lab-emi/RustEDA.git
cd RustEDA

# 2. Check submodule pins, Cargo toolchain & shared foundation alignment
./dev doctor
./dev shared

# 3. Build the unified headless CLI & core pure-Rust RTL-to-GDS engines
./dev build RustEDA RustSys RustSTA RustROAD RustRCX RustDRC RustLVS RustLayout \
  --release --no-default-features --memory-mib 4096 --timeout 600
./rusteda --help

# 4. Generate a validated starter config (or inspect schema & pipeline stages)
./rusteda flow schema
./rusteda flow steps
./rusteda flow init-config --name my_core --pdk ihp-sg13g2 --pdk-root "$PDK_ROOT" \
  --rtl rtl/my_core.sv --lint --lec --layout-render --out design.json

# 5. Plan, execute (--device auto & --threads 0 default), and inspect a zero-Python flow
./rusteda flow plan --config design.json --output .work/my-run --verify native --format text
./rusteda flow run  --config design.json --output .work/my-run --verify native --device auto --format text
./rusteda flow status --output .work/my-run --format text
```

Build any standalone module directly inside bounded memory/timeout caps:

```sh
./dev build RustSys --release       # SV-2017 synthesis, lint, SAT/IC3 LEC
./dev build RustSTA --release       # Multi-corner STA, CPPR, SI, CCS, VCD power
./dev build RustROAD --release      # Macro-place, PDN, place, CTS, resize, route, IR, GDS
./dev build RustRCX --release       # 2.5D/3D RC extraction & field solvers
./dev build RustDRC --release       # Hierarchical+tiled DRC & antenna
./dev build RustLVS --release       # Device-level LVS & ERC
./dev build RustSim --release       # 4-state Verilog + IEEE 1497 SDF simulation
./dev build RustSRAM --release      # 3-PDK SRAM & register-file compiler
./dev build RustSpice --release     # Differentiable SPICE + 3-PDK OpenVAF OSDI
./dev build RustEMS --release       # Differentiable 2.5D/3D RF/mmWave & KiCad PCB EM
./dev build RustSchem --release     # Analog/RF & mixed-signal v2 schematic capture & plotter
./dev build RustLayout --release    # GPU GDSII/OASIS viewer, 3-PDK analog editor, PCells & XOR
```

See [Development Guide](docs/development.md) and [PDK Setup](docs/pdks.md).

---

## Frequently Asked Questions

- **Is RustEDA a drop-in alternative to OpenROAD / LibreLane / OpenLane?** Yes for standard open-PDK RTL-to-GDS flows on **IHP SG13G2**, **SKY130A**, and **GF180MCU D** using standard formats (`SV-2017`/`Verilog`, `SDC`, `Liberty`, `LEF/DEF`, `SPEF`, `GDSII`), delivering **`21.8×–29.1×` same-host Apple M6 E2E speedup (`8.83–19.72 s`, `0% GPU / 100% CPU`)** against the native `arm64` `OpenROAD 26Q4` + `Yosys` + `OpenSTA` + `KLayout` + `Magic` + `Netgen` stack with zero Python runtime overhead. You can also run any single RustEDA tool standalone inside an existing Yosys/OpenROAD/KLayout flow.
- **Does the 21.8×–29.1× end-to-end speedup use a GPU?** **No — 0% GPU (`100% pure-Rust CPU`).** Both `--device auto` and `--device cpu` produce bit-identical GDSII and SPEF outputs on all four multi-design chips. Apple M6 Metal GPU acceleration applies only to explicitly labeled standalone / large-scale kernels (`RustSpice` Ozaki-II FP64 & DF64 batch DC, `RustROAD` `≥ 250k`-node PDN IR-drop, `RustRCX` 3D-FD/3D-BEM, `RustLayout` interactive `wgpu`, etc.).
- **How does RustEDA verify silicon correctness without trusting its own code?** Every engine is audited against independent black-box external reference tools (`KLayout 0.30.13`, `Magic 8.3.703`, `Netgen 1.5.330`, `OpenSTA 3.2.0`, `Yosys 0.71`, `ABC 1.01`, `Verilator 5.054`, `iverilog 13.0`, `ngspice-47`) plus planted hostile mutant suites (`108` DRC, `60` LVS, `44` LEC, `33` lint, `20` XOR, `14` SDF, `10` PDN/IR mutants) with **0 false negatives** in Phase 10.

See the full [FAQ](docs/faq.md) and [Tool-by-Tool Comparison Matrix](docs/comparisons.md).

---

## Honest Scope & Known Limits

- **Foundry tapeout signoff**: Embedded `RustDRC` / `RustLVS` decks record **0 false negatives** against KLayout, Magic, and Netgen — passing full-chip `14/14` native signoff across all four 2026-12-07 multi-design cores while conservatively flagging a few stock-foundry stdcell internal rules on IHP DFFs / GF180 contacts and external CTS-suffixed clock labels; official foundry tapeout signoff still uses the foundry's official rule decks (`--verify referee`).
- **Same-host benchmark scope**: All published benchmarks in this repository are measured on a single Apple M6 Mac (`12` cores, `32 GiB` UMA, `macOS 27.2.1 arm64`). On identical `sg13g2_stdcell` and `sky130_fd_sc_hd` libraries, RustEDA wins decisively on speed (`21.8×–29.1×`), peak RSS (`1.14×–1.56×`), Fmax (`+8.8%` to `+39.0%`), DRV closure (`0/0/0`), and antenna closure (`0`), while native OpenROAD+Yosys currently achieves `4.1%–13.9%` smaller non-filler area and shorter WL on 3 of 4 designs.
- **Large-SoC detailed routing & cross-PDK `--infer-sram` flow**: `106k–526k` cell scale is verified through `macro-place`, `pdn`, `import-pdk`, `place`, and `export-lef` (`≤ 540.5 MiB` RSS); full 100k+ detailed routing remains an active engineering track. Standalone 3-PDK `RustSRAM` is certified on IHP, SKY130A, and GF180MCU D, while full `rusteda flow --infer-sram` closure is certified on IHP SG13G2 (with SKY130A/GF180MCU D flow-profile wiring in progress).

See [Qualification Scope](docs/verification.md) and [Provenance](docs/provenance.md).

## License

Apache-2.0 — see [LICENSE](LICENSE). External reference tools, PDKs, rule decks, and benchmark RTL retain their own licenses and are invoked strictly as black-box executables over standard file formats.
