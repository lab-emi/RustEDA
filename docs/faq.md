---
title: Frequently Asked Questions (FAQ) — RustEDA Open-Source ASIC Suite
description: Answers to common questions about RustEDA's pure-Rust RTL-to-GDS flow, same-host Apple M6 benchmarks vs OpenROAD 26Q4 and KLayout/Magic/Netgen, CPU vs Metal GPU participation, supported open PDKs, verification rigor, and AI-agent design loops.
---

# Frequently Asked Questions

## General & Architecture

### What is RustEDA?
**RustEDA** is a clean-room, Apache-2.0 licensed **open-source Electronic Design Automation (EDA) and RTL-to-GDS, Analog/RF &amp; Mixed-Signal ASIC suite** written in **100% pure Rust**. It consists of **13 independently versioned submodules** (`RustSchem`, `RustSys`, `RustSTA`, `RustROAD`, `RustRCX`, `RustEMS`, `RustDRC`, `RustLVS`, `RustSim`, `RustSRAM`, `RustSpice`, `RustLayout`, and `RustEDA-Common`) plus the unified **`RustEDA` CLI, zero-Python declarative flow executor (`rusteda flow`), lock-step mixed-signal co-simulator (`rusteda-ams`), and `RustEDA Studio` workbench**.

### Does RustEDA depend on Python, Tcl, C++, or Docker at runtime?
**No.** A pure-Rust `rusteda flow run --verify native` execution spawns **`0` Python subprocesses**, **`0` `sv2v` invocations**, and **`0` background daemons**. Python is only used for optional developer helper scripts (`./dev`) and building the static MkDocs documentation site, or if you explicitly opt into `--verify referee` to cross-check against external foundry tools (`KLayout`, `Magic`, `Netgen`, `OpenSTA`, `Yosys`, `ABC`, `Verilator`, `iverilog`, `ngspice`).

### Can I use individual RustEDA modules standalone without switching my entire flow?
**Yes.** Every submodule is an independent Cargo workspace reading and writing standard EDA file formats (`SystemVerilog-2017`, `Verilog`, `Liberty .lib`, `SDC`, `LEF/DEF`, `IEEE 1481 SPEF`, `IEEE 1497 SDF`, `SPICE/CDL`, `VCD/SAIF`, `GDSII`, `OASIS`, KLayout `.lyrdb` & `.lyp`). You can drop `RustLayout` into a KLayout workflow, run `RustSTA` on OpenRCX SPEF, use `RustSRAM` to compile custom memories for OpenROAD, or invoke `RustSpice` with OpenVAF `.osdi` models standalone.

---

## Performance, Amdahl's Law & GPU Participation

### How fast is RustEDA compared to OpenROAD / LibreLane / KLayout / Magic / Netgen on the exact same hardware?
All published benchmarks are measured **same-host on a single quiet Apple M6 Mac** (`12` cores, `32 GiB` UMA, `macOS 27.2.1 arm64`, LLVM `rustc 1.100.0`) against the **native Apple Silicon `arm64` open-source stack** (`Verilator 5.054` + `Yosys 0.71/ABC` + official unmodified `OpenROAD 26Q4` + `OpenRCX` + `OpenSTA 3.2.0` + `KLayout 0.30.13` deep + `Magic 8.3.703` + `Netgen 1.5.330`) using identical RTL, PDK/SCL, die/core area, `50.0 ns` clock, and `12` threads (zero Docker, zero Python wrapper overhead, exact LibreLane 3.0.17 PDN & dynamic `PL_TARGET_DENSITY = util + 0.10`):

- **`ihp_picorv32_top`** (`ihp-sg13g2` / `sg13g2_stdcell`): **`15.47 s`** vs. `450.64 s` (**`29.1×` E2E**, **`27.0×`** RTL→GDS, `1.35×` less RAM, **`+22.7%`** SS 1.08V / **`+37.3%`** TT Fmax, `0/0/0` DRVs vs `1,807/0/1`, `14/14` PASS).
- **`ihp_sha256_core`** (`ihp-sg13g2` / `sg13g2_stdcell`): **`8.83 s`** vs. `238.51 s` (**`27.0×` E2E**, **`20.4×`** RTL→GDS, `1.45×` less RAM, **`−3.8%` WL**, **`+8.8%`** SS 1.35V / TT Fmax, `0/0/0` DRVs, `0` vs `42` KL antenna).
- **`ihp_aes_core`** (`ihp-sg13g2` / `sg13g2_stdcell`): **`19.72 s`** vs. `521.67 s` (**`26.5×` E2E**, **`21.1×`** RTL→GDS, `1.14×` less RAM, **`+37.9%`** SS 1.35V / **`+39.0%`** TT Fmax, `0` vs `172` KL antenna).
- **`sky130_sha256_core`** (`sky130A` / `sky130_fd_sc_hd`): **`12.14 s`** vs. `264.19 s` (**`21.8×` E2E**, **`17.2×`** RTL→GDS, `1.56×` less RAM, **`+34.8%`** SS Fmax, `0/0/0` DRVs vs `3,040/194/0`, lower TT power, `0/0` Magic DRC/Ant, Netgen PASS).

