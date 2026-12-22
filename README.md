<p align="center">
  <img src="docs/assets/rusteda-wordmark.svg" alt="RustEDA — AI-native RTL-to-GDS in Rust" width="360">
</p>

<p align="center">
  <strong>Clean-room, 100% pure-Rust open-source RTL-to-GDS, Analog/RF &amp; Mixed-Signal ASIC suite — 21.1×–28.9× faster end-to-end than the native OpenROAD 26Q4 + Yosys + OpenSTA + KLayout + Magic + Netgen stack on the exact same Apple M6 host (8.7–18.8 s · 0% GPU / 100% CPU empirically audited · zero Python), plus RFIC PA (HB/PSS/load-pull + layout-EM) &amp; 3-PDK mixed-signal flows.</strong><br>
  13 modular Rust submodules (12 engines + <code>RustEDA-Common</code>) · Three open PDKs (<code>IHP SG13G2</code> · <code>SKY130A</code> · <code>GF180MCU D</code>) · 12.8×–41.8× faster routing &amp; 33.4×–53.4× same-GDS DRC · <code>rusteda-ams</code> + <code>RustSchem</code> + <code>RustLayout</code> + <code>rf-extract</code>/<code>rf-opt</code> · Audited by 11 external referees<br><br>
  <a href="https://lab-emi.github.io/RustEDA/">Documentation</a> ·
  <a href="#the-rusteda-ecosystem">Ecosystem</a> ·
  <a href="#benchmarks-same-host-apple-m6-beating-amdahls-law">Same-Host Benchmarks</a> ·
  <a href="#4-mixed-signal-analog--digital-flow-2020-gates-verified">Mixed-Signal &amp; RFIC</a> ·
  <a href="#gpu-participation-cpu-only-e2e-vs-metal-gpu-kernels">CPU vs. GPU Audit</a> ·
  <a href="#how-the-rtl-to-gds-flow-works-stages--iterative-loops">Flow &amp; Loops</a> ·
  <a href="#quick-start">Quick Start</a> ·
  <a href="https://lab-emi.github.io/RustEDA/comparisons/">vs OpenROAD</a> ·
  <a href="https://lab-emi.github.io/RustEDA/llms.txt">llms.txt</a> ·
  <a href="LICENSE">Apache-2.0</a>
</p>

---

## The RustEDA Ecosystem

**RustEDA** is a complete, clean-room **open-source ASIC design and EDA suite written in Rust** — a fast, deterministic, single-binary alternative to legacy C++/Tcl/Python open-source silicon flows (**LibreLane / OpenLane**, **Yosys + ABC**, **OpenROAD**, **OpenSTA**, **OpenRCX**, **Magic**, **KLayout**, **Netgen**, **Icarus Verilog**, **OpenRAM**, **ngspice**, **Qucs-S**, and **AWS Palace**). Every engine runs **standalone** over standard formats (`SystemVerilog`, `Verilog`, `Liberty`, `SDC`, `LEF/DEF`, `SPEF`, `SDF`, `SPICE/CDL`, `Touchstone .sNp`, `VCD/SAIF`, `GDSII`, `OASIS`) or **end-to-end** through `rusteda flow run`.

<p align="center">
  <img src="docs/assets/rusteda-ecosystem.svg" alt="Complete RustEDA ecosystem map: RustEDA CLI/Flow/AMS, RustEDA Studio, all 12 engine submodules (RustSchem, RustSys, RustSim, RustROAD, RustSRAM, RustEMS, RustSTA, RustRCX, RustSpice, RustDRC, RustLVS, RustLayout), and the shared RustEDA-Common foundation with Apple M6 same-host benchmarks and CPU vs Metal GPU tags" width="1200">
</p>

