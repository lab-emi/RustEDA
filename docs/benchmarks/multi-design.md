# Same-Host Apple M6 Multi-Design RTL-to-GDS Benchmark

**Measured on 2026-12-22 on a single Apple M6 Mac (`12` cores, `32 GiB` UMA, `macOS 27.3 arm64`)** · Reproducible tracked harness: [`scripts/bench_m6_same_host.py`](../../scripts/bench_m6_same_host.py) · Machine-readable receipt: [`apple-m6-same-host-20261222.json`](apple-m6-same-host-20261222.json) *(historical 2026-12-07 archive preserved at [`apple-m6-same-host-20261207.json`](apple-m6-same-host-20261207.json))*.

Every benchmark on this page compares **RustEDA** head-to-head against the **native Apple Silicon (`arm64` Mach-O) open-source ASIC stack** on the **exact same Apple M6 host**, using identical RTL (`secworks/sha256`, `YosysHQ/picorv32`, `secworks/aes`), **SHA-256-identical PDK checkouts** (`ihp-sg13g2` / `sg13g2_stdcell` and `sky130A` / `sky130_fd_sc_hd`), **identical SDC constraints** (`50.0 ns` clock, `5 ns` IO delay, plus `set_max_fanout 16 [current_design]` on SKY130A where Liberty omits `default_max_fanout`), **identical Liberty voltage corners** (IHP `1.35 / 1.50 / 1.65 V` with `1.08 / 1.20 V` audit; SKY130A `1.60 / 1.80 / 1.95 V`), identical die/core areas, and identical **`12`-thread** budgets — with **zero Docker**, **zero LibreLane/OpenLane framework overhead** (only the thin Python runner in `scripts/bench_m6_same_host.py`, `<0.02%` of OSS wall time), and **zero cross-host comparisons**.