See [Same-Host Apple M6 Multi-Design Report](benchmarks/multi-design.md) for the complete stage table and honest area/wirelength trade-offs.

### How much does GPU acceleration contribute to these speedups?
- **End-to-End RTL-to-GDS Pipeline (`21.8×–29.1×` above): `0% GPU` (`100% pure-Rust CPU`).** Both `--device auto` and `--device cpu` produce **bit-identical GDSII and SPEF SHA-256 hashes** on all four designs (`auto` vs `cpu`: `8.83/9.13 s`, `15.47/16.19 s`, `19.72/19.91 s`, `12.14/12.26 s`), because `rusteda-compute` intentionally keeps `≤ 20k`-cell E2E stages on the 12-core CPU to avoid GPU dispatch overhead.
- **Standalone / Large-Scale Apple M6 Metal GPU Kernels:** Metal GPU is used in explicitly labeled large-scale or interactive kernels:
  - `RustSpice`: Ozaki-II FP64 DGEMM (`672.0 GFLOP/s`, `1.81×` vs 12T CPU) & DF64 Batched DC (`1.56M corners/s`, `2.64×` vs 12T CPU) — while standalone SPICE `69/69` & `22/22` OSDI are `0% GPU`.
  - `RustROAD`: `≥ 250k`-node PDN `ir-drop` CSR-PCG (`92.7 ms`, `3.30×` vs 12T / `4.02×` vs 2T CPU, `1.11e-16 V` diff) — while PnR and `< 250k`-node IR-drop are `0% GPU`.
  - `RustRCX`: `3d-fd` (`2.0×` vs 12T CPU) & `3d-bem` (`1.42×` vs 12T CPU) — while 2.5D DEF/GDS extraction is `0% GPU`.
  - `RustEMS` (v0.2): batched simdgroup complex LU + `f64` iterative refinement (`batch = 8`, `N = 1,536–2,560`, `119.1–392.5 ms`, `2.50×–3.39×` vs 12T CPU, `3.40e-14` rel. parity) — while multi-frequency IC/PCB sweeps, 16-port `pFFT`, and both 28 GHz LNA & KiCad BPF RSI loops are `0% GPU`.
  - `RustSchem`: `wgpu` interactive/multi-frame canvas (`1.29 ms` P50 / `777 FPS` at 25k devices, Retina `3024×1964`) — while CLI startup (`3.34 ms`), SVG/PDF/4K PNG export, Razavi auto-layout, 10M-pt mipmap plotting, and `rusteda-ams` co-simulation are `0% GPU`.
  - `RustLayout`: `wgpu` interactive/multi-frame rendering (`120–400+ FPS`, `4.68×` vs 12T CPU) — while cold single-frame CLI `render` (`69.2 ms`), parsing, `.rlayout` editing/PCells/SDL, and exact-DBU XOR are `0% GPU`.
  - `RustSTA` (722k-node resident kernel `1.19×` vs 12T), `RustLVS` (36k-FET flat 1-WL `1.09×` vs 12T), `RustSys` (opt-in Metal cut-map `1.64×` vs 1T), and `RustDRC` (exact-`u64` density).
  - `RustSim` & `RustSRAM`: `0% GPU` (100% CPU).

### Why does Amdahl's Law matter so much in RTL-to-GDS?
On `ihp_aes_core` (`521.67 s` native M6 open-source baseline), **synthesis is only `0.75%`** (`3.90 s`), while **detailed routing (`253.1 s`, `48.5%`)** and **KLayout DRC + Antenna + LVS (`243.6 s`, `46.7%`)** take **`95.2%`** of wall clock. Accelerating synthesis alone gives **`1.01×`**, and accelerating RTL→GDS by `21×` while leaving external signoff untouched caps E2E speedup at **`1.92×`**. Rebuilding every serial stage in pure Rust (`33.7×` routing, `30.5×` fused DRC, `8.1×` LVS, `1.85×` 3-corner STA, parallel post-GDS signoff) breaks the ceiling to **`26.5×`** on **100% CPU**.

