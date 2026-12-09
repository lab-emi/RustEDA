# Benchmarks & Verification Receipts (Apple M6 Native)

All benchmark numbers published across the RustEDA documentation site are measured **exclusively on a single quiet Apple M6 Mac** (`12` logical cores, `32 GiB` UMA, Apple M6 integrated Metal GPU, `macOS 27.2.1 arm64`, pinned LLVM `rustc 1.100.0`). Historical non-Mac (4-vCPU Linux VM) runs have been retired so every head-to-head comparison is strictly **same-host** and explicitly discloses **CPU vs. Apple M6 Metal GPU participation**.

---

## 1. Same-Host Apple M6 End-to-End RTL-to-GDS Campaign (12T · 0% GPU)

Full report & methodology: **[Same-Host Apple M6 Multi-Design Benchmark](benchmarks/multi-design.md)** · Receipt: [`apple-m6-same-host-20261207.json`](benchmarks/apple-m6-same-host-20261207.json).

Head-to-head on **identical RTL, identical PDKs/SCLs (`ihp-sg13g2` / `sg13g2_stdcell` and `sky130A` / `sky130_fd_sc_hd`), identical die/core area, identical `50.0 ns` clock, and `12` threads** against the native Apple Silicon `arm64` open-source ASIC stack (`Verilator 5.054` + `Yosys 0.71+ABC` + official unmodified `OpenROAD 26Q4` + `OpenRCX` + `OpenSTA 3.2.0` + `KLayout 0.30.13` deep + `Magic 8.3.703` + `Netgen 1.5.330`, running LibreLane 3.0.17's exact official PDN, dynamic `PL_TARGET_DENSITY = util + 0.10`, and RCX rules without Python orchestration overhead):

| Target (`PDK` / `SCL`) | Native M6 Open-Source E2E (RTL→GDS) | RustEDA M6 12T E2E (RTL→GDS) | **Same-Host E2E Speedup (GDS)** | Peak RSS (RustEDA / OSS) | Compute / GPU | Key QoR & Signoff Delta (Same OpenSTA 3.2.0) |
| --- | ---: | ---: | ---: | ---: | :---: | --- |
| **`ihp_picorv32_top`** (`ihp-sg13g2`) | `450.64 s` (`264.09 s`) | **`15.47 s`** (`9.79 s`) | **`29.1×`** (`27.0×`) | **`2,299`** / `3,108 MiB` (`1.35×`) | **CPU (0% GPU)** | **`+22.7%`** SS 1.08V / **`+37.3%`** TT Fmax, **`0/0/0` DRVs** vs `1,807/0/1`, `0/0` KL DRC/Ant |
| **`ihp_sha256_core`** (`ihp-sg13g2`) | `238.51 s` (`118.75 s`) | **`8.83 s`** (`5.81 s`) | **`27.0×`** (`20.4×`) | **`1,441`** / `2,088 MiB` (`1.45×`) | **CPU (0% GPU)** | **`−3.8%` WL**, **`+8.8%`** SS 1.35V / TT Fmax, **`0/0/0` DRVs**, **`0`** vs `42` KL Ant |
| **`ihp_aes_core`** (`ihp-sg13g2`) | `521.67 s` (`262.30 s`) | **`19.72 s`** (`12.44 s`) | **`26.5×`** (`21.1×`) | **`2,631`** / `3,006 MiB` (`1.14×`) | **CPU (0% GPU)** | **`+37.9%`** SS 1.35V / **`+39.0%`** TT Fmax, **`0`** vs `172` KL Ant, `4.0×` synth |
| **`sky130_sha256_core`** (`sky130A`) | `264.19 s` (`148.52 s`) | **`12.14 s`** (`8.64 s`) | **`21.8×`** (`17.2×`) | **`1,133`** / `1,768 MiB` (`1.56×`) | **CPU (0% GPU)** | **`+34.8%`** SS Fmax, **`0/0/0` DRVs** vs `3,040/194/0`, lower TT power, `0/0` Magic DRC/Ant |

- **GPU participation in E2E:** **`0% GPU` (`100% pure-Rust CPU`)**. Both `--device auto` and `--device cpu` produce bit-identical GDSII and SPEF SHA-256 hashes on all 4 chips (`auto` vs `cpu`: `8.83/9.13 s`, `15.47/16.19 s`, `19.72/19.91 s`, `12.14/12.26 s`).
- **Honest area/WL disclosure:** Native OpenROAD + Yosys produces `4.1%–13.9%` smaller non-filler cell area across the four designs and shorter wirelength on 3 of 4 (`picorv32`, `aes`, `sky130_sha256`), largely because RustEDA's resizer buffers/upsizes aggressively to close **`0/0/0` DRVs** and **`+23%–39%` higher Fmax** where OpenROAD left `1,807` (`picorv32`) and `3,040/194` (`sky130_sha256`) DRV violations.

---

## 2. Explicit CPU vs. Apple M6 Metal GPU Participation Matrix

Every module benchmark below is measured on this Apple M6 host and explicitly tagged as **`CPU-only (0% GPU)`** or **`Apple M6 Metal GPU`**:

| Module & Benchmark | RustEDA Result (Apple M6) | Same-Host Open-Source Reference | Speedup / Verdict | Compute / GPU Mode |
| --- | ---: | ---: | --- | :---: |
| **E2E Multi-Design Flow** (`4` chips, IHP & SKY130, 12T) | **`8.83–19.72 s`** E2E (`5.81–12.44 s` GDS) | `238.51–521.67 s` (`OpenROAD 26Q4` stack) | **`21.8×–29.1×` E2E** (`17.2×–27.0×` GDS), `14/14` PASS | **CPU-only (0% GPU)** |
| **Phase 10 3-PDK Pure-Rust Campaign** (`15+6` SV-2017 chips + `--infer-sram` SoC) | **`16/16` PASS** SoC (`21.91 s` / `59.0 MiB`) | `9` live black-box referees (`0` FN) | `0` Python, `0` `sv2v`, `24.6×–81.1×` fewer stdcells w/ `--infer-sram` | **CPU-only (0% GPU)** |
| **`RustSys`** (Multi-design synth, lint, SAT/IC3 LEC) | **`0.47–0.98 s`** (`sha256`/`picorv32`/`aes`/`sky130`) | `Yosys 0.71+ABC` (`0.61–3.90 s`) | **`1.03×–4.00×`** faster (`33/33` lint, `24/24` LEC, `44/44` mut.) | **CPU-only (0% GPU)** *(opt-in Metal cut-map `1.64×` vs 1T)* |
| **`RustSim`** (3-PDK 4-state Verilog + IEEE 1497 SDF) | **`8,257 / 8,257`** cycles × 3 PDKs | `iverilog 13.0` / `vvp` | **`1.58×–2.41×`** faster, `14/14` SDF mutants, `O(1)` VCD | **CPU-only (0% GPU)** |
| **`RustROAD`** (In-flow routing + antenna, 4 chips, 12T) | **`3.08–7.51 s`** (`0.24–0.35 s` GDS) | `OpenROAD 26Q4` (`76.2–257.6 s`) / `Magic` (`68.5 s`) | **`14.3×–42.3×`** route+ant · **`217×`** Magic GDS · `106k/526k` scale | **CPU-only (0% GPU)** |
| **`RustROAD`** (`ir-drop` CSR-PCG on **250k-node PDN**) | **`92.7 ms`** (Metal mixed-prec. PCG) | `305.9 ms` (12T) / `372.6 ms` (2T) CPU | **`3.30×` vs 12T · `4.02×` vs 2T**, `1.11e-16 V` diff | **Apple M6 Metal GPU** *(threshold `≥ 250k` nodes)* |
| **`RustSRAM`** (3-PDK self-sufficient SRAM & RegFile) | **`0` legacy tool calls** (`8192×32` mux-8) | IHP prebuilt SRAMs / `ngspice-47` | **`94/94` 1P & `58/58` 2P wins** (`0` losses), `≤ 0.56%` Lib err | **CPU-only (0% GPU)** |
| **`RustSTA`** (3-corner signoff STA, 4 chips, 12T) | **`1.22–3.30 s`** (SS+TT+FF) | `3× OpenSTA 3.2.0` (`2.63–6.10 s`) | **`1.70×–2.30×`** faster, **`≤ 0.30 ps` / `≤ 0.02%` Fmax** parity | **CPU-only (0% GPU)** *(722k resident Metal kernel `1.19×` vs 12T)* |
| **`RustRCX`** (2.5D stdcells, 53k DEF & 30.8k-FET SRAM) | **`6–19 ms`** stdcells · **`41.2 ms`** DEF · **`0.388 s`** hier. SRAM | `Magic 8.3.703` & `KPEX 0.10.0` | **`18×–229×`** stdcells (`6×–67×` less RAM), `≤ 1.43%` cap err | **CPU-only (0% GPU)** |
| **`RustRCX`** (Native 3D field solvers: `3d-fd` / `3d-bem`) | **`266.2 ms`** (`3d-fd`) · **`133.3 ms`** (`3d-bem`) | `522.0 ms` / `189.9 ms` (12T CPU) | **`2.0×`** (`3d-fd`) · **`1.42×`** (`3d-bem`) vs 12T CPU | **Apple M6 Metal GPU** |
| **`RustEMX`** (v0.2 3D PEEC, RWG-MPIE & 16-port 2D `pFFT`) | **`78–293 ms`** IC · **`9.40 s`** `12k`-unk `pFFT` (`1.01 GiB`) | `AWS Palace v0.20` 3D/3D-Solid O2 (`50.5–4,623 s`) | **`57×–7,175×`**, `0.69%–1.23%` Q / `-0.47%` SRF, `0.16°–1.69°` phase, **28 GHz LNA (`\|ΔS21\| = 0.106 dB`) & KiCad BPF (`0.034 dB`) RSI** | **CPU-only (0% GPU)** |
| **`RustEMX`** (Batched dense complex LU, `N = 1,536–2,560`, `batch = 8`) | **`119.1–392.5 ms`** (simdgroup LU + f64 refine) | `297.5–1,329.1 ms` (12T CPU) | **`2.50×–3.39×` vs 12T CPU**, **`3.40e-14`** max rel err | **Apple M6 Metal GPU** |
| **`RustSpice`** (69-case perf + 22-case 3-PDK OSDI) | **`874/874` PASS** (`0` FAIL), `22/22` OSDI | `ngspice-47` (SPARSE 1.3 & KLU) | **`69/69` wins (`1.47×–11.5×`)**, OSDI **`1.71×–6.05×`** (`≤ 0.089%`) | **CPU-only (0% GPU)** |
| **`RustSpice`** (Ozaki-II FP64 DGEMM & DF64 Batch DC) | **`672.0 GFLOP/s`** ($n=4096$) · **`1.56M corners/s`** | `370 ms` / `222 ms` (12T CPU) | **`1.81×`** Ozaki-II · **`2.64×`** DF64 Batch DC vs 12T CPU | **Apple M6 Metal GPU** |
| **`RustDRC`** (Fused full-chip DRC+Ant+LU, 4 chips, 12T) | **`1.84–6.21 s`** (`0` viol.) | `KLayout 0.30` deep (`88.6–189.0 s`) / `Magic` (`106.5 s`) | **`28.5×–35.7×`** vs KLayout · **`57.9×`** vs Magic, `108/108` mut., `0` FN | **CPU-only (0% GPU)** *(exact-`u64` density also supports Metal)* |
| **`RustLVS`** (Full-chip 88k–190k-FET GDS LVS, 12T) | **`2.44–6.72 s`** (`0` mism.) · **`18.6 ms`** SRAM | `KLayout` deep ext + `Netgen` (`24.1–54.6 s`) / `Netgen` (`81.2 ms`) | **`6.6×–9.9×`** full-chip IHP · **`4.38×`** SRAM, `30/30` parity, `60/60` mut. | **CPU-only (0% GPU)** *(36k flat Metal 1-WL `1.09×` vs 12T)* |
| **`RustLayout`** (Parse, `.rlay`, XOR & Interactive 3K View) | **`120–400+ FPS`** GPU · **`69.2 ms`** CPU render · `0.048 ms` `.rlay` | `KLayout 0.30.13` (`3.3×–12.7×` slower parse) | **`4.68×`** Retina GPU vs 12T CPU; `20/20` exact-DBU XOR | **Metal GPU (`wgpu` view/bench)** · **CPU (`render`/parse/XOR)** |

---

## 3. Detailed Campaign & Engine Reports

- **[Same-Host Apple M6 Multi-Design Campaign](benchmarks/multi-design.md)** ([`apple-m6-same-host-20261207.json`](benchmarks/apple-m6-same-host-20261207.json)) — Full 4-design head-to-head against native Apple M6 `OpenROAD 26Q4` + `Yosys 0.71` + `OpenSTA 3.2.0` + `KLayout 0.30.13` + `Magic 8.3.703` + `Netgen 1.5.330` (`21.8×–29.1×` E2E, `0% GPU`).
- **[Phase 10 Pure-Rust 3-PDK & 9-Referee Campaign](benchmarks/phase10-pure-rust-campaign.md)** ([`phase10-pure-rust-campaign.json`](benchmarks/phase10-pure-rust-campaign.json)) — Zero-Python 3-PDK SV-2017 closure (`IHP SG13G2`, `SKY130A`, `GF180MCU D`), `--infer-sram` SoC (`16/16` PASS), `macro-place` & `pdn` wiring, `106k–526k` scale (`≤ 540.5 MiB` RSS), and `0` false negatives across 9 live external referees (all measured on this Apple M6 Mac, `0% GPU`).
- **[RustSpice vs. ngspice-47 & Apple Metal Ozaki-II / DF64](../modules/RustSpice/docs/benchmark_report.md)** — `69/69` CPU wins (`1.47×–11.5×`), `22/22` live 3-PDK OSDI (`1.71×–6.05×`, `≤ 0.089%`), `874/874` differential accuracy, plus Apple M6 Metal GPU [Ozaki-II FP64](../modules/RustSpice/docs/ozaki_gpu_acceleration.md) (`672.0 GFLOP/s`) & [DF64 Batch DC](../modules/RustSpice/docs/gpu_batch_report.md) (`1.56M corners/s`).
- **[RustSRAM 3-PDK Scoreboards](../modules/RustSRAM/docs/benchmarks.md)** — `94/94` 1P & `58/58` 2P wins vs. IHP prebuilt macros (`0` losses), 3-PDK self-sufficiency (`0` legacy tool calls), and `8192×32` mux-8 scale.
- **[RustRCX vs. Magic & KPEX](../modules/RustRCX/docs/benchmarks.md)** — `18×–229×` faster stdcells, `41.2 ms` 53k DEF, `0.388 s` hierarchical 30.8k-FET SRAM, and Metal-accelerated `3d-fd` / `3d-bem`.
- **[RustEMX v0.2 vs. 3D AWS Palace Order-2, 16-Port `pFFT`, 28 GHz LNA & KiCad BPF RSI](../modules/RustEMX/docs/benchmarks.md)** ([`rustemx-v02-apple-m6-20261208.json`](benchmarks/rustemx-v02-apple-m6-20261208.json) · [v0.1 baseline](benchmarks/rustemx-apple-m6-20261207.json)) — `57×–7,175×` faster 3D thick-metal PEEC & conformal RWG-MPIE (`0.69%–1.23%` Q, `-0.47%` SRF, `0.16°–1.69°` phase, `0% GPU`), `9.40 s / 1.01 GiB` 16-port `12k`-unknown stratified `pFFT`, `3.39×` Metal batched complex LU (`3.40e-14`), `11/11` Hamiltonian-passive VF, Sim-to-Real calibration (`-75.4%` holdout RMS), unconstrained 28 GHz LNA RSI (`S21 = 17.09 dB`, `|ΔS21| = 0.106 dB`, `|ΔNF| = 0.058 dB` vs 3D-solid Palace O2 + `ngspice-47`), and 28 GHz native KiCad BPF RSI (`|Δf0| = 0.208 GHz`, `|ΔS21| = 0.034 dB`, `0/0` KiCad `10.0.8` DRC).
- **[RustDRC](../modules/RustDRC/docs/benchmarks.md) · [RustLVS](../modules/RustLVS/docs/benchmarks.md) · [RustSim](../modules/RustSim/docs/benchmarks.md) · [RustLayout](../modules/RustLayout/docs/benchmarks.md)** — Full Apple M6 verification and throughput receipts.
