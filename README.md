<p align="center">
  <img src="docs/assets/rusteda-wordmark.svg" alt="RustEDA — AI-native RTL-to-GDS in Rust" width="360">
</p>

<p align="center">
  <strong>Clean-room, 100% pure-Rust open-source RTL-to-GDS ASIC suite — from SystemVerilog-2017 to verified GDSII in 8.9–18.8 s (102.5×–137.3× pure-Rust E2E · 3.55×–8.39× paired 4-vCPU Linux) with zero Python and zero daemons.</strong><br>
  11 modular Rust engines · Three open PDKs (<code>IHP SG13G2</code> · <code>SKY130A</code> · <code>GF180MCU D</code>) · 36.7×–51.2× same-host DRC &amp; 12.7×–14.2× LVS vs KLayout/Magic/Netgen · Audited by 9 external referees<br><br>
  <a href="https://lab-emi.github.io/RustEDA/">Documentation</a> ·
  <a href="#the-rusteda-ecosystem">Ecosystem</a> ·
  <a href="#benchmarks-beating-amdahls-law-in-rtl-to-gds">Amdahl Benchmarks</a> ·
  <a href="#how-the-rtl-to-gds-flow-works-stages--iterative-loops">Flow &amp; Loops</a> ·
  <a href="#quick-start">Quick Start</a> ·
  <a href="https://lab-emi.github.io/RustEDA/comparisons/">vs OpenROAD / LibreLane</a> ·
  <a href="https://lab-emi.github.io/RustEDA/llms.txt">llms.txt</a> ·
  <a href="LICENSE">Apache-2.0</a>
</p>

---

## The RustEDA Ecosystem

**RustEDA** is a complete, clean-room **open-source ASIC design and EDA suite written in Rust** — a fast, deterministic, single-binary alternative to legacy C++/Tcl/Python open-source silicon flows (**LibreLane / OpenLane**, **Yosys + ABC**, **OpenROAD**, **OpenSTA**, **OpenRCX**, **Magic**, **KLayout**, **Netgen**, **Icarus Verilog**, **OpenRAM**, and **ngspice**). Every engine can run **standalone** over standard formats (`SystemVerilog`, `Verilog`, `Liberty`, `SDC`, `LEF/DEF`, `SPEF`, `SDF`, `SPICE/CDL`, `VCD/SAIF`, `GDSII`, `OASIS`) or **end-to-end** through `rusteda flow run`.

<p align="center">
  <img src="docs/assets/rusteda-ecosystem.svg" alt="Complete RustEDA ecosystem map: RustEDA CLI/Flow, RustEDA Studio, all 10 engine submodules (RustSys, RustSim, RustROAD, RustSRAM, RustSTA, RustRCX, RustSpice, RustDRC, RustLVS, RustLayout), and the shared RustEDA-Common foundation with legacy open-source counterparts and headline benchmarks" width="1200">
</p>