### Which steps in an RTL-to-GDS flow repeat in iterative loops?
Four major closure loops repeat until the layout converges:
1. **Place / CTS ↔ STA / In-Memory Resizer (`2–4×`)**: Fixes setup, hold, max-cap, max-slew, and fanout DRVs using shared zero-clone `Arc<TimingLib>` in memory (`3.04×–3.15×` faster per ECO loop).
2. **Global / Detailed Routing ↔ Antenna Repair (multi-pass)**: Rip-up & reroute resolves routing DRCs, and `close-antenna` inserts diodes or layer jumpers until `0` antenna violations remain.
3. **Post-Route RCX → STA / Power / IR-Drop ↔ Post-Route ECO**: Real extracted SPEF and VCD-annotated IR/EM feed targeted post-route fixes if any corner violates timing or voltage drop.
4. **Formal LEC (`×2`) & Parallel Signoff**: `RustSys lec` runs twice (post-synthesis AND post-route vs. golden RTL), while `RustSim` streams VCD activity back into `RustSTA power` and `RustROAD ir-drop`, and `RustDRC`/`RustLVS` emit `rustlayout.overlay.v1` markers for repair.

---

## PDKs, Verification & Silicon Readiness

### Which open-source PDKs are supported?
RustEDA supports three open foundry PDKs end-to-end:
- **IHP SG13G2** (`sg13g2_stdcell`, drawn `RustSRAM` macros, PSP103 OSDI)
- **SkyWater SKY130A** (`sky130_fd_sc_hd`, `RustSRAM` & OpenRAM macros, BSIM4 OSDI)
- **GlobalFoundries GF180MCU D** (`gf180mcu_fd_sc_mcu7t5v0` / `9t5v0`, `RustSRAM` & foundry SRAM macros, BSIM4/BSIM3 OSDI)

### How does RustEDA prove its tools are correct?
RustEDA never grades its own homework in isolation. Every engine is tested against:
- **9 live black-box external referee tools**: `KLayout 0.30.13`, `Magic 8.3.703`, `Netgen 1.5.330`, `OpenSTA 3.2.0` (`≤ 0.298 ps` across 20/20 Phase 10 corners, `≤ 0.02%` Fmax parity on multi-design), `Yosys 0.71` + `ABC 1.01` (`30/30` LEC proofs), `Verilator 5.054` (`15/15`), `iverilog 13.0`/`vvp` (`15/15` + `8,257/8,257` cycles/PDK), and `ngspice-47` (`22/22` live 3-PDK OSDI fixtures `≤ 0.089%`).
- **Planted hostile mutant suites**: `108/108` DRC mutants, `60/60` LVS mutants, `44/44` LEC mutants, `33/33` lint mutants, `20/20` exact-DBU XOR mutants, `14/14` SDF timing-check mutants, and `10/10` PDN/IR fault mutants — achieving **`0` false negatives** in Phase 10.

### Is RustEDA ready for commercial foundry tapeout signoff?
Use **`--verify native`** for rapid architecture exploration, RTL-to-GDS optimization, CI, and AI-agent iteration loops, and run **`--verify referee`** (invoking the foundry's official KLayout/Magic/Netgen signoff decks) for final MPW or foundry tapeout signoff. See [Qualification Scope & Known Limits](verification.md).

---

## AI Agents, Platforms & Licensing

### Why is RustEDA designed as "AI-agent-native"?
AI coding and hardware-design agents struggle with traditional EDA tools that take tens of minutes per run, emit unstructured megabyte log files, hide undocumented config schemas, corrupt shared directories under parallel tool calls, and silently ignore unsupported constraints. RustEDA fixes all five: **second-scale turnaround (`8.8–19.7 s` on Apple M6)**, **self-documenting schema & config generators** (`rusteda flow schema` / `steps` / `init-config`, `rustroad schema`, `rustsram schema` / `init-spec` — cutting blind agent RTL-to-GDS turns by **51.6%**), **unified global CLI flags** (`--device auto`, `--threads 0`, `--format text|json`) with **shell-safe handles** (`rev3`, `path1`, `sel1`), **optimistic `--base-rev` locking (`REVISION_CONFLICT`)** with daemonless mmap reads, and **explicit `unverified` / coded error receipts** that never hallucinate a pass.

### What operating systems, CPUs, and GPUs are supported?
Both **Linux (`x86_64` / `aarch64`)** and **macOS (`arm64` Apple Silicon)** are supported with Rust `1.100.0+`. Every modular engine binary defaults to **`--device auto`** (honoring `$RUSTEDA_DEVICE`), keeping small/medium E2E and mixed-signal flows on multi-core CPU (`0% GPU`) while engaging **Apple Silicon Metal** or **NVIDIA CUDA** on large GPU-favorable kernels, and **always falling back safely to deterministic pure-Rust CPU execution** whenever neither Metal nor CUDA is compiled or available.

### What license is RustEDA released under?
**Apache-2.0** across `RustEDA` and all 13 clean-room submodules. External reference tools, PDK rule decks, and third-party RTL benchmarks retain their respective licenses and are invoked strictly as black-box executables over standard file formats.