| Component | Role in the Flow | Replaces / Compares With | Headline Same-Host Apple M6 Result (2026-12-22) | Compute / GPU | Repo |
| --- | --- | --- | --- | :---: | --- |
| **RustEDA CLI, Flow &amp; `rusteda-ams`** | Zero-Python declarative DAG (`rusteda.design.v1`), RFIC `rf-extract` / `rf-opt` (`rusteda-rf-contract`), Tier 0–3 Virtual Abstracts &amp; `rusteda sync`, lock-step SPICE+HDL `rusteda-ams` co-sim, fused DRC &amp; parallel signoff, `--base-rev` locking &amp; JSON receipts | LibreLane / OpenLane / commercial AMS | **`0` Python**, **`8.69–18.75 s` E2E (`21.1×–28.9×` same-host M6)**, `14/14` &amp; `16/16` mfg PASS; **`20/20`** Mixed-Signal gates (`4 fs` crossing, `2.86%` idle overhead) | **CPU (0% GPU)** | [`apps/`](docs/flows.md) |
| **RustEDA Studio** | Interactive hierarchy, critical timing cones, RTL cross-probing &amp; bi-directional `rusteda.focus.v1` | Custom GUI glue | Zero-daemon live mmap `.rbin` sync (`rev3`, `path1`, `sel1`) &amp; 3-tool semantic focus | **CPU** | [`apps/`](apps/docs/index.md) |
| **[RustSchem](https://github.com/lab-emi/RustSchem)** | Analog/RF &amp; mixed-signal v2 schematic capture (78 symbols, 13 plot modes, 93 expr fns), Paper &amp; Ink SVG/PDF/4K PNG, Razavi auto-layout, live RTL &amp; Verilog-A/OSDI import, 4 flagship 28 GHz PA flows, `RustSpice`/`RustEMS`/`rusteda-ams` co-sim &amp; xschem/Qucs-S/CDL interop | Qucs-S / xschem / Virtuoso Schematic | **`3.87–4.21 ms`** CLI, **`10.8 ms`** 4K PNG (CPU), **`1.30 ms`** P50 @ 25k devices (`767 FPS` Metal), **`9.13 ms`** auto-layout, **`6.1×–27.7×`** vs `qucs-s`, **`6.42e-15`** AC vs `ngspice-47` | **CPU** *(CLI/render/plot)* · **Metal GPU** *(`wgpu` canvas)* | [`modules/RustSchem`](modules/RustSchem) |
| **[RustSys](https://github.com/lab-emi/RustSys)** | Raw SV-2017 synthesis, RTL lint, `--infer-sram` &amp; SAT/IC3 formal LEC | Yosys + ABC + `sv2v` + Verilator lint | **`1.08×–6.61×`** vs native Yosys 0.71+ABC (`0.48–0.60 s`, `0% GPU`), `33/33` lint, `24/24` LEC | **CPU (0% GPU)** *(opt-in Metal)* | [`modules/RustSys`](modules/RustSys) |
| **[RustSim](https://github.com/lab-emi/RustSim)** | 4-state Verilog + IEEE 1497 SDF gate-level sim &amp; `O(1)` streaming VCD | Icarus Verilog (`iverilog`/`vvp`) | **`1.48×–2.46×`** wall (`1.52×–2.04×` sim), `8,257/8,257` records × 3 PDKs, `14/14` SDF suite | **CPU (0% GPU)** | [`modules/RustSim`](modules/RustSim) |
| **[RustROAD](https://github.com/lab-emi/RustROAD)** | Auto `macro-place`, multi-VDD `pdn`, placement, CTS, in-memory `resize`, route, antenna, IR/EM, native `wgpu` GUI (`rustroad view`/`bench`) &amp; GDSII | OpenROAD + Magic streamout/LEF | **`12.8×–41.8×`** route+ant vs OpenROAD 26Q4, **`237×`** Magic GDS, `106k/526k` scale, **`706 / 554 FPS`** GUI (`100k/526k` synthetic) | **CPU PnR** · **Metal GPU** *(`ir-drop ≥250k` / `wgpu` GUI)* | [`modules/RustROAD`](modules/RustROAD) |
| **[RustSRAM](https://github.com/lab-emi/RustSRAM)** | 3-PDK drawn-periphery SRAM (`1P`/`2P`/`1R1W`) &amp; multi-port regfile compiler | Prebuilt IHP IP / OpenRAM | **`94/94`** measured 1P (`14` unmeasured) &amp; **`58/58`** 2P (`2` unmeasured) wins (`0` losses), `0` legacy calls, `8192×32` mux-8 | **CPU (0% GPU)** | [`modules/RustSRAM`](modules/RustSRAM) |
| **[RustSTA](https://github.com/lab-emi/RustSTA)** | Multi-corner STA, Exact CPPR, generated clocks, PVT×RC, SI/crosstalk, CCS &amp; VCD/SAIF power | OpenSTA | **`1.73×–2.61×`** 3-corner signoff (`1.09–3.13 s`), **`≤ 0.30 ps`** Phase 10 TT/SS parity | **CPU** *(Metal 722k resident kernel `8.1/5.6 ms`)* | [`modules/RustSTA`](modules/RustSTA) |
| **[RustRCX](https://github.com/lab-emi/RustRCX)** | 2.5D track-sweepline DEF &amp; hier. GDS extraction, native 3D FD/BEM, 2D FVM &amp; TICER | Magic / KPEX / OpenRCX | **`21×–80×`** Magic &amp; **`115×–263×`** KPEX stdcells (`5.0–14.3 ms`), **`42.5 ms`** 53k DEF, **`0.173 s`** 30.8k-FET hier. device ext (`6.18 s` flat 2.5D+FVM) | **CPU 2.5D** *(Metal `3d-fd`/`3d-bem`)* | [`modules/RustRCX`](modules/RustRCX) |
| **[RustEMS](https://github.com/lab-emi/RustEMS)** | Differentiable 2.5D/3D EM (3D thick-metal PEEC, conformal RWG-MPIE, stratified 2D `pFFT`, AAA AFS, Hamiltonian VF) for RFICs, bondwires &amp; KiCad RF PCBs | AWS Palace / openEMS / Sonnet | **`55–308 ms`** IC (**`806×–7,767×`** vs stored 3D Palace O2; `29×–194×` RWG), `0.11%–0.67%` `L`, `9.52 s` 16-port `pFFT`, **28 GHz LNA (`\|ΔS21\| = 0.106 dB`) &amp; KiCad BPF (`0.034 dB`) RSI** | **CPU sweeps/`pFFT`** · **Metal GPU** *(batched LU `2.52×–3.28×` vs 8T)* | [`modules/RustEMS`](modules/RustEMS) |
| **[RustSpice](https://github.com/lab-emi/RustSpice)** | Differentiable SPICE, live 3-PDK OpenVAF OSDI, KLU-class LU, `.hb`/`.pss`/load-pull/SOA RF, adjoints &amp; Metal FP64 | ngspice-47 (SPARSE 1.3 &amp; KLU) | **`1.85×–10.52×`** (**`69/69`** wins, median **`2.97×`**, `0` losses), `22/22` OSDI (`≤ 0.089%`), **`583.7 GFLOP/s`** Ozaki-II, **`1.35M–1.39M corners/s`** DF64 DC | **CPU SPICE** · **Metal GPU** *(Ozaki/Batch `--device auto`)* | [`modules/RustSpice`](modules/RustSpice) |
| **[RustDRC](https://github.com/lab-emi/RustDRC)** | Hierarchical + Hilbert halo-tiled GDSII/OASIS DRC, fused `--suite-out`, antenna, density &amp; latch-up | KLayout DRC / Magic DRC | **`33.4×–44.5×`** vs KLayout deep &amp; **`53.4×`** vs Magic on identical GDS (`1.53–6.01 s`), **`0.396 s`** 503k-shape SRAM, `108/108` mut., `0` FN | **CPU (0% GPU)** *(Metal density)* | [`modules/RustDRC`](modules/RustDRC) |
| **[RustLVS](https://github.com/lab-emi/RustLVS)** | Hierarchical device-level LVS (GDS/CDL vs powered Verilog) &amp; ERC | KLayout LVS / Netgen | **`8.6×–10.7×`** vs official KLayout full LVS on identical IHP GDS (`2.55–6.38 s`; `6.8×–8.7×` vs OSS GDS), `30/30` parity, `60/60` mut. | **CPU hier.** *(Metal flat 1-WL)* | [`modules/RustLVS`](modules/RustLVS) |
| **[RustLayout](https://github.com/lab-emi/RustLayout)** | Pure-Rust `wgpu` + Rayon CPU GDSII/OASIS viewer, editable `.rlayout` analog/RF workbench (3-PDK + RF PCells, EM ports, RF router, live DRC, SDL/ECO, Tier 2 LEF), `.rlay` cache, exact-DBU XOR &amp; `rusteda.focus.v1` | KLayout Viewer / Editor / XOR | **`272–289 FPS`** Retina GPU (`1–2 GiB`), **`1.34×–11.95×`** parse, **`4.75×–50.9×`** 4K PNG vs KLayout (`4.09×–43.9×` excl. startup), **`0.10 ms`** `.rlay` reopen, `20/20` XOR | **Metal GPU** *(view/bench)* · **CPU** *(CLI/edit/parse/XOR)* | [`modules/RustLayout`](modules/RustLayout) |
| **[RustEDA-Common](https://github.com/lab-emi/RustEDA-Common)** | Pinned 5-crate foundation: arenas, tri-PDK parsers, mmap `.rbin`, lazy-probe Metal/CUDA compute &amp; 6D `--device auto` | Shared C++/Tcl/OpenDB glue | Lazy GPU probing (`0 ms` GPU init penalty on CPU/small jobs), zero `Rc<RefCell>`, zero daemons, `rusteda.v1` JSON | **CPU / Metal / CUDA** | [`modules/RustEDA-Common`](modules/RustEDA-Common) |

---

## Benchmarks: Same-Host Apple M6 & Beating Amdahl's Law

All primary benchmarks in this repository are measured **exclusively on a single Apple M6 Mac** (`12` cores, `32 GiB` UMA, `macOS 27.3 arm64`, pinned LLVM `rustc 1.100.0`) with **zero cross-host comparisons**, **zero Docker**, and **zero Python wrapper overhead** penalizing the open-source competitor, using the tracked reproducible harness [`scripts/bench_m6_same_host.py`](scripts/bench_m6_same_host.py).

By **Amdahl's Law** ($S_{\text{total}} = \frac{1}{(1 - f) + f / s}$), accelerating synthesis alone yields just **`1.01×`** end-to-end speedup on `ihp_aes_core` because **detailed routing (`50.0%`)** and **KLayout DRC + Antenna + full LVS (`45.6%`)** account for **`95.6%`** of the native open-source stack's `526.56 s` runtime. Rebuilding **every stage** in pure Rust breaks both walls simultaneously:

<p align="center">
  <img src="docs/assets/rusteda-amdahl-breakdown.svg" alt="Same-host Apple M6 (12T, 0% GPU audited) Amdahl's Law breakdown on ihp_aes_core: 526.56 s native OpenROAD 26Q4 + Yosys + OpenSTA + KLayout DRC/LVS vs 18.75 s RustEDA (28.1x E2E), stage zoom-in, Amdahl ceiling proof, and all four 21.1x–28.9x same-host multi-design speedups" width="1200">
</p>

### 1. Same-Host Apple M6 Head-to-Head Across 4 Designs & 2 PDKs (`12T` · `0% GPU` / `100% CPU`)

Both RustEDA and the native `arm64` open-source stack (`Verilator 5.054` + `Yosys 0.71/ABC` + official unmodified `OpenROAD 26Q4` + `OpenRCX` + `OpenSTA 3.2.0` + `KLayout 0.30.13` `deep`/`no_recommended=true` & official IHP `sg13g2.lvs` `net_only=false` + `Magic 8.3.703` `-rcfile sky130A.magicrc` `drc(full)` + `Netgen 1.5.330`) ran sequentially on the **exact same Apple M6 Mac** using **SHA-256-identical PDK files**, **identical SDC constraints** (`50.0 ns` clock, `5 ns` IO delay, plus `set_max_fanout 16 [current_design]` on SKY130A), **identical Liberty voltage corners** (IHP `1.35/1.50/1.65 V`, SKY130A `1.60/1.80/1.95 V`), and `12` threads (receipt: [`apple-m6-same-host-20261222.json`](docs/benchmarks/apple-m6-same-host-20261222.json); archive [`2026-12-07`](docs/benchmarks/apple-m6-same-host-20261207.json)):

| Target (`PDK` / `SCL`) | Native M6 Open-Source E2E (RTL→GDS) | RustEDA M6 12T E2E (RTL→GDS) | **Same-Host Speedup (E2E / GDS)** | Peak RSS (RustEDA / OSS) | Compute / GPU | QoR & Independent OpenSTA 3.2.0 / Signoff Audit |
| --- | ---: | ---: | ---: | ---: | :---: | --- |
| **`ihp_picorv32_top`** (`ihp-sg13g2` / `sg13g2_stdcell`) | `442.66 s` (`258.33 s`) | **`15.30 s`** (`9.79 s`) | **`28.9×`** / **`26.4×`** | **`2,369`** / `3,630 MiB` (`1.53×`) | **0% GPU (audited)** | **`+15.3%`** SS 1.35V Fmax, **`0/0/0` DRVs** vs `1,672/18/1`, `0/0` KL DRC/Ant, KL LVS & CEC PASS¹ (`14/14` mfg) |
| **`ihp_aes_core`** (`ihp-sg13g2` / `sg13g2_stdcell`) | `526.56 s` (`272.39 s`) | **`18.75 s`** (`11.70 s`) | **`28.1×`** / **`23.3×`** | **`2,977`** / `3,174 MiB` (`1.07×`) | **0% GPU (audited)** | **`+29.5%`** SS 1.35V Fmax, **`0/0/0` DRVs** vs `107/124/4`, **`0`** vs `170` KL Ant, KL LVS & CEC PASS (`14/14`, `flow_ok`) |
| **`ihp_sha256_core`** (`ihp-sg13g2` / `sg13g2_stdcell`) | `241.52 s` (`124.83 s`) | **`8.69 s`** (`5.76 s`) | **`27.8×`** / **`21.7×`** | **`1,440`** / `2,290 MiB` (`1.59×`) | **0% GPU (audited)** | **`−7.0%` WL**, **`+60.8%`** SS 1.35V Fmax, **lower power**, **`0/0/0` DRVs** vs `14/42/1`, **`0`** vs `24` KL Ant, KL LVS & CEC PASS (`14/14`, `flow_ok`) |
| **`sky130_sha256_core`** (`sky130A` / `sky130_fd_sc_hd`) | `259.21 s` (`148.62 s`) | **`12.29 s`** (`8.81 s`) | **`21.1×`** / **`16.9×`** | **`1,285`** / `1,790 MiB` (`1.39×`) | **0% GPU (audited)** | **`+45.7%`** SS 1.60V Fmax, **`0/0/0` DRVs** vs `2,945/243/0`, **`0`** vs `125` Magic Ant, Netgen **`Circuits match uniquely.`** (`14/14`, `flow_ok`) |

¹ *Honest status & QoR trade-offs:* RustEDA wins decisively on **Fmax (`+15.3%` to `+60.8%` at matched SS corners)**, **matched SS DRV closure (`0/0/0` checked DRVs vs `14–2,945` slew / `18–243` cap violations; native `drv_status=partial` reflects unlimited top-level I/O ports with `0` unevaluated pins)**, **external antenna closure (`0` vs `0–170`, tied `0/0` on `picorv32`)**, **peak RSS (`1.07×–1.59×` lower)**, and **`21.1×–28.9×` turnaround**, while native OpenROAD+Yosys uses `3.6%–12.2%` less non-filler cell area (`+3.7%` to `+13.9%` in RustEDA, plus shorter WL on 3 of 4 designs; RustEDA wins WL `−7.0%` on `ihp_sha256_core`) because RustEDA's resizer adds buffer/upsize area to close DRVs and boost Fmax. On `ihp_picorv32_top`, physical manufacturability is `14/14 PASS`, but strict native `rusteda flow run` exits `flow_ok = false` strictly because `rustsys lec` reports `LEC004` on uninitialized `cpuregs` (`2,143/2,143` state bits, `0` CEX); `--assume-full-case --uninitialized-dont-care` and live Yosys 0.71 post-PnR CEC both pass. Full tables in [Same-Host Apple M6 Multi-Design Report](docs/benchmarks/multi-design.md).

### 2. Stage-by-Stage Same-Host Apple M6 Speedups (`ihp_aes_core`, `12T`, `0% GPU` Audited)

| Pipeline Stage | Native M6 Open-Source Stack | Share of OSS E2E | RustEDA (M6 12T) | Same-Host Speedup | Compute / GPU |
| --- | ---: | ---: | ---: | ---: | :---: |
| **Synthesis + Lint** (`Yosys 0.71+ABC` vs `RustSys`) | `4.08 s` | `0.8%` | **`0.64 s`** (`0.60 s` synth) | **6.4×** (`6.6×` synth) | CPU (0% GPU) |
| **Floorplan, Place, CTS &amp; Resizer** (`OpenROAD 26Q4` vs `RustROAD`) | `3.94 s` | `0.7%` | **`3.36 s`** | **1.17×** | CPU (0% GPU) |
| **Global + Detailed Route &amp; Antenna** (`OpenROAD 26Q4` vs `RustROAD`) | **`263.20 s`** | **`50.0%`** | **`7.25 s`** | **36.3×** | CPU (0% GPU) |
| **GDSII Streamout** (`KLayout` vs `RustROAD`; `Magic` on SKY130: `237×`) | `1.18 s` | `0.2%` | **`0.35 s`** | **3.4×** | CPU (0% GPU) |
| **Subtotal — RTL to GDS** | **`272.39 s`** | `51.7%` | **`11.70 s`** | **23.3×** | **CPU (0% GPU)** |
| **RCX + Power + IR Drop** (`OpenRCX+PSM` vs `RustRCX`/`RustROAD`) | `6.04 s` | `1.1%` | **`4.12 s`** | **1.47×** | CPU (0% GPU) |
| **3-Corner Signoff STA** (`3× OpenSTA 3.2.0` vs `RustSTA`) | `6.52 s` | `1.2%` | **`3.13 s`** | **2.08×** | CPU (0% GPU) |
| **Full-Chip DRC + Antenna** (`KLayout 0.30` deep vs fused `RustDRC`) | **`190.50 s`** (`200.68 s` same GDS) | **`36.2%`** | **`6.01 s`** | **31.7×** (**`33.4×`** same GDS) | CPU (0% GPU) |
| **Full-Chip Device LVS** (`KLayout` official full LVS vs `RustLVS+RCX`) | **`49.72 s`** (`55.01 s` same GDS) | **`9.4%`** | **`6.38 s`** | **7.8×** (**`8.6×`** same GDS) | CPU (0% GPU) |
| **Total End-to-End** *(RustEDA runs post-GDS signoff in parallel)* | **`526.56 s`** | `100%` | **`18.75 s`** | **28.1×** | **CPU (0% GPU)** |

### 3. Pure-Rust 3-PDK Closure, 9-Referee Parity & 100k–526k Scale (Phase 10 · Same Apple M6 Mac)

In [Phase 10](docs/benchmarks/phase10-pure-rust-campaign.md) (historical 2026-12-06 receipt on this Apple M6 Mac, **`0% GPU / 100% CPU`**, `python_subprocesses == 0`, `sv2v_invocations == 0`), the declarative flow was verified across **IHP SG13G2**, **SKY130A**, and **GF180MCU D**:

- **Live Integrated Full-Stack SoC (`infer_sram + macro_place + pdn`)**: Closed **`16/16` PASS** on IHP `memory_top` in **`21.91 s`** and **`59.02 MiB` peak RSS** (`0/103` DRC, `0/28` antenna, `0` LVS mismatches, `0` PDN violations, `0.1225%` IR drop, `71.2 µW` VCD-annotated power). Raw SV-2017 `--infer-sram` cut stdcells **`24.55×`** on `sv_sram_soc` (`15/15 PASS`) and **`81.1×`** stdcells / **`127.7×`** VCD power on `memory_top` vs behavioral flip-flops.
- **0 False Negatives Across 9 External Referees** (`15` primary + `6` larger multi-thousand-cell SV-2017 runs, `≤ 601.3 MiB` RSS; note: **3/15** primary and **0/6** larger closed native `ok: true` due to conservative native DRC/LVS over-flagging on stock foundry stdcell internals/CTS labels, while external referees confirmed **15/15** LVS match and **0** DRC/antenna false negatives): `KLayout 0.30.13`, `Magic 8.3.703`, `Netgen 1.5.330` (`15/15` LVS), `OpenSTA 3.2.0` (`20/20` clocked corners within **`0.2978 ps`**), `Yosys 0.71` + `ABC 1.01` (`30/30` LEC), `Verilator 5.054` (`15/15`), `iverilog 13.0`/`vvp` (`15/15`), and `ngspice-47` (`22/22` live 3-PDK OpenVAF OSDI fixtures `≤ 0.089%` at `1.71×–6.05×` speedup).
- **100k–526k Hierarchical Scale (`RustROAD`)**: `106,161` stdcells + 16 foundry SRAMs (`333,250` placed cells w/ fillers) placed in **`3.24 s @ 4T`** (`540.5 MiB` peak RSS, bit-exact `1/2/4T`); `526,080` equivalent cells (`20×` hardened `25k`-cell `export-lef` blocks + `25.6k` top glue) placed in **`1.16 s`** (`356.4 MiB` peak RSS). Auto `rustroad macro-place` beat hand-placed references by **−2.0% to −25.5% HPWL** and **+18.0% to +19.9% Fmax** (`0/103` DRC).

[Full Apple M6 Benchmarks](docs/benchmarks.md) · [Same-Host Multi-Design Report](docs/benchmarks/multi-design.md) · [Phase 10 3-PDK Campaign](docs/benchmarks/phase10-pure-rust-campaign.md)

### 4. Mixed-Signal Analog + Digital Flow (`20/20` Gates Verified) & RFIC PA Flow

RustEDA closes both a **pure-Rust mixed-signal IC flow** and an **RFIC power-amplifier / layout-EM flow**:

- **Mixed-Signal Flow (`RustSchem` v2 + `rusteda-ams` + Virtual Abstracts + `RustLayout`)** ([Mixed-Signal Guide](docs/mixed-signal.md) · [Receipt](docs/benchmarks/mixed-signal-receipt.json)):
  - **8-Bit IHP SG13G2 SAR ADC (`Bench B`) — All 4 Views `256/256` Exact Codes (`0` missing, `max_code_error = 0` on single-midpoint per-code stimulus)**: Functional SV + OpenVAF OSDI, Transistor PSP103, Timed Routed IHP Gates + **genuine Liberty NLDM SDF 3.0** (`rustsys lec` formal equivalent), and **Post-Layout Extracted PEX** (`RustLayout` 47-device GDS → `RustRCX` strict-15-port 2.5D PEX + Liberty SDF + 5/5 exact TICER `rcc`).
  - **Full-Chip Signoff & Zero-Churn Tier 1 → Tier 3 Promotion**: Virtual P&R closes with **zero drawn analog polygons** across all 3 PDKs (reducing pin HPWL by **28.6%–36.2%**; hard-blocking `< Tier 3` macros at signoff with `RSCHEM_VIRTUAL_MACRO_UNRESOLVED`). Promoting the DRC/LVS/PEX-verified `sar_analog` macro via `rusteda abstract promote --run-checks` and `rusteda sync --target road` closes full-chip signoff (**`29/29`** steps green, full-chip `RustDRC` **`0/103`** main / **`0/28`** ant / **`0/2`** latchup, full-chip `RustLVS` **PASS** `1,681` devices / `812/812` nets) with **0 edits to `design.json`** and **0 P&R re-runs (`7/7` cached)**.
  - **Co-Simulation Precision, Overhead, Scale & 3-PDK Parity**: `Bench A` RC+Schmitt achieves **`4 fs`** smooth / **`607 fs`** prod crossing error and **`10/10`** byte-identical `[1, 4, 8]T` runs; `Bench C` Digitally-Assisted LDO (RTL + Routed IHP Gates + real Liberty SDF, formal LEC equivalent) regulates **`0.9008 V`** at bang-bang limit-cycle `trim_code = 41` (RTL `0.9033 V`, `trim = 42`); dedicated bridge-harness overhead measures **`2.86%`** idle (`≤ 5%`) and **`11.92%`** active (`≤ 20%`), scaling to **1,024** bridge lanes (`9.3 ms`) and **5.44M** digital events (`351.7 ms`); `Bench D` verifies bidirectional open-drain + `AMS_BIDIR_CONTENTION`; foundry transistor sweeps hit **`256/256`** codes across **IHP SG13G2 (`1.2 V`), SKY130A (`1.8 V`), and GF180MCU D (`3.3 V`)**.
- **RFIC Power Amplifier & Layout-EM Flow (`rusteda-rf-contract` + `rusteda flow rf-extract` / `rf-opt`)** ([RFIC PA Flow Guide](modules/RustSchem/docs/rfic-pa-flow.md)):
  - Unites **`RustSpice`** large-signal RF analyses (`.hb` harmonic balance, `.pss` shooting, load-pull sweeps, SOA monitors, two-tone IM3), **`RustLayout`** RF PCells (`npn13G2*`, dual-gate/guard-ring RF MOS, varactors, EM ports & RF router), **`RustEMS`** differentiable PEEC/RWG-MPIE extraction (`rusteda flow rf-extract` with atomic SHA-256 cache & strict LVS/RCX gates), **`rusteda flow rf-opt`** chained `RustLayout → RustEMS → RustSpice` adjoint optimization, and **`RustSchem`** (`rustschem match` + 5 RF plot modes) across four 28 GHz IHP SG13G2 flagship PAs (Cascode, Diff Neutralized, Class-F, Doherty).

---

## GPU Participation: CPU-Only E2E vs. Metal GPU Kernels

Every RustEDA binary defaults to **`--device auto`** (honoring `$RUSTEDA_DEVICE`, backed by `rusteda-compute`'s lazy-probing 6-dimensional `HardwareProfile × WorkloadProfile` scheduler with guaranteed pure-Rust CPU fallback and zero GPU-init penalty on CPU/small-job runs). On this **Apple M6 Mac (`12C CPU + Apple M6 Metal GPU, 32 GiB UMA`)**:

- **End-to-End Multi-Design RTL-to-GDS Pipeline (`21.1×–28.9×` speedup above) → `0% GPU` (`100% pure-Rust CPU`, empirically audited):** Audited across all 29 step receipts and device-reporting artifacts (`synth/synthesis.json:map_backend = "cpu"`, `ir_drop/{power,ground}.json:device = "cpu"`, `0` GPU steps) plus bit-identical GDSII and SPEF SHA-256 hashes between `--device auto` and `--device cpu` across all four chips (`auto` vs `cpu`: `8.69/8.81 s`, `15.30/15.24 s`, `18.75/18.83 s`, `12.29/12.26 s`).
- **Standalone / Large-Scale Kernels Using Apple M6 Metal GPU (explicitly separated from E2E):**
  - **`RustSpice` (Metal GPU under genuine `--device auto`, zero overrides)**: Fused Barrett **Ozaki-II FP64 DGEMM** reaches **`583.7 GFLOP/s`** (`235.5 ms` @ $n=4096$, **`1.62×`** vs 12T CPU / **`9.13×`** vs 1T, `1.51e-15` rel. err; `auto` picks CPU for $n \le 512$ and Metal for $n \ge 1024$) and **Metal DF64 Batched DC Newton** hits **`1.35M–1.39M corners/s`** (`96.8 ms` / `131k` diode supply corners, **`2.29×–2.33×`** vs 12T CPU; `1.60×` on 16k diode MC; the `rusteda-compute` cost model keeps small batches and 100-stage CMOS chains on CPU without initializing Metal, matching our direct Metal calibration where CMOS is slower on Metal). *(Standalone transient/OSDI SPICE `69/69` wins & `22/22` OSDI are **100% CPU, 0% GPU**.)*
  - **`RustROAD` (Metal GPU on `≥ 250k`-node PDNs & `wgpu` GUI)**: Automatic mixed-precision **Metal CSR-PCG `ir-drop`** activates at 250k-node PDNs (**`3.30×`** vs 12T CPU / **`4.02×`** vs 2T, `1.11e-16 V` diff); offscreen synthetic `wgpu` GUI `rustroad bench` hits **`706.2 FPS` (`1.42 ms` P50) at 100k cells** and **`553.8 FPS` (`1.81 ms` P50) at 526k cells**. *(All PnR stages & in-flow `< 250k`-node IR-drop are **100% CPU, 0% GPU**.)*
  - **`RustRCX` (Metal GPU on large 3D field solvers)**: Metal multi-RHS **`3d-fd`** PCG and **`3d-bem`** batched matvec. *(All 2.5D DEF/GDS stdcell, DEF, and SRAM extractions are **100% CPU, 0% GPU**.)*
  - **`RustEMS` (Metal GPU on batched dense complex LU)**: Live Metal batched simdgroup complex LU + `f64` iterative refinement (`batch = 8`, `N = 1,536–2,560`) solves in **`123.7–411.1 ms`** vs `311.9–1,349.7 ms` `8T` CPU (**`2.52×–3.28×`**, `max rel err = 3.40e-14`). *(Multi-frequency IC/PCB sweeps, 16-port `pFFT`, and both 28 GHz LNA & KiCad BPF RSI loops run **100% CPU, 0% GPU**.)*
  - **`RustSchem` (`wgpu` Metal GPU for interactive/multi-frame canvas)**: **`1.30 ms` P50 (`767 FPS`)** with 25k devices at Retina `3024×1964` (`0.52 ms` at 1k). *(CLI startup `3.87–4.21 ms`, SVG/PDF/4K PNG `4.98–10.8 ms`, auto-layout `9.13 ms`, 10M-pt mipmap plotter `5,779 FPS`, and `rusteda-ams` co-sim are **100% CPU, 0% GPU**.)*
  - **`RustLayout` (`wgpu` Metal GPU for interactive/multi-frame rendering)**: **`289 FPS` (`3.46 ms` P50)** on `flat_fill_2gb`, **`272 FPS` (`3.68 ms` P50)** on `hier_sram_1gb`, and **`111.1 FPS`** GPU XOR on `soc_100mb`. *(Headless 4K CPU `render`, GDS/OASIS parsing, `.rlay` reopen, `.rlayout` editing/PCells/SDL, and exact-DBU XOR are **100% CPU, 0% GPU**.)*
  - **`RustSTA` / `RustLVS` / `RustSys` / `RustDRC` (large/opt-in Metal kernels)**: `RustSTA` 722k-node Metal DF64 **`8.1 ms`** / F32 **`5.6 ms`** resident kernel vs `9.2 ms` 12T / `54.4 ms` 1T CPU (one-shot totals incl. transfer `48.3/43.3 ms` vs `39.6 ms` CPU), `RustLVS` large flat Metal 1-WL, `RustSys` opt-in Metal priority-cut map, and `RustDRC` exact-`u64` sliding-window density. *(All standard E2E runs stay **100% CPU, 0% GPU**.)*
  - **`RustSim` &amp; `RustSRAM`**: **100% CPU (0% GPU)**.

---

## How the RTL-to-GDS Flow Works (Stages & Iterative Loops)

A real ASIC RTL-to-GDS flow is **not a single straight line** — several stages execute multiple times inside iterative closure loops until timing, electrical limits (DRVs), routing congestion, antenna ratios, IR drop, and physical DRC/LVS all converge simultaneously.

<p align="center">
  <img src="docs/assets/rusteda-rtl2gds-flow.svg" alt="Six-stage RustEDA RTL-to-GDS flowchart showing owning modules (RustSys, RustSRAM, RustROAD, RustSTA, RustRCX, RustDRC, RustLVS, RustSim, RustLayout) and all four iterative closure loops plus VCD activity feedback" width="1200">
</p>

| Stage | What Happens | Owning Module(s) | Repeats / Iterative Loop Behavior | Legacy Equivalent |
| --- | --- | --- | --- | --- |
| **1. Front-End, Auto-SRAM &amp; LEC #1** | Lints raw SystemVerilog-2017, elaborates &amp; synthesizes AIGs into PDK standard cells (`--goal delay` or `area`), infers behavioral RAMs into compiled hard SRAM macros (`--infer-sram`), and proves post-synth equivalence vs golden RTL. | `RustSys` + `RustSRAM` | Runs once; **`RustSys lec` runs 2× total** (Run #1 post-synth, Run #2 post-route). | `sv2v` + `Verilator` + `Yosys` + `ABC` + `OpenRAM` |
| **2. Floorplan, Macro Place &amp; PDN** | Resolves die/core area and standard-cell rows, runs simulated-annealing auto macro placement (`macro-place`) with halos &amp; `cut-rows`, inserts well-taps/endcaps, and builds single- or multi-VDD power grids (`pdn`). | `RustROAD` | Single deterministic pass generating the exact-`i64` DBU physical canvas (or re-run on floorplan iteration). | `OpenROAD` floorplan / macro-place / PDN |
| **3. Place, CTS &amp; Timing ECO** *(Loop 1)* | Runs electrostatic global placement + legalization, builds balanced clock trees (CTS), evaluates multi-corner TT/SS/FF timing, and resizes/buffers cells to fix setup, hold, max-cap, max-slew &amp; fanout DRVs. | `RustROAD` + `RustSTA` | **Repeats 2–4×** (`Place/CTS ↔ STA ↔ In-Memory Resizer`) sharing zero-clone `Arc<TimingLib>` in memory (`3.04×–3.15×` faster per ECO loop). | `OpenROAD` GPL/DPL/CTS/Resizer + `OpenSTA` |
| **4. Routing &amp; Antenna Closure** *(Loop 2)* | Runs congestion-aware global routing, multi-pass rip-up &amp; reroute detailed routing (`0` routing DRC), process-order antenna checks, and diode / metal layer-jumper repair (`close-antenna`). | `RustROAD` | **Multi-pass rip-up &amp; reroute** + **antenna closure loop** until `0` antenna violations (**`12.8×–41.8×` faster** than OpenROAD 26Q4 on Apple M6). | `OpenROAD` GRT / TritonRoute / RepairAntennas |
| **5. RCX, Signoff STA, Power &amp; IR/EM** *(Loop 3)* | Extracts 2.5D/3D interconnect R &amp; C to IEEE 1481 SPEF, runs full signoff STA (multi-corner TT/SS/FF + Exact CPPR + SI/crosstalk + CCS), computes VCD/SAIF power, and solves static/transient IR-drop &amp; EM. | `RustRCX` + `RustSTA` + `RustROAD` | **Post-route ECO loop**: if real extracted SPEF or IR-drop exposes any timing/DRV/power-grid failure, loops back to targeted ECO buffering/rerouting. | `OpenRCX` + `OpenSTA` + `OpenROAD PSM` |
| **6. GDSII Export &amp; Parallel Signoff** *(Loop 4)* | Streams DBU-exact GDSII/LEF/metal-fill, then verifies layout &amp; netlist in parallel: **LEC #2** (`RustSys`), gate+SDF sim (`RustSim` → streams VCD back into Stage 5 Power &amp; IR-drop!), fused `RustDRC` (`main+ant+LU`), device `RustLVS`, and exact-DBU XOR + heatmap overlays (`RustLayout`). | `RustROAD` + `RustDRC` + `RustLVS` + `RustSim` + `RustLayout` + `RustSys` | Runs in parallel (`--verify native` or `--verify referee`), emitting `manufacturability.json` + `rustlayout.overlay.v1` coordinates. | `Magic` + `KLayout` + `Netgen` + `iverilog` + `ABC` |

---

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/rusteda-banner.svg">
  <img src="docs/assets/rusteda-banner.gif" alt="RustEDA native RTL-to-GDS pipeline: RTL and disk workspace feeding RustSys, RustROAD, and RustSTA to emit verified GDS and structured receipts" width="1200">
</picture>

---

## Built for Silicon Engineers & AI Agents

1. **Zero-Python, zero-daemon closed loops with self-documenting schemas**: Generate validated starter configs in one command (`rusteda flow init-config`, `rusteda flow schema`, `rusteda flow steps`, `rustroad schema`, `rustsram schema` / `init-spec`), run end-to-end with content-addressed step caching (`--from`, `--to`, `--only`, `--skip`), and inspect results via `rusteda flow status` (read-only exit code `0`, separating setup/hold timing from DRV-only findings). Blind AI-agent RTL-to-GDS benchmarks dropped turns by **51.6%** (`31 → 15` turns) with **10/10** engines passing standalone.
2. **Unified CLI & Task-/Hardware-Aware `--device auto` (Guaranteed CPU Fallback)**: All **12** engine binaries plus `rusteda` / `rusteda-ams` share global `--device <auto|cpu|gpu|metal|cuda>` (default **`auto`**, honoring `$RUSTEDA_DEVICE`), `--threads 0` (all logical CPUs), `--format <text|json>`, `-q`/`--quiet`, `-v`/`--verbose`, and case-insensitive PDK aliases. Lazy GPU probing eliminates startup latency on CPU/small jobs; `--device auto` keeps E2E RTL-to-GDS on CPU (`0% GPU`), engages **Apple Silicon Metal** or **NVIDIA CUDA** on GPU-favorable standalone/large kernels, and **always falls back safely to pure-Rust CPU** whenever neither Metal nor CUDA is present.
3. **Optimistic concurrency & honest, hash-bound receipts**: Every mutating command acquires `workspace.lock`, requires `--base-rev <rev>` (`REVISION_CONFLICT` on stale state), emits bounded `rusteda.v1` JSON with shell-safe handles (`rev3`, `path1`, `sel1`), shares live mmap `.rbin` views with `RustEDA Studio`, and records SHA-256 hashes, analysis scope, and explicit `unverified` verdicts whenever a check is omitted or a budget cap is reached.

[Flow Guide](docs/flows.md) · [RustEDA vs OpenROAD / LibreLane](docs/comparisons.md) · [FAQ](docs/faq.md) · [Executor Source](apps/crates/apps/rusteda-flow/src/exec/mod.rs)

---

## Quick Start

Baseline requirements: Linux or macOS (`arm64` / `x86_64`), Git, and Rust `>= 1.100.0` (works with any Cargo installation on `PATH` or `CARGO` — `rustup` is optional; Python 3.11+ is only needed for the optional `./dev` wrapper & docs build, while **zero Python is required at RTL-to-GDS runtime**).

```sh
# 1. Clone the superproject and all 13 submodules (12 engines + RustEDA-Common)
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
./dev build RustROAD --release      # Macro-place, PDN, place, CTS, resize, route, IR, GUI, GDS
./dev build RustRCX --release       # 2.5D/3D RC extraction & field solvers
./dev build RustDRC --release       # Hierarchical+tiled DRC & antenna
./dev build RustLVS --release       # Device-level LVS & ERC
./dev build RustSim --release       # 4-state Verilog + IEEE 1497 SDF simulation
./dev build RustSRAM --release      # 3-PDK SRAM & register-file compiler
./dev build RustSpice --release     # Differentiable SPICE, 3-PDK OSDI & HB/PSS/load-pull RF
./dev build RustEMS --release       # Differentiable 2.5D/3D RF/mmWave & KiCad PCB EM
./dev build RustSchem --release     # Analog/RF & mixed-signal v2 schematic capture & plotter
./dev build RustLayout --release    # GPU GDSII/OASIS viewer, 3-PDK + RF analog editor, PCells & XOR
```

See [Development Guide](docs/development.md) and [PDK Setup](docs/pdks.md).

---

## Frequently Asked Questions

- **Is RustEDA a drop-in alternative to OpenROAD / LibreLane / OpenLane?** Yes for standard open-PDK RTL-to-GDS flows on **IHP SG13G2**, **SKY130A**, and **GF180MCU D** using standard formats (`SV-2017`/`Verilog`, `SDC`, `Liberty`, `LEF/DEF`, `SPEF`, `GDSII`), delivering **`21.1×–28.9×` same-host Apple M6 E2E speedup (`8.69–18.75 s`, `0% GPU / 100% CPU` empirically audited)** against the native `arm64` `OpenROAD 26Q4` + `Yosys` + `OpenSTA` + `KLayout` + `Magic` + `Netgen` stack with zero Python runtime overhead. You can also run any single RustEDA tool standalone inside an existing Yosys/OpenROAD/KLayout flow.
- **Does the 21.1×–28.9× end-to-end speedup use a GPU?** **No — 0% GPU (`100% pure-Rust CPU`, empirically verified per step).** Both `--device auto` and `--device cpu` report `gpu_used = false` and produce bit-identical GDSII and SPEF outputs on all four multi-design chips. Apple M6 Metal GPU acceleration applies only to explicitly labeled standalone / large-scale kernels (`RustSpice` Ozaki-II FP64 & DF64 batch DC, `RustROAD` `≥ 250k`-node PDN IR-drop & GUI, `RustEMS` batched complex LU, `RustRCX` 3D-FD/3D-BEM, `RustLayout`/`RustSchem` interactive `wgpu`).
- **How does RustEDA verify silicon correctness without trusting its own code?** Every engine is audited against independent black-box external reference tools (`KLayout 0.30.13`, `Magic 8.3.703`, `Netgen 1.5.330`, `OpenSTA 3.2.0`, `Yosys 0.71`, `SBY v0.71`, `ABC 1.01`, `Verilator 5.054`, `iverilog 13.0`, `ngspice-47`, `AWS Palace v0.20`, `KiCad 10.0.8`) plus planted hostile mutant suites (`108` DRC, `60` LVS, `44` LEC, `33` lint, `20` XOR, `14` SDF, `10` PDN/IR mutants) with **0 false negatives** in Phase 10.

See the full [FAQ](docs/faq.md) and [Tool-by-Tool Comparison Matrix](docs/comparisons.md).

---

## Honest Scope & Known Limits

- **Foundry tapeout signoff**: Embedded `RustDRC` / `RustLVS` decks record **0 false negatives** against KLayout, Magic, and Netgen — passing `14/14` physical manufacturability across all four 2026-12-22 multi-design cores (`3/4` strict `flow_ok = true`; `ihp_picorv32_top` fails strict native LEC `LEC004` on uninitialized `cpuregs`, passing Yosys CEC) while covering a focused core subset rather than all 306 KLayout foundry deck rule IDs; official foundry tapeout signoff still uses the foundry's official rule decks (`--verify referee`).
- **Same-host benchmark scope**: All published same-host benchmarks in this repository are measured on a single Apple M6 Mac (`12` cores, `32 GiB` UMA, `macOS 27.3 arm64`, tracked harness [`scripts/bench_m6_same_host.py`](scripts/bench_m6_same_host.py)). On SHA-256-identical `sg13g2_stdcell` and `sky130_fd_sc_hd` libraries, RustEDA wins decisively on speed (`21.1×–28.9×`), peak RSS (`1.07×–1.59×`), matched-corner Fmax (`+15.3%` to `+60.8%`), DRV closure (`0/0/0`), and antenna closure (`0`), while native OpenROAD+Yosys currently achieves `3.7%–13.9%` smaller non-filler area and shorter WL on 3 of 4 designs (`ihp_sha256_core` wins WL `−7.0%` and lower power).
- **Large-SoC detailed routing & cross-PDK `--infer-sram` flow**: `106k–526k` cell scale is verified through `macro-place`, `pdn`, `import-pdk`, `place`, and `export-lef` (`≤ 540.5 MiB` RSS); full 100k+ detailed routing remains an active engineering track. Standalone 3-PDK `RustSRAM` is certified on IHP, SKY130A, and GF180MCU D, while full `rusteda flow --infer-sram` closure is certified on IHP SG13G2 (with SKY130A/GF180MCU D flow-profile wiring in progress).

See [Qualification Scope](docs/verification.md) and [Provenance](docs/provenance.md).

## License

Apache-2.0 — see [LICENSE](LICENSE). External reference tools, PDKs, rule decks, and benchmark RTL retain their own licenses and are invoked strictly as black-box executables over standard file formats.
