---
title: Frequently Asked Questions (FAQ) — RustEDA Open-Source ASIC Suite
description: Answers to common questions about RustEDA's pure-Rust RTL-to-GDS flow, benchmarks vs LibreLane and OpenROAD, supported open PDKs (SKY130A, IHP SG13G2, GF180MCU D), verification rigor, standalone engine usage, and AI-agent design loops.
---

# Frequently Asked Questions

## General & Architecture

### What is RustEDA?
**RustEDA** is a clean-room, Apache-2.0 licensed **open-source Electronic Design Automation (EDA) and RTL-to-GDS ASIC suite** written in **100% pure Rust**. It consists of **11 independently versioned submodules** (`RustSys`, `RustSTA`, `RustROAD`, `RustRCX`, `RustDRC`, `RustLVS`, `RustSim`, `RustSRAM`, `RustSpice`, `RustLayout`, and `RustEDA-Common`) plus the unified **`RustEDA` CLI, zero-Python declarative flow executor (`rusteda flow`), and `RustEDA Studio` workbench**.

### Does RustEDA depend on Python, Tcl, C++, or Docker at runtime?
**No.** A pure-Rust `rusteda flow run --verify native` execution spawns **`0` Python subprocesses**, **`0` `sv2v` invocations**, and **`0` background daemons**. Python is only used for optional developer helper scripts (`./dev`) and building the static MkDocs documentation site, or if you explicitly opt into `--verify referee` to cross-check against external foundry tools (`KLayout`, `Magic`, `Netgen`, `OpenSTA`, `Yosys`, `ABC`, `Verilator`, `iverilog`, `ngspice`).

### Can I use individual RustEDA modules standalone without switching my entire flow?
**Yes.** Every submodule is an independent Cargo workspace reading and writing standard EDA file formats (`SystemVerilog-2017`, `Verilog`, `Liberty .lib`, `SDC`, `LEF/DEF`, `IEEE 1481 SPEF`, `IEEE 1497 SDF`, `SPICE/CDL`, `VCD/SAIF`, `GDSII`, `OASIS`, KLayout `.lyrdb` & `.lyp`). For example, you can drop `RustLayout` into a KLayout workflow, run `RustSTA` on OpenRCX SPEF, use `RustSRAM` to compile custom memories for OpenROAD, or invoke `RustSpice` with OpenVAF `.osdi` models standalone.

---

## Performance & Amdahl's Law

### How fast is RustEDA compared to LibreLane / OpenLane / OpenROAD?
Two complementary, receipt-backed views answer this honestly:

1. **2026-12-07 100×+ Pure-Rust Multi-Design Campaign (Apple M6 12T / 4T, `0` Python, `14/14` PASS, live same-host referees):**
   - **`ihp_aes_core`**: **`18.76 s`** (`22.35 s` @ 4T) vs. `2,575.37 s` LibreLane ref (**`137.3×`** @ 12T / **`115.2×`** @ 4T); same-host **36.7×** KLayout DRC (`0/0`), **14.1×** KLayout+Netgen LVS, **5.46×** & `−0.9%` area vs. Yosys+ABC.
   - **`ihp_picorv32_top`**: **`15.51 s`** (`17.68 s` @ 4T) vs. `1,870.79 s` (**`120.6×`** / **`105.8×`**); same-host **38.5×** KLayout DRC (`0/0`), **12.7×** LVS, exact `0.00%` OpenSTA Fmax parity (`47.60 MHz`).
   - **`sky130_sha256_core`** (identical `sky130_fd_sc_hd`): **`11.58 s`** (`12.93 s` @ 4T) vs. `1,375.56 s` (**`118.8×`** / **`106.4×`**); same-host **51.2×** Magic DRC (`0/0`), Netgen `Circuits match uniquely.`, **`−8.1%` smaller area**, **`+22.1%` higher Fmax**, and **`0/0/0` DRVs** vs. LibreLane's `605/68/1` failure.
   - **`ihp_sha256_core`**: **`8.85 s`** (`8.39 s` post-cleanup / `10.12 s` @ 4T) vs. `907.73 s` (**`102.5×`–`108.2×`** / **`89.7×`**); same-host **42.1×** KLayout DRC (`0/0`), **14.2×** LVS.
   *(Cross-host LibreLane E2E ratios compare Apple M6 runs against frozen 4-vCPU Linux LibreLane baselines; all external referee speedups are same-host Apple M6 head-to-heads. See [Multi-Design Report](benchmarks/multi-design.md).)*