> **Honest Hardware, Provenance & GPU Participation Disclosure (2026-12-22):**
> - **Host:** Apple M6 (`12` logical cores, `32 GiB` unified memory, Apple M6 integrated Metal GPU), `macOS 27.3 (26C62, arm64)`.
> - **RustEDA build:** Pinned LLVM `rustc 1.100.0` (`cargo build --release`), `RustEDA-Common` Rust code at `ab561658` (subsequent commit `dffaf805` is docs-only with identical `.rs` sources), `0` Python subprocesses, `0` `sv2v`. Note: the 3 IHP chips ran with the initial 2026-12-22 LLVM `rusteda` build and `sky130_sha256_core` was re-measured after adding `set_max_fanout 16 [current_design]` to `generated_sdc()` for SKY130A/GF180 (two distinct `rusteda` binary hashes, both pinned LLVM `1.100.0`).
> - **Open-source stack (native `arm64` Mach-O binaries):** `Verilator 5.054` (lint; `picorv32` exits `1` with 7 style/width warnings, timed transparently) + `Yosys 0.71+post` / `ABC` (synthesis & post-PnR CEC) + official unmodified **`OpenROAD 26Q4`** (Bazel `-c opt`, `-GPU -GUI -Python`) + `OpenRCX` + `OpenSTA 3.2.0` + `KLayout 0.30.13` (`run_mode=deep`, `no_recommended=true`, `12` threads; official IHP `sg13g2.lvs` with `net_only=false`) + `Magic 8.3.703` (`-rcfile sky130A.magicrc`, `drc(full)`) + `Netgen 1.5.330` (strict `Final result:` parser).
> - **GPU participation (End-to-End Flow): `0% GPU` (`100% pure-Rust CPU`)** for both RustEDA and the open-source stack. Audited across all 29 step receipts and device-reporting artifacts (`synth/synthesis.json:map_backend = "cpu"`, `ir_drop/{power,ground}.json:device = "cpu"`, `0` GPU steps — eliminating an earlier Dec 7 regression where `ihp_aes_core` synthesis dispatched to Metal and ran slower). Both `--device auto` and `--device cpu` produce **bit-identical GDSII and SPEF SHA-256 hashes** on all four chips. Apple M6 Metal GPU acceleration applies strictly to explicitly labeled standalone / large-scale kernels in [§ 5 GPU Participation Audit](#5-explicit-cpu-vs-apple-m6-metal-gpu-participation-audit).
> - **STA DRV coverage note:** On all 4 designs, native `RustSTA` checks 100% of standard-cell pins (`0` unevaluated pins, `0/0/0` checked violations) and records `drv_status = "partial"` because top-level I/O ports have no Liberty cap/slew limit (matching standard OpenSTA behavior, where independent `OpenSTA 3.2.0` likewise reports `0/0/0` violations on RustEDA's outputs).

---

## 1. End-to-End Runtime, Memory & Speedup (Same Apple M6 Host, 12T, 0% GPU)

| Target (`PDK` / `SCL`) | Native M6 Open-Source E2E (RTL→GDS) | RustEDA M6 12T `--device auto` (`--device cpu`) | RustEDA RTL→GDS | **Same-Host E2E Speedup** | **RTL→GDS Speedup** | Peak RSS (RustEDA / OSS) | Compute / GPU | Native Flow / Mfg Gates |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | :---: | --- |
| **`ihp_picorv32_top`** (`ihp-sg13g2` / `sg13g2_stdcell`) | `442.66 s` (`258.33 s`) | **`15.30 s`** (`15.24 s`) | **`9.79 s`** | **`28.93×`** | **`26.40×`** | **`2,369`** / `3,630 MiB` (`1.53×`) | **CPU (0% GPU)** | `14/14` mfg (`flow_ok=false`¹) |
| **`ihp_aes_core`** (`ihp-sg13g2` / `sg13g2_stdcell`) | `526.56 s` (`272.39 s`) | **`18.75 s`** (`18.83 s`) | **`11.70 s`** | **`28.08×`** | **`23.29×`** | **`2,977`** / `3,174 MiB` (`1.07×`) | **CPU (0% GPU)** | **`14/14` PASS (`flow_ok=true`)** |
| **`ihp_sha256_core`** (`ihp-sg13g2` / `sg13g2_stdcell`) | `241.52 s` (`124.83 s`) | **`8.69 s`** (`8.81 s`) | **`5.76 s`** | **`27.79×`** | **`21.66×`** | **`1,440`** / `2,290 MiB` (`1.59×`) | **CPU (0% GPU)** | **`14/14` PASS (`flow_ok=true`)** |
| **`sky130_sha256_core`** (`sky130A` / `sky130_fd_sc_hd`) | `259.21 s` (`148.62 s`) | **`12.29 s`** (`12.26 s`) | **`8.81 s`** | **`21.09×`** | **`16.87×`** | **`1,285`** / `1,790 MiB` (`1.39×`) | **CPU (0% GPU)** | **`14/14` PASS (`flow_ok=true`)** |

- **Bit-exact CPU/Auto determinism:** `gds_sha256` and `spef_sha256` are **100% bit-identical** between `--device auto` and `--device cpu` on all four chips.
- **Outer `/usr/bin/time -l` timing:** Both RustEDA E2E wall times and peak RSS values come from the exact outer `/usr/bin/time -l` measurement on `rusteda flow run` (not just internal timers). Note that macOS `ru_maxrss` reports the peak resident set size of the largest single process in the tree rather than summing concurrent sibling signoff processes.

---

## 2. Stage-by-Stage Same-Host Apple M6 Breakdown (12T, Seconds)

Every pipeline stage below was timed on the same Apple M6 host. For DRC and LVS, both the **cross-GDS ratio** (against OSS's own GDS in the OSS E2E run) and the **same-GDS ratio** (running KLayout/Magic/Netgen on RustEDA's exact GDS) are disclosed explicitly:

| Stage (RustEDA vs. Native M6 Open-Source) | `ihp_sha256_core` (Rust / OSS → Speedup) | `ihp_picorv32_top` (Rust / OSS → Speedup) | `ihp_aes_core` (Rust / OSS → Speedup) | `sky130_sha256_core` (Rust / OSS → Speedup) |
| --- | ---: | ---: | ---: | ---: |
| **Synthesis** (`RustSys` vs `Yosys 0.71+ABC`) | `0.48` / `0.64 s` (**`1.34×`**) | `0.48` / `1.79 s` (**`3.74×`**) | **`0.60`** / `3.99 s` (**`6.61×`**) | `0.58` / `0.63 s` (**`1.08×`**) |
| **Floorplan + Place + CTS + Resize** (`RustROAD` vs `OpenROAD 26Q4`) | `1.86` / `2.77 s` (**`1.49×`**) | `2.84` / `3.41 s` (**`1.20×`**) | `3.36` / `3.94 s` (**`1.17×`**) | `2.19` / `2.97 s` (**`1.36×`**) |
| **Route + Antenna Closure** (`RustROAD` vs `OpenROAD 26Q4`) | **`3.07`** / `120.55 s` (**`39.3×`**) | **`6.03`** / `252.08 s` (**`41.8×`**) | **`7.25`** / `263.20 s` (**`36.3×`**) | **`5.57`** / `71.48 s` (**`12.8×`**) |
| **GDSII Streamout** (`RustROAD` vs `KLayout` / `Magic`) | **`0.23`** / `0.82 s` (**`3.6×`**) | **`0.31`** / `0.97 s` (**`3.1×`**) | **`0.35`** / `1.18 s` (**`3.4×`**) | **`0.31`** / `73.50 s` (**`237.1×`**) |
| **RCX + Power + IR Drop** (`RustRCX`/`RustROAD` vs `OpenRCX+PSM`) | `1.47` / `2.43 s` (`1.65×`) | `3.05` / `4.63 s` (`1.52×`) | `4.12` / `6.04 s` (`1.47×`) | `2.26` / `2.14 s` (`0.94×`) |
| **3-Corner Signoff STA** (`RustSTA` vs `3× OpenSTA 3.2.0`) | **`1.54`** / `2.66 s` (**`1.73×`**) | **`2.63`** / `5.17 s` (**`1.97×`**) | **`3.13`** / `6.52 s` (**`2.08×`**) | **`1.09`** / `2.85 s` (**`2.61×`**) |
| **Full-Chip DRC + Antenna** (vs OSS GDS / **same GDS**) | **`2.31`** / `88.7` (`102.6`) s (**`38.4×`** / **`44.5×`**) | **`5.04`** / `138.8` (`168.6`) s (**`27.6×`** / **`33.5×`**) | **`6.01`** / `190.5` (`200.7`) s (**`31.7×`** / **`33.4×`**) | **`1.53`** / `102.1` (`81.8`) s² (**`66.7×`** / **`53.4×`**) |
| **Full-Chip Device LVS** (vs OSS GDS / **same GDS**) | **`2.55`** / `22.2` (`27.3`) s (**`8.7×`** / **`10.7×`**) | **`5.11`** / `34.7` (`46.1`) s (**`6.8×`** / **`9.0×`**) | **`6.38`** / `49.7` (`55.0`) s (**`7.8×`** / **`8.6×`**) | **`2.51`** / `2.81` (`4.49`) s² (`1.12×` / **`1.79×`**) |
| **Total End-to-End Wall Clock** | **`8.69`** / `241.52 s` (**`27.8×`**) | **`15.30`** / `442.66 s` (**`28.9×`**) | **`18.75`** / `526.56 s` (**`28.1×`**) | **`12.29`** / `259.21 s` (**`21.1×`**) |

² On `sky130_sha256_core`, `Magic 8.3.703` (`-rcfile sky130A.magicrc`) runs full DRC, antenna checking, and LVS SPICE extraction in a single pass (`81.80 s` on RustEDA's GDS, `102.14 s` on OSS's GDS), followed by `Netgen 1.5.330` comparison (`4.49 s` on RustEDA's GDS, `2.81 s` on OSS's GDS); `RustLVS` (`2.51 s`) performs both GDS device extraction (via in-process `RustRCX`) and full graph isomorphism comparison directly from GDSII.

---

## 3. Why Amdahl's Law Drives the 21.1×–28.9× Same-Host Speedup

On `ihp_aes_core` (`526.56 s` native M6 open-source stack), **detailed routing (`263.20 s`, `50.0%`)** and **KLayout DRC + Antenna + full LVS signoff (`240.22 s`, `45.6%`)** account for **`95.6%` of total wall-clock time**, while Yosys synthesis is only **`0.76%` (`3.99 s`)**:

- Accelerating **synthesis alone** (`6.61×` faster) yields only **`1.01×`** end-to-end speedup ($526.6 \to 523.2\text{ s}$).
- Accelerating **all of RTL→GDS (`23.3×`)** while keeping external KLayout/OpenSTA signoff (`254.2 s`) hits an Amdahl wall at **`1.98×`** end-to-end ($526.6 \to 265.9\text{ s}$).
- Replacing **both** routing (`36.3×`) **and** signoff (`31.7×` fused `RustDRC`, `7.8×` `RustLVS`, `2.08×` 3-corner `RustSTA`, plus parallel post-GDS scheduling) removes the remaining serial ceiling and achieves **`28.1×` end-to-end** (`526.56 s → 18.75 s`) using **100% CPU (0% GPU)**.

---

## 4. Honest QoR & Independent External Referee Audit (Identical PDK, SDC & Corners)

Both RustEDA's and the open-source stack's final routed netlists, SPEFs, and GDSII layouts were evaluated under the **exact same `OpenSTA 3.2.0`** timing corners and official foundry signoff tools (**KLayout 0.30.13** `ihp-sg13g2.drc` / `antenna.drc` / `sg13g2.lvs net_only=false`, **Magic 8.3.703** `-rcfile sky130A.magicrc`, **Netgen 1.5.330** strict `Final result:` check, **Yosys 0.71** post-PnR CEC), with exact DEF centerline wirelength & stacked-via counting:

| Target | Flow | Non-Filler Area (µm²) | Routed WL (µm) / Vias | Matched SS Corner (`1.35 V` IHP / `1.60 V` SKY) Fmax & DRVs (sl/cap/fan) | Matched TT Corner (`1.50 V` IHP / `1.80 V` SKY) Fmax & Power | External Signoff (DRC / Ant / LVS / CEC) |
| --- | --- | ---: | ---: | --- | --- | --- |
| **`ihp_sha256_core`** | **RustEDA** | `142,418` (`+10.2%`) | **`583,907`** (`−7.0%`) / `81,554` | **`80.39 MHz`** (`+60.8%`) · **`0/0/0`** | **`118.89 MHz`** (`+55.1%`) · **`5.49 mW`** | **0** KL DRC · **0** KL Ant · **PASS** KL LVS · **PASS** CEC |
| | Open-Source M6 | **`129,236`** | `628,001` / **`70,742`** | `49.98 MHz` · `14/42/1` | `76.63 MHz` · `6.06 mW` | **0** KL DRC · `24` KL Ant · **PASS** KL LVS · **PASS** CEC |
| **`ihp_picorv32_top`** | **RustEDA** | `248,050` (`+6.2%`) | `1,102,286` / `147,168` | **`47.60 MHz`** (`+15.3%`) · **`0/0/0`** | **`58.18 MHz`** (`+12.0%`) · `8.22 mW` | **0** KL DRC · **0** KL Ant · **PASS** KL LVS · **PASS** CEC¹ |
| | Open-Source M6 | **`233,604`** | **`751,538`** / **`112,807`** | `41.28 MHz` · `1,672/18/1` FAIL | `51.94 MHz` · **`7.05 mW`** | **0** KL DRC · **0** KL Ant · **PASS** KL LVS · **PASS** CEC |
| **`ihp_aes_core`** | **RustEDA** | `305,984` (`+3.7%`) | `1,381,894` / `175,071` | **`63.84 MHz`** (`+29.5%`) · **`0/0/0`** | **`81.07 MHz`** (`+22.9%`) · `14.40 mW` | **0** KL DRC · **0** KL Ant · **PASS** KL LVS · **PASS** CEC |
| | Open-Source M6 | **`294,931`** | **`1,297,860`** / **`160,337`** | `49.31 MHz` · `107/124/4` FAIL | `65.94 MHz` · **`12.80 mW`** | **0** KL DRC · `170` KL Ant · **PASS** KL LVS · **PASS** CEC |
| **`sky130_sha256_core`** | **RustEDA** | `84,746` (`+13.9%`) | `642,015` / `114,462` | **`40.22 MHz`** (`+45.7%`) · **`0/0/0`** | **`77.88 MHz`** (`+45.8%`) · **`3.40 mW`** | **0** Magic DRC · **0** Magic Ant · **PASS** Netgen · **PASS** CEC |
| | Open-Source M6 | **`74,374`** | **`591,202`** / **`63,883`** | `27.61 MHz` · `2,945/243/0` FAIL | `53.40 MHz` · `3.41 mW` | **0** Magic DRC · `125` Magic Ant · **FAIL** Netgen³ · **PASS** CEC |

¹ On `ihp_picorv32_top`, physical manufacturability is `14/14 PASS`, but strict native `rusteda flow run` returns `flow_ok = false` because strict `rustsys lec` reports `LEC004` on uninitialized `cpuregs` (`2,143/2,143` state bits matched, `0` counterexamples); `--assume-full-case --uninitialized-dont-care` returns `equivalent` and live Yosys 0.71 post-PnR CEC (`mapped.v == routed.v`) passes.
³ On `sky130_sha256_core`, RustEDA passes strict Netgen 1.5.330 (`Final result: Circuits match uniquely.`), whereas the OSS stack's Magic-extracted netlist reports `Final result: Netlists do not match.` (even with `-rcfile sky130A.magicrc`). All three IHP designs pass official KLayout full LVS (`sg13g2.lvs`, `net_only=false`) on both RustEDA and OSS GDS outputs.

### Key QoR Takeaways (Honest Trade-Offs)
- **Where RustEDA wins decisively:** **Frequency (`+15.3%` to `+60.8%` higher Fmax** across matched SS corners and `+12.0%` to `+55.1%` at TT), **matched SS DRV closure (`0/0/0` checked DRVs** on all 4 chips vs. `14–2,945` slew and `18–243` cap violations in OpenROAD), **clean `0`-violation external antenna closure** across all 4 chips (vs. `0–170` post-DRT antenna items in single-pass OpenROAD, tied `0/0` on `picorv32`), **`1.07×–1.59×` lower peak RSS**, **lower power on both `sha256` chips**, and **`21.1×–28.9×` faster end-to-end turnaround**.
- **Where the native OpenROAD + Yosys stack still leads:** **Smaller non-filler cell area (`3.6%–12.2%` less area than RustEDA**, i.e., RustEDA uses `+3.7%` to `+13.9%` more cell area), **shorter wirelength** on 3 of 4 designs (`picorv32`, `aes`, `sky130_sha256`; RustEDA wins wirelength `−7.0%` on `ihp_sha256_core`), fewer vias, and lower TT power on `ihp_picorv32_top` and `ihp_aes_core` (primarily because RustEDA's resizer adds buffer/upsize area to close `0/0/0` DRVs and higher Fmax).

---

## 5. Explicit CPU vs. Apple M6 Metal GPU Participation Audit

To eliminate any ambiguity about whether speedups come from CPU Rust engineering or GPU offloading, every RustEDA workload measured on this Apple M6 Mac (2026-12-22) is explicitly labeled below:

| Workload / Module | Accelerator Used on Apple M6 | GPU Share | Measured Apple M6 Result (2026-12-22) |
| --- | --- | :---: | --- |
| **End-to-End Multi-Design RTL-to-GDS (all 4 chips above)** | **CPU-only (12-core Apple M6)** | **0% GPU** | **`21.1×–28.9×` E2E** vs native M6 OpenROAD/Yosys/KLayout/Magic/Netgen (`gpu_used=false` audited on every step, `--device auto` ≡ `--device cpu` bit-identical GDS/SPEF SHA-256) |
| **Phase 10 3-PDK Pure-Rust Campaign (`15+6` SV-2017 runs + `--infer-sram` SoC)** | **CPU-only (Apple M6)** | **0% GPU** | `16/16` PASS SoC in `21.91 s` / `59.0 MiB` RSS; `0` FN across 9 external referees (`3/15` primary native `ok: true`) |
| **`RustSpice` Standalone & 3-PDK OSDI Suite** | **CPU-only (Apple M6)** | **0% GPU** | **`69/69`** wins (`1.85×–10.52×`, median `2.97×`, `0` losses vs `ngspice-47` under default `--device auto`), **`22/22`** OSDI (`≤ 0.089%`, `1.71×–6.05×`) |
| **`RustSpice` Ozaki-II FP64 DGEMM ($n = 4096$)** | **Apple M6 Metal GPU** (`--device auto`) | **Metal GPU** | **`583.7 GFLOP/s`** (`235.5 ms`) — **`1.62×` vs 12T CPU** (`381.0 ms`) / **`9.13×` vs 1T**, `1.51e-15` rel. err (`auto` picks CPU for $n \le 512$, Metal for $n \ge 1024$; zero overrides) |
| **`RustSpice` DF64 Batched DC (`16k–131k` diode corners)** | **Apple M6 Metal GPU** (`--device auto`) | **Metal GPU** | **`1.35M–1.39M corners/s`** (`96.8 ms` / `131k`) — **`2.29×–2.33×` vs 12T CPU** (`1.60×` on 16k diode MC, `0` fallbacks; `auto` keeps all 100-stage CMOS batches on CPU where CPU is faster) |
| **`RustROAD` Large-Scale PDN `ir-drop` (`250k` nodes) & GUI** | **Apple M6 Metal GPU** (`≥ 250k` IR / `wgpu` GUI) | **Metal GPU** | Automatic Metal CSR-PCG activates at `250k` nodes (`3.30×` vs 12T CPU, `1.11e-16 V` diff); offscreen synthetic GUI `bench` hits **`706.2 FPS` (100k) / `553.8 FPS` (526k)** *(all PnR stages & `< 250k` IR-drop stay 100% CPU)* |
| **`RustRCX` Native 3D Field Solvers (`3d-fd` / `3d-bem`)** | **Apple M6 Metal GPU** (large 3D) | **Metal GPU** | Large 3D-FD / 3D-BEM field solves *(all 2.5D stdcell `21×–80×` Magic / `115×–263×` KPEX, 53k DEF `42.5 ms`, and 30.8k-FET SRAM extractions stay 100% CPU)* |
| **`RustEMS` Batched Dense Complex LU (`N = 1,536–2,560`, `batch = 8`)** | **Apple M6 Metal GPU** (live) | **Metal GPU** | **`123.7–411.1 ms`** vs `311.9–1,349.7 ms` (`8T` CPU baseline) — **`2.52×–3.28×`**, `3.40e-14` max rel err *(all PEEC/RWG sweeps, 16-port `pFFT`, and LNA/BPF RSI run 100% CPU)* |
| **`RustLayout` Interactive GUI & Multi-Frame Retina Bench** | **Apple M6 Metal GPU (`wgpu`)** | **Metal GPU** | **`289 FPS`** (`3.46 ms` P50) on `flat_fill_2gb`, **`272 FPS`** (`3.68 ms`) on `hier_sram_1gb`, **`111.1 FPS`** GPU XOR *(GDS/OASIS parse, `.rlay` reopen, headless CPU 4K render, editing & exact-DBU XOR are 100% CPU)* |
| **`RustSchem` Interactive `wgpu` Canvas** | **Apple M6 Metal GPU (`wgpu`)** | **Metal GPU** | **`1.30 ms` P50 (`767 FPS`)** @ 25k devices *(CLI `3.87–4.21 ms`, SVG/PDF/4K PNG `4.98–10.8 ms`, auto-layout `9.13 ms`, 10M-pt mipmap `5,779 FPS`, and co-sim are 100% CPU)* |
| **`RustSTA` Large Resident Kernel (`722k` nodes / `1M` arcs)** | **Apple M6 Metal GPU** (resident only) | **Metal GPU** | **`8.1 ms` DF64 / `5.6 ms` F32** resident kernel vs `9.2 ms` 12T / `54.4 ms` 1T CPU *(one-shot totals incl. upload/readback: `48.3/43.3 ms` vs `39.6 ms` 12T CPU; all signoff & E2E STA stay 100% CPU)* |
| **`RustLVS` / `RustSys` / `RustDRC` Optional/Large Metal Kernels** | **CPU default (0% GPU E2E) · Opt-in Metal** | **Optional GPU** | Hierarchical LVS, synthesis, and geometric DRC/antenna/latch-up stay 100% CPU in E2E; optional Metal kernels cover large flat 1-WL LVS, wide-level priority-cut map, and exact-`u64` density |
| **`RustSim` &amp; `RustSRAM`** | **CPU-only (Apple M6)** | **0% GPU** | `1.48×–2.46×` wall vs `iverilog`/`vvp`; `94/94` 1P &amp; `58/58` 2P measured SRAM wins |