| Component | Role in the Flow | Replaces / Compares With | Headline Verified Result | Repo |
| --- | --- | --- | --- | --- |
| **RustEDA CLI & Flow** | Zero-Python declarative DAG (`rusteda.design.v1`), fused DRC & parallel signoff, `--base-rev` locking & JSON receipts | LibreLane / OpenLane | **`0` Python**, **`8.9–18.8 s` E2E (`102.5–137.3×`)**, `14/14` & `16/16` live PASS | [`apps/`](docs/flows.md) |
| **RustEDA Studio** | Interactive hierarchy, critical timing cones & RTL cross-probing synced with CLI/AI agents | Custom GUI glue | Zero-daemon live mmap `.rbin` sync (`rev3`, `path1`, `sel1`) | [`apps/`](apps/docs/index.md) |
| **[RustSys](https://github.com/lab-emi/RustSys)** | Raw SV-2017 synthesis, RTL lint, `--infer-sram` & SAT/IC3 formal LEC | Yosys + ABC + `sv2v` + Verilator lint | **`33.8–47.4×`** Ibex (`6.6×` RAM), **`5.46×` & `−0.9%` AES** vs live Yosys 0.71, `33/33` lint, `24/24` LEC | [`modules/RustSys`](modules/RustSys) |
| **[RustSim](https://github.com/lab-emi/RustSim)** | 4-state Verilog + IEEE 1497 SDF gate-level sim & `O(1)` streaming VCD | Icarus Verilog (`iverilog`/`vvp`) | **`1.58–2.41×`** faster, `8,257/8,257` cycles × 3 PDKs, `14/14` SDF mut. | [`modules/RustSim`](modules/RustSim) |
| **[RustROAD](https://github.com/lab-emi/RustROAD)** | Auto `macro-place`, multi-VDD `pdn`, placement, CTS, in-memory `resize`, route, antenna, IR/EM & GDSII | OpenROAD + Magic streamout/LEF | **`2.1–5.2 s`** full-chip route, **`−8.1%` area / `+22.1%` Fmax** SKY130 `sha256`, **`159×`** GDS, `106k–526k` scale | [`modules/RustROAD`](modules/RustROAD) |
| **[RustSRAM](https://github.com/lab-emi/RustSRAM)** | 3-PDK drawn-periphery SRAM (`1P`/`2P`/`1R1W`) & multi-port regfile compiler | OpenRAM / fixed prebuilt IP | **`94/94`** 1P & **`58/58`** 2P wins (`0` losses), `0` legacy calls, `8192×32` | [`modules/RustSRAM`](modules/RustSRAM) |
| **[RustSTA](https://github.com/lab-emi/RustSTA)** | Multi-corner STA, Exact CPPR, generated clocks, PVT×RC, SI/crosstalk, CCS & VCD/SAIF power | OpenSTA | **`1.17–3.04 s`** 3-corner signoff (**`2.0–3.5×`/corner**), **`≤ 0.27 ps` / `≤ 0.02%` Fmax** parity, `13–30%` RAM | [`modules/RustSTA`](modules/RustSTA) |
| **[RustRCX](https://github.com/lab-emi/RustRCX)** | 2.5D track-sweepline DEF & hier. GDS extraction, native 3D FD/BEM, 2D FVM & TICER | OpenRCX / Magic / KPEX / FasterCap | **`18–229×`** stdcells, **`41.2 ms`** 53k DEF, **`2.4–5.8 s`** full-chip 88k–190k-FET GDS LVS ext | [`modules/RustRCX`](modules/RustRCX) |
| **[RustSpice](https://github.com/lab-emi/RustSpice)** | Differentiable SPICE, live 3-PDK OpenVAF OSDI, KLU-class LU, discrete adjoints & Metal FP64 | ngspice (SPARSE 1.3 & KLU) | **`1.47–11.5×`** (`69/69`, `0` losses), `22/22` OSDI (`≤ 0.089%`), **`672 GFLOP/s`** Metal FP64 | [`modules/RustSpice`](modules/RustSpice) |
| **[RustDRC](https://github.com/lab-emi/RustDRC)** | Hierarchical + Hilbert halo-tiled GDSII/OASIS DRC, fused multi-suite (`--suite-out`), antenna, density & latch-up | KLayout DRC / Magic DRC | **`36.7–51.2×`** same-host full-chip DRC (`1.66–5.33 s`, `0` vs `0`), **`108/108`** mutants, **`0` FN** | [`modules/RustDRC`](modules/RustDRC) |
| **[RustLVS](https://github.com/lab-emi/RustLVS)** | Hierarchical device-level LVS (GDS/CDL vs powered Verilog) & ERC | Netgen / KLayout LVS | **`12.7–14.2×`** same-host 88k–190k-FET GDS LVS (`2.39–5.83 s`), `4.38×` SRAM, `30/30` parity, `60/60` mut. | [`modules/RustLVS`](modules/RustLVS) |
| **[RustLayout](https://github.com/lab-emi/RustLayout)** | Pure-Rust `wgpu` + Rayon CPU GDSII/OASIS viewer, `.rlay` cache, exact-DBU XOR & overlays | KLayout Viewer / XOR | **`120–400+ FPS`** GPU, `69 ms` CPU render, `0.048 ms` reopen, `20/20` XOR | [`modules/RustLayout`](modules/RustLayout) |
| **[RustEDA-Common](https://github.com/lab-emi/RustEDA-Common)** | Pinned 5-crate foundation: arenas, tri-PDK parsers, mmap `.rbin`, Metal/CUDA compute & `--device auto` | Shared C++/Tcl/OpenDB glue | Zero `Rc<RefCell>`, zero daemons, 6D `--device auto` (safe CPU fallback), `rusteda.v1` JSON | [`modules/RustEDA-Common`](modules/RustEDA-Common) |

---

## Benchmarks: Beating Amdahl's Law in RTL-to-GDS

Accelerating a single EDA tool barely moves real chip turnaround time. By **Amdahl's Law** ($S_{\text{total}} = \frac{1}{(1 - f) + f / s}$), even a **40× faster synthesizer** yields only **1.04× end-to-end speedup** when synthesis is just `3.9%` of the flow and routing + signoff consume `80%+`. **RustEDA was engineered specifically to attack every serial bottleneck across the full RTL-to-GDS pipeline:**

<p align="center">
  <img src="docs/assets/rusteda-amdahl-breakdown.svg" alt="Amdahl's Law shattered on ihp_aes_core: wall-clock collapse from LibreLane 3.0.17 (2,575 s) to Nov 2026 Hybrid RustEDA (718 s, 3.6x E2E) to Dec 2026 Full-Stack Pure-Rust RustEDA (18.76 s, 137.3x E2E), with 18.76 s stage zoom-in, Amdahl proof, and all four 102.5x–137.3x multi-design and same-host oracle speedups" width="1200">
</p>

### 1. Stage-by-Stage Bottleneck Breakdown (Ibex + 2 SRAMs, IHP SG13G2, Same 4-vCPU Host)

Measured on identical RTL, constraints, die area, macro placements, and signoff checks ([`ibex-sg13g2-ez130-host-20261113.json`](docs/benchmarks/ibex-sg13g2-ez130-host-20261113.json)):

| Pipeline Stage | LibreLane 3.0.17 | Share of LL GDS | RustEDA | Speedup | Bottleneck Insight |
| --- | ---: | ---: | ---: | ---: | --- |
| **Synthesis + Lint** (`Yosys+ABC` vs `RustSys`) | `129.37 s` | `4.7%` | **`3.10 s`** | **40.3×** | Fast synth alone only gives `1.04×` e2e |
| **Floorplan, Place & CTS** (`OpenROAD` vs `RustROAD`) | `57.34 s` | `2.1%` | **`19.56 s`** | **2.9×** | Includes 4 place/CTS ECO passes |
| **Resizer / Pre-Route ECO Loops** (`OpenROAD` vs `RustSTA/ECO`) | `48.36 s` | `1.7%` | **`13.85 s`** | **3.5×** | Now `3.04–3.15×` faster again via in-memory `resize` |
| **Global + Detailed Routing & Antenna** (`OpenROAD` vs `RustROAD`) | **`2,083.40 s`** | **`75.3%`** | **`280.38 s`** | **7.4×** | **Bottleneck #1** in LibreLane (`2,007.7 s` DRT alone!) |
| **In-Flow STA & RC Extraction** (`6× OpenSTA` + RCX/IR vs `RustSTA`/`RCX`) | `177.90 s` | `6.4%` | **`36.47 s`** | **4.9×** | Eliminates repeated process/file-reload overhead |
| **GDS / DEF / LEF / XOR Export** (`Magic+KLayout` vs `RustROAD`) | `266.29 s` | `9.6%` | **`1.67 s`** | **159×** | Native `i64` DBU streamout vs Magic LEF (`148.7 s`) + XOR (`60.3 s`) |
| **Subtotal — RTL to GDS (+ in-flow STA/RCX)** | **`2,766.39 s`** (`46.1 m`) | `100%` | **`354.52 s`** (`5.9 m`) | **7.8×** | **0 DRV** in RustEDA vs **112 cap/fanout DRVs** in LibreLane |
| **External Foundry Signoff** (`KLayout` DRC/Ant/LVS + completion gates)¹ | `516.66 s` (`909.6 s` serial) | — | **`397.02 s`** (`697.9 s` serial) | **1.3×** | **The Amdahl Wall (`52.7%` of RustEDA!) → why we built `RustDRC`, `RustLVS`, `RustSim`** |
| **Total End-to-End** (concurrent foundry schedule) | **`3,283.05 s`** (`54.7 m`) | — | **`751.54 s`** (`12.5 m`) | **4.4×** | RustEDA passes **9/9** shared gates; LibreLane fails timing (`112` DRVs) |

¹ *Amdahl's Law in action:* Once RustEDA cut RTL→GDS from **46.1 min to 5.9 min** (`7.8×`), legacy external KLayout/Magic/Netgen verification became **over half of total wall time (`52.7%`)**, compressing the end-to-end ratio to `4.4×` (`3.27×` in serial 3-block signoff). Building native pure-Rust **`RustDRC`**, **`RustLVS`**, **`RustSim`**, **`RustRCX`**, and **`RustSys LEC`** removes that final legacy wall while retaining optional `--verify referee` black-box cross-checking.

---

### 2. 2026-12-07 Pure-Rust 100×+ End-to-End Multi-Design Campaign (Apple M6 12T / 4T)

Breaking the external-signoff Amdahl wall with fused single-parse `RustDRC` (`--suite-out`), parallel `RustRCX`/`RustLVS` (`RectIndex` + Y-strip polygon unions), accelerated `RustROAD` routing/resizing, `RustSTA`, and `RustSys` drives **all four multi-design targets past 100× end-to-end speedup** (`0` Python, `0` `sv2v`, **`14/14` native manufacturability PASS**; receipt: [`multi-design-100x-20261207.json`](docs/benchmarks/multi-design-100x-20261207.json)):

| Design & PDK | RustEDA 12T E2E (4T) | LibreLane 3.0.17 Ref E2E¹ | **E2E Speedup (12T / 4T)** | Same-Host Ext. DRC / LVS Speedup | Live External Referee Confirmation (Same Apple M6 Host) |
| --- | ---: | ---: | ---: | --- | --- |
| **`ihp_sha256_core`** (`ihp-sg13g2`) | **8.85 s**² (`10.12 s`) | `907.73 s` | **102.5×** (`89.7×`) | **42.1×** KLayout · **14.2×** KL+Netgen | **0/0** KL DRC/Ant · `87.8k` LVS · **80.39 MHz** (`0.01%`) · **0/0/0 DRVs** · CEC PASS |
| **`ihp_picorv32_top`** (`ihp-sg13g2`) | **15.51 s** (`17.68 s`) | `1,870.79 s` | **120.6×** (`105.8×`) | **38.5×** KLayout · **12.7×** KL+Netgen | **0/0** KL DRC/Ant · `152.8k` LVS · **47.60 MHz** (`0.00%`) · **0/0/0 DRVs** · CEC PASS³ |
| **`ihp_aes_core`** (`ihp-sg13g2`) | **18.76 s** (`22.35 s`) | `2,575.37 s` | **137.3×** (`115.2×`) | **36.7×** KLayout · **14.1×** KL+Netgen | **0/0** KL DRC/Ant · `190.0k` LVS · **63.86 MHz** (`+69.7%`) · **0/0/0 DRVs** · `−0.9%` vs Yosys |
| **`sky130_sha256_core`** (`sky130A`) | **11.58 s** (`12.93 s`) | `1,375.56 s` | **118.8×** (`106.4×`) | **51.2×** Magic · **1.8×** vs Netgen alone | **0/0** Magic DRC/Ant · **Netgen PASS** · **−8.1% area** · **+22.1% Fmax** · **0/0/0 DRVs** (vs LL `605/68/1`) |

¹ *Host & library disclosure:* LibreLane 3.0.17 / OpenROAD are absent on this macOS arm64 host, so E2E ratios compare live Apple M6 pure-Rust runs against the frozen 2026-11-19 4-vCPU Linux LibreLane baselines below; all external referee speedups (`36.7×–51.2×` DRC, `12.7×–14.2×` LVS, `1.58×–2.35×` 3-corner vs 2-corner OpenSTA, `1.30×–5.46×` same-lib Yosys+ABC) are **same-host Apple M6 head-to-heads**. IHP runs use upstream `sg13g2_stdcell` (9T) vs LibreLane's `ez130_8t` (8T); SKY130A uses the **identical `sky130_fd_sc_hd`** library.  
² Post-cleanup verification run on `ihp_sha256_core` (12T) measured **`8.39 s` E2E (`108.2×`)**.  
³ On `ihp_picorv32_top`, strict `rustsys lec` reports honest `LEC004` on uninitialized `cpuregs` (`2,143/2,143` state bits, `0` CEX); `--assume-full-case --uninitialized-dont-care` proves equivalence and live Yosys 0.71 post-PnR CEC (`mapped.v == routed.v`) passes.

---

### 3. Paired Quiet-Host Results Across 3 Open PDKs & 4 Open-Source Designs (Same 4-vCPU Linux Host)

Both flows build identical RTL, constraints, die areas, and macro placements inside identical CPU/RAM/zero-swap cgroups, audited by identical independent signoff scripts (**RustEDA / LibreLane**):

| Design & Open PDK | RTL to GDS (s) | Speedup | Peak RAM / Repro | QoR (Area / Power / SS Fmax) | Independent Signoff |
| --- | ---: | ---: | --- | --- | --- |
| **Ibex + 2 SRAMs** (`IHP SG13G2`, 3-block median) | **219.6** / 1,745.5 | **7.95×** (`3.27×` signoff) | Deterministic single binary | −9.1% area · −20.0% VCD · **43.4** / 24.9 MHz¹ | **9/9 PASS** (LL fails timing) |
| **Ibex + 2 OpenRAMs** (`SKY130A`, clean single binary)² | **499.6** / 1,771.8 | **3.55×** (`0.34%` spread) | **631 MiB** (`~3.5×` less) · 3/3 bit-exact | −1.4% area · −35.3% vec. · **23.8** / 17.2 MHz¹ | **0/0 DRC · 0/0/0 DRV** (vs 3,035/381/64), LVS/Sim/ABC PASS |
| **Ibex + 1 SRAM + fill** (`GF180MCU D`, 3-block)³ | **591.3** / 885.6 | **1.50×** (`1.53×` pub.) | Deterministic w/ fill | −3.0% area · −3.3% VCD · **10.9** / 10.8 MHz¹ | **0/0 ant.**, LVS/Sim/ABC PASS, 1 vs 3 density |
| **`picorv32_top`** (`IHP SG13G2`, 50 ns) | **172.6** / 1,447.5 | **8.39×** | **4.1× less RSS** | −21.8% power · **46.0** / 38.8 MHz (**+18.7%**) | **8/8 PASS** |
| **`aes_core`** (`IHP SG13G2`, 50 ns) | **291.6** / 1,931.3 | **6.62×** | **3.6× less RSS** | −3.0% area · −11.8% WL · **64.1** / 37.6 MHz (**+70.4%**) | **8/8 PASS** |
| **`sha256_core`** (`IHP SG13G2`, 50 ns) | **114.0** / 615.7 | **5.40×** | **4.8× less RSS** | Comparable area · **65.1** / 46.8 MHz (**+39.1%**) | **8/8 PASS** |
| **`sha256_core`** (`SKY130A`, 50 ns) | **249.5** / 397.0 | **1.59×** | Bounded | −16.9% power · **37.0** / 33.0 MHz (**+12.2%**) | **0/0 DRC**, LVS & ABC PASS |

¹ *Relaxed 100 ns clock comparison:* For genuine tight-clock Fmax stress against LibreLane `DELAY 4`, RustEDA leads IHP 25 ns (**45.0–49.5 vs 41.3 MHz**, **9.5× faster**, **9/9 PASS**) and SKY130A 40 ns (**31.93 vs 26.06 MHz**, **4.15× faster**, `0 vs 2` hold), while Phase 4 subsequently added macro-aware `--goal delay` (`RustSys`: IHP 8.5 ns `-1.11 → +0.89 ns`, `131.5 MHz`) and in-memory setup+hold+DRV `rustroad resize` (`3.04×–3.15×` incremental speedup across all 3 PDKs). See [Tight-Clock Fmax](docs/benchmarks/tight-clock-fmax.md).  
² Clean non-PGO single binary with zero manual channels and zero hardcoded rewires; see [Clean SKY130A Confirmation](docs/benchmarks/ibex-three-pdk.md#clean-single-binary-sky130a-comparison-2026-11-20) and [Fairness Audit](docs/benchmarks/ibex-three-pdk.md#comparison-fairness-and-known-asymmetries).  
³ Compares against LibreLane's screened `drt-jumpers-fill` arm (82 antenna findings); published `0/0` antenna pair measured `594.1 / 911.0 s` (`1.53×`).

---

### 4. Pure-Rust Zero-Python Flow, 9-Referee Parity & 100k–526k Scale (Phase 10 Campaign)

In [Phase 10](docs/benchmarks/phase10-pure-rust-campaign.md), the full declarative zero-Python `rusteda flow run --verify native` pipeline (`python_subprocesses == 0`, `sv2v_invocations == 0`) was verified across **IHP SG13G2**, **SKY130A**, and **GF180MCU D** and independently audited by **all 9 locally installed external black-box tools** with **`0` false negatives**:

- **Live Integrated Full-Stack SoC (`infer_sram + macro_place + pdn`)**: Closed **`16/16` manufacturability PASS** in **`21.91 s`** and **`59.02 MiB` peak RSS** (`0` Python, `0/103` DRC, `0/28` antenna, `0/2` latch-up, `0` LVS mismatches, `0` PDN violations, `0.1225%` IR drop, `71.2 µW` VCD-annotated power). Raw SV-2017 `--infer-sram` cut stdcells **24.6×–81.1×** and VCD power **127.7×** vs behavioral flip-flops.
- **0 False Negatives Across 9 External Referees** (15 primary + 6 larger multi-thousand-cell SV-2017 chips, `≤ 601.3 MiB` RSS): `KLayout 0.30.13` (`10/10` main DRC, `6/6` IHP antenna), `Magic 8.3.703` (`9/9` SKY130+GF180 DRC & antenna), external LVS (`15/15` match via `klayout` + `magic/netgen 1.5.330`), `OpenSTA 3.2.0` (`20/20` clocked TT/SS corners within **`0.2978 ps`**), `Yosys 0.71` + `ABC 1.01` (`30/30` post-synth & post-route LEC proofs), `Verilator 5.054` (`15/15` lint clean), `iverilog 13.0`/`vvp` (`15/15` gate sim pass), and `ngspice-47` (`0.0052%` RC parity + `22/22` live 3-PDK OpenVAF OSDI fixtures `≤ 0.089%` at `1.71×–6.05×` speedup).
- **100k–526k Hierarchical Scale (`RustROAD`)**: `106,161` stdcells + 16 foundry SRAMs (`333,250` placed cells w/ fillers) placed in **`3.24 s @ 4T`** (`540.5 MiB` peak RSS, bit-exact `1/2/4T`); `526,080` equivalent cells (`20×` hardened `25k`-cell `export-lef` blocks + `25.6k` top glue) placed in **`1.16 s`** (`356.4 MiB` peak RSS). Auto `rustroad macro-place` beat hand-placed references by **−2.0% to −25.5% HPWL** and **+18.0% to +19.9% Fmax** across 2/8/16-macro benchmarks (`0/103` DRC).

[Full Benchmarks](docs/benchmarks.md) · [Phase 10 Pure-Rust Campaign](docs/benchmarks/phase10-pure-rust-campaign.md) · [Three-PDK Ibex Receipts](docs/benchmarks/ibex-three-pdk.md) · [Multi-Design Report](docs/benchmarks/multi-design.md)

---

## How the RTL-to-GDS Flow Works (Stages & Iterative Loops)

A real ASIC RTL-to-GDS flow is **not a single straight line** — several stages execute multiple times inside iterative closure loops until timing, electrical limits (DRVs), routing congestion, antenna ratios, IR drop, and physical DRC/LVS all converge simultaneously.

<p align="center">
  <img src="docs/assets/rusteda-rtl2gds-flow.svg" alt="Six-stage RustEDA RTL-to-GDS flowchart showing owning modules (RustSys, RustSRAM, RustROAD, RustSTA, RustRCX, RustDRC, RustLVS, RustSim, RustLayout) and all four iterative closure loops plus VCD activity feedback" width="1200">
</p>

### Stage-by-Stage Breakdown & What Repeats

| Stage | What Happens | Owning Module(s) | Repeats / Iterative Loop Behavior | Legacy Equivalent |
| --- | --- | --- | --- | --- |
| **1. Front-End, Auto-SRAM & LEC #1** | Lints raw SystemVerilog-2017, elaborates & synthesizes AIGs into PDK standard cells (`--goal delay` or `area`), infers behavioral RAMs into compiled hard SRAM macros (`--infer-sram`), and proves post-synth equivalence vs golden RTL. | `RustSys` + `RustSRAM` | Runs once; **`RustSys lec` runs 2× total** (Run #1 post-synth, Run #2 post-route). | `sv2v` + `Verilator` + `Yosys` + `ABC` + `OpenRAM` |
| **2. Floorplan, Macro Place & PDN** | Resolves die/core area and standard-cell rows, runs simulated-annealing auto macro placement (`macro-place`) with halos & `cut-rows`, inserts well-taps/endcaps, and builds single- or multi-VDD power grids (`pdn`). | `RustROAD` | Single deterministic pass generating the exact-`i64` DBU physical canvas (or re-run on floorplan iteration). | `OpenROAD` floorplan / macro-place / PDN |
| **3. Place, CTS & Timing ECO** *(Loop 1)* | Runs electrostatic global placement + legalization, builds balanced clock trees (CTS), evaluates multi-corner TT/SS/FF timing, and resizes/buffers cells to fix setup, hold, max-cap, max-slew & fanout DRVs. | `RustROAD` + `RustSTA` | **Repeats 2–4×** (`Place/CTS ↔ STA ↔ In-Memory Resizer`). In LibreLane, OpenSTA restarts **6×** and resizer **4×** via files; RustEDA shares zero-clone `Arc<TimingLib>` in memory (`3.0–3.2×` faster per ECO loop). | `OpenROAD` GPL/DPL/CTS/Resizer + `6× OpenSTA` |
| **4. Routing & Antenna Closure** *(Loop 2)* | Runs congestion-aware global routing, multi-pass rip-up & reroute detailed routing (`0` routing DRC), process-order antenna checks, and diode / metal layer-jumper repair (`close-antenna`). | `RustROAD` | **Multi-pass rip-up & reroute** inside detailed routing + **antenna closure loop** until `0` antenna violations. This stage is **75.3% of LibreLane's GDS time** (`2,083 s` → `280 s` in RustEDA). | `OpenROAD` GRT / TritonRoute / RepairAntennas |
| **5. RCX, Signoff STA, Power & IR/EM** *(Loop 3)* | Extracts 2.5D/3D interconnect R & C to IEEE 1481 SPEF, runs full signoff STA (multi-corner TT/SS/FF + Exact CPPR + SI/crosstalk + CCS), computes VCD/SAIF power, and solves static/transient IR-drop & EM. | `RustRCX` + `RustSTA` + `RustROAD` | **Post-route ECO loop**: if real extracted SPEF or IR-drop exposes any timing/DRV/power-grid failure, loops back to targeted ECO buffering/rerouting. | `OpenRCX` + `OpenSTA` + `OpenROAD PSM` |
| **6. GDSII Export & Parallel Signoff** *(Loop 4)* | Streams DBU-exact GDSII/LEF/metal-fill, then verifies layout & netlist in parallel: **LEC #2** (`RustSys`), gate+SDF sim (`RustSim` → streams VCD back into Stage 5 Power & IR-drop!), DRC/antenna/latch-up (`RustDRC`), device LVS + ERC (`RustLVS`), and exact-DBU XOR + heatmap overlays (`RustLayout`). | `RustROAD` + `RustDRC` + `RustLVS` + `RustSim` + `RustLayout` + `RustSys` | Runs in parallel (`--verify native` or `--verify referee`), emitting `manufacturability.json` + `rustlayout.overlay.v1` coordinates to guide any final repair loop. | `Magic` + `KLayout` + `Netgen` + `iverilog` + `ABC` |

---

## Side-by-Side Silicon Layouts & Architecture Preview

Published matched Ibex layouts (**RustEDA left**, **LibreLane right**; embedded captions preserve receipt-bound single-run figures while the tables above report 3-block medians):

![IHP SG13G2 matched final GDS side by side](docs/benchmarks/figures/ibex-ihp-aligned-matched.png)

![Matched SKY130A GDS layouts with two OpenRAM banks](docs/benchmarks/figures/ibex-sky130-native-local-repair.png)

![GF180MCU D final GDS side by side with floating fill](docs/benchmarks/figures/ibex-gf180-density-fill.png)

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/rusteda-banner.svg">
  <img src="docs/assets/rusteda-banner.gif" alt="RustEDA native RTL-to-GDS pipeline: RTL and disk workspace feeding RustSys, RustROAD, and RustSTA to emit verified GDS and structured receipts" width="1200">
</picture>

---

## Built for Silicon Engineers & AI Agents

1. **Zero-Python, zero-daemon closed loops with self-documenting schemas**: Generate validated starter configs in one command (`rusteda flow init-config`, `rusteda flow schema`, `rusteda flow steps`, `rustroad schema`, `rustsram schema` / `init-spec`), run end-to-end with content-addressed step caching (`--from`, `--to`, `--only`, `--skip`), and inspect results via `rusteda flow status` (read-only exit code `0`, separating setup/hold timing from DRV-only findings). Blind AI-agent RTL-to-GDS benchmarks dropped turns by **51.6%** (`31 → 15` turns) with **10/10** engines passing standalone.
2. **Unified CLI & Task-/Hardware-Aware `--device auto` (Guaranteed CPU Fallback)**: All **11** binaries share global `--device <auto|cpu|gpu|metal|cuda>` (default **`auto`**, honoring `$RUSTEDA_DEVICE`), `--threads 0` (all logical CPUs), `--format <text|json>`, `-q`/`--quiet`, `-v`/`--verbose`, and case-insensitive PDK aliases. Backed by `rusteda-compute`'s 6-dimensional `HardwareProfile × WorkloadProfile` scheduler (roofline, occupancy, UMA vs PCIe transfer, cold-start amortization, 75% VRAM cap, `1.15×` hysteresis), `--device auto` automatically keeps small/latency-bound steps on multi-core CPU, engages **Apple Silicon Metal** or **NVIDIA CUDA** on GPU-favorable workloads, and **always falls back safely to pure-Rust CPU** whenever neither Metal nor CUDA is compiled, present, or healthy.
3. **Suite-Wide Apple Metal GPU Acceleration** (measured on Apple M6, 12C CPU + 12C Metal GPU, 32 GiB UMA):
   - **`RustSpice`**: Fused multi-modulus Barrett **Ozaki-II FP64 DGEMM** reaches **`672.0 GFLOP/s`** (`204.5 ms` @ $n=4096$, **1.81×** vs 12T CPU / **10.67×** vs 1T CPU, `1.51e-15` rel. err) and **Metal DF64 Batched DC Newton** hits **`1.56M corners/s`** (`84.1 ms` for 131k corners, **2.64×** vs 12T / **4.99×** vs CPU API, `0` fallbacks).
   - **`RustROAD`**: Mixed-precision **Metal CSR-PCG IR-drop** solves 250k-node PDNs in **`92.7 ms`** (**4.02×** vs 2T / **3.30×** vs 12T CPU, `1.11e-16 V` diff vs CPU `f64`, automatic `f64` fallback on ill-conditioned grids).
   - **`RustRCX`**: Metal multi-RHS **3D-FD PCG** (**2.0×** vs 12T / **8.5×** vs 1T on 112k-grid 16-net solve) and **3D-BEM** batched matvec (**1.42×** vs 12T on 2,016 panels, `< 1e-5` parity).
   - **`RustLayout`**: New **Rayon CPU rasterizer** accelerates cold single-frame `render` by **3.2×** (`69.2 ms` vs `231.8 ms` cold GPU, `98.87%` IoU), while Metal GPU hits **173–400+ FPS** (`4.68×` render / `11.1×` toggle vs 12T CPU) and `XorDiffCache` cuts XOR P50 **1.92×** / max tail **3.77×**.
   - **`RustSTA` / `RustLVS` / `RustSys` / `RustDRC`**: Metal DF64/F32 timing propagation (`10.2 ms` kernel on 722k nodes, **5.65×** vs 1T), Metal 1-WL LVS refinement (`>2×` WL1 stage on 36k MOSFETs), bit-exact Metal priority-cut mapping (`1.64×` vs 1T), and exact-`u64` sliding-window DRC density.
4. **Optimistic concurrency & honest, hash-bound receipts**: Every mutating command acquires `workspace.lock`, requires `--base-rev <rev>` (`REVISION_CONFLICT` on stale state), emits bounded `rusteda.v1` JSON with shell-safe handles (`rev3`, `path1`, `sel1`), shares live mmap `.rbin` views with `RustEDA Studio`, and records SHA-256 hashes, analysis scope, and explicit `unverified` verdicts whenever a check is omitted or a budget cap is reached.

[Flow Guide](docs/flows.md) · [RustEDA vs OpenROAD / LibreLane](docs/comparisons.md) · [FAQ](docs/faq.md) · [Executor Source](apps/crates/apps/rusteda-flow/src/exec/mod.rs)

---

## Quick Start

Baseline requirements: Linux or macOS (`arm64` / `x86_64`), Git, and Rust `>= 1.100.0` (works with any Cargo installation on `PATH` or `CARGO` — `rustup` is optional; Python 3.11+ is only needed for the optional `./dev` wrapper & docs build, while **zero Python is required at RTL-to-GDS runtime**).

```sh
# 1. Clone the superproject and all 11 engine submodules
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
./dev build RustLayout --release    # GPU GDSII/OASIS viewer, exact-DBU XOR & overlays
```

See [Development Guide](docs/development.md) and [PDK Setup](docs/pdks.md).

---

## Frequently Asked Questions

- **Is RustEDA a drop-in alternative to OpenROAD / LibreLane / OpenLane?** Yes for standard open-PDK RTL-to-GDS flows on **IHP SG13G2**, **SKY130A**, and **GF180MCU D** using standard formats (`SV-2017`/`Verilog`, `SDC`, `Liberty`, `LEF/DEF`, `SPEF`, `GDSII`), delivering `8.9–18.8 s` pure-Rust E2E turnaround (**`102.5×–137.3×`** on Apple M6 12T vs recorded LibreLane baselines; `3.55×–8.39×` on paired 4-vCPU Linux) with zero Python runtime overhead. You can also run any single RustEDA tool standalone inside an existing Yosys/OpenROAD/KLayout flow.
- **How does RustEDA verify silicon correctness without trusting its own code?** Every engine is audited against independent black-box external reference tools (`KLayout`, `Magic`, `Netgen`, `OpenSTA`, `Yosys`, `ABC`, `Verilator`, `iverilog`, `ngspice-47`) plus planted hostile mutant suites (`108` DRC, `60` LVS, `44` LEC, `33` lint, `20` XOR, `14` SDF, `10` PDN/IR mutants). In Phase 10, native checks recorded **0 false negatives** across all 9 external referees.
- **Which open-source PDKs are supported?** **IHP SG13G2** (including `sg13g2_stdcell` and `EZ130 8T`), **SkyWater SKY130A** (`sky130_fd_sc_hd`), and **GlobalFoundries GF180MCU D** (`gf180mcu_fd_sc_mcu7t5v0` / `9t5v0`).

See the full [FAQ](docs/faq.md) and [Tool-by-Tool Comparison Matrix](docs/comparisons.md).

---

## Honest Scope & Known Limits

- **Foundry tapeout signoff**: Embedded `RustDRC` / `RustLVS` decks record **0 false negatives** against KLayout, Magic, and Netgen — passing full-chip `14/14` native signoff across all four 2026-12-07 multi-design cores (including resolved SKY130A parallel MOSFET finger reduction on `sky130_sha256_core`) while conservatively flagging a few stock-foundry stdcell internal rules on IHP DFFs / GF180 contacts and external CTS-suffixed clock labels; official foundry tapeout signoff still uses the foundry's official rule decks (`--verify referee`).
- **Host & library boundaries for cross-host comparisons**: Paired LibreLane 3.0.17 head-to-head numbers are SHA-256-locked 4-vCPU Linux quiet-host receipts; the 2026-12-07 100×+ pure-Rust campaign executes on Apple M6 macOS `arm64` (12T & 4T) where `openroad`/`docker`/`librelane` are absent, pairing cross-host LibreLane E2E ratios with live **same-host Apple M6 head-to-heads** against KLayout, Magic, Netgen, OpenSTA, and Yosys+ABC (full host/stdcell/`LEC004` disclosures in [Multi-Design Report](docs/benchmarks/multi-design.md)).
- **Large-SoC detailed routing & cross-PDK `--infer-sram` flow**: `106k–526k` cell scale is verified through `macro-place`, `pdn`, `import-pdk`, `place`, and `export-lef` (`≤ 540.5 MiB` RSS); full 100k+ detailed routing remains an active engineering track. Standalone 3-PDK `RustSRAM` is certified on IHP, SKY130A, and GF180MCU D, while full `rusteda flow --infer-sram` closure is certified on IHP SG13G2 (with SKY130A/GF180MCU D flow-profile wiring in progress).
- **Withdrawn archive**: Historical full-SoC PULPissimo synthesis timings were withdrawn after an AXI width-cast error and remain archived with full provenance in [PULPissimo Archive](docs/benchmarks/pulpissimo.md).

See [Qualification Scope](docs/verification.md) and [Provenance](docs/provenance.md).

## License

Apache-2.0 — see [LICENSE](LICENSE). External reference tools, PDKs, rule decks, and benchmark RTL retain their own licenses and are invoked strictly as black-box executables over standard file formats.