2. **Paired Same-Host 4-vCPU Linux Quiet-Host Baselines (identical CPU/RAM cgroups vs. LibreLane 3.0.17):**
   - **Ibex + 2 SRAMs (IHP SG13G2, 3-block median)**: **219.6 s vs. 1,745.5 s** (**7.95× faster** to GDS; **3.27×** including serial external signoff; **9/9 PASS** vs. LibreLane timing failure).
   - **Ibex + 2 OpenRAMs (SKY130A, clean single binary, non-PGO)**: **499.6 s vs. 1,771.8 s** (**3.55× faster**, **631 MiB** peak RSS vs. ~2.2 GiB, `0/0` DRC, `0/0/0` DRVs, `−35.3%` power).
   - **Ibex + 1 SRAM + fill (GF180MCU D, 3-block median)**: **591.3 s vs. 885.6 s** (**1.50× faster**).
   - **Non-Ibex open-source cores (IHP SG13G2, 50 ns)**: `picorv32_top` (**8.39×**), `aes_core` (**6.62×**), `sha256_core` (**5.40×**), all **8/8 PASS** with **3.6×–4.8× less peak RAM**; plus SKY130A `sha256_core` (**1.59×**, `0/0` DRC).

### Why does Amdahl's Law matter so much in RTL-to-GDS?
On Ibex SG13G2 (`3,283 s` LibreLane end-to-end baseline), **synthesis is only `3.9%`** of total wall time (`129 s`), while **routing is `75.3%` of GDS time (`2,083 s`)**. Accelerating synthesis alone by `40×` yields only **`1.04×`** end-to-end speedup. Even after RustEDA cut RTL→GDS by `7.8×` (`2,766 s → 355 s`), legacy external KLayout/Magic/Netgen signoff became **`52.7%` (`396 s`)** of RustEDA's wall time. Replacing every stage in pure Rust (`RustSys`, `RustROAD`, `RustSTA`, `RustRCX`, `RustDRC`, `RustLVS`, `RustSim`) is the only way to eliminate every serial bottleneck.

### Which steps in an RTL-to-GDS flow repeat in iterative loops?
Four major closure loops repeat until the layout converges:
1. **Place / CTS ↔ STA / In-Memory Resizer (`2–4×`)**: Fixes setup, hold, max-cap, max-slew, and fanout DRVs. LibreLane restarts OpenSTA `6×` and resizer `4×` via files; RustEDA shares zero-clone `Arc<TimingLib>` in memory (`3.04×–3.15×` faster).
2. **Global / Detailed Routing ↔ Antenna Repair (multi-pass)**: Rip-up & reroute resolves routing DRCs, and `close-antenna` inserts diodes or layer jumpers until `0` antenna violations remain.
3. **Post-Route RCX → STA / Power / IR-Drop ↔ Post-Route ECO**: Real extracted SPEF and VCD-annotated IR/EM feed targeted post-route fixes if any corner violates timing or voltage drop.
4. **Formal LEC (`×2`) & Parallel Signoff**: `RustSys lec` runs twice (post-synthesis AND post-route vs. golden RTL), while `RustSim` streams VCD activity back into `RustSTA power` and `RustROAD ir-drop`, and `RustDRC`/`RustLVS` emit `rustlayout.overlay.v1` markers for repair.

---

## PDKs, Verification & Silicon Readiness

### Which open-source PDKs are supported?
RustEDA supports three open foundry PDKs end-to-end:
- **IHP SG13G2** (`sg13g2_stdcell` and `EZ130 8T` standard cells, drawn `RustSRAM` macros, PSP103 OSDI)
- **SkyWater SKY130A** (`sky130_fd_sc_hd`, `RustSRAM` & OpenRAM macros, BSIM4 OSDI)
- **GlobalFoundries GF180MCU D** (`gf180mcu_fd_sc_mcu7t5v0` / `9t5v0`, `RustSRAM` & foundry SRAM macros, BSIM4/BSIM3 OSDI)

### How does RustEDA prove its tools are correct?
RustEDA never grades its own homework in isolation. Every engine is tested against:
- **9 live black-box external referee tools**: `KLayout 0.30.13`, `Magic 8.3.703`, `Netgen 1.5.330`, `OpenSTA 3.2.0` (`≤ 0.298 ps` across 20/20 corners), `Yosys 0.71` + `ABC 1.01` (`30/30` LEC proofs), `Verilator 5.054` (`15/15`), `iverilog 13.0`/`vvp` (`15/15` + `8,257/8,257` cycles/PDK), and `ngspice-47` (`22/22` live 3-PDK OSDI fixtures `≤ 0.089%`).
- **Planted hostile mutant suites**: `108/108` DRC mutants, `60/60` LVS mutants, `44/44` LEC mutants, `33/33` lint mutants, `20/20` exact-DBU XOR mutants, `14/14` SDF timing-check mutants, and `10/10` PDN/IR fault mutants — achieving **`0` false negatives** in Phase 10.

### Is RustEDA ready for commercial foundry tapeout signoff?
Use **`--verify native`** for rapid architecture exploration, RTL-to-GDS optimization, CI, and AI-agent iteration loops, and run **`--verify referee`** (invoking the foundry's official KLayout/Magic/Netgen signoff decks) for final MPW or foundry tapeout signoff. See [Qualification Scope & Known Limits](verification.md).

---

## AI Agents, Platforms & Licensing

### Why is RustEDA designed as "AI-agent-native"?
AI coding and hardware-design agents struggle with traditional EDA tools that take 30–60 minutes per run, emit unstructured megabyte log files, hide undocumented config schemas, corrupt shared directories under parallel tool calls, and silently ignore unsupported constraints. RustEDA fixes all five: **minute-scale turnaround**, **self-documenting schema & config generators** (`rusteda flow schema` / `steps` / `init-config`, `rustroad schema`, `rustsram schema` / `init-spec` — cutting blind agent RTL-to-GDS turns by **51.6%**), **unified global CLI flags** (`--device auto`, `--threads 0`, `--format text|json`) with **shell-safe handles** (`rev3`, `path1`, `sel1`), **optimistic `--base-rev` locking (`REVISION_CONFLICT`)** with daemonless mmap reads, and **explicit `unverified` / coded error receipts** that never hallucinate a pass.

### What operating systems, CPUs, and GPUs are supported?
Both **Linux (`x86_64` / `aarch64`)** and **macOS (`arm64` Apple Silicon)** are supported with Rust `1.100.0+`. Every one of the 11 binaries defaults to **`--device auto`** (honoring `$RUSTEDA_DEVICE`), using `rusteda-compute`'s 6-dimensional `HardwareProfile × WorkloadProfile` scheduler to pick the fastest backend automatically — engaging **Apple Silicon Metal** (`RustSpice` `672 GFLOP/s` Ozaki-II FP64 & `1.56M corners/s` DF64 batch DC, `RustROAD` `4.02×` IR-drop PCG, `RustRCX` `2.0×` 3D-FD / `1.42×` 3D-BEM, `RustLayout` `120–400+ FPS` `wgpu`, `RustSTA`/`RustLVS`/`RustSys`/`RustDRC`) or **NVIDIA CUDA** when beneficial, while **always falling back safely to deterministic pure-Rust CPU execution** whenever neither Metal nor CUDA is compiled or available.

### What license is RustEDA released under?
**Apache-2.0** across `RustEDA` and all 11 clean-room submodules. External reference tools, PDK rule decks, and third-party RTL benchmarks retain their respective licenses and are invoked strictly as black-box executables over standard file formats.
