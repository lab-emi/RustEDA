---
title: Frequently Asked Questions (FAQ) — RustEDA Open-Source ASIC Suite
description: Answers to common questions about RustEDA's pure-Rust RTL-to-GDS, RFIC & mixed-signal flow, same-host Apple M6 benchmarks vs OpenROAD 26Q4 and KLayout/Magic/Netgen, CPU vs Metal GPU participation, supported open PDKs, verification rigor, and AI-agent design loops.
---

# Frequently Asked Questions

## General & Architecture

### What is RustEDA?
**RustEDA** is a clean-room, Apache-2.0 licensed **open-source Electronic Design Automation (EDA) and RTL-to-GDS, Analog/RF &amp; Mixed-Signal ASIC suite** written in **100% pure Rust**. It consists of **13 independently versioned submodules** (**12** engine submodules: `RustSchem`, `RustSys`, `RustSTA`, `RustROAD`, `RustRCX`, `RustEMS`, `RustDRC`, `RustLVS`, `RustSim`, `RustSRAM`, `RustSpice`, `RustLayout`, plus the shared `RustEDA-Common` foundation) and the unified **`RustEDA` CLI, zero-Python declarative flow executor (`rusteda flow`, including `rf-extract`/`rf-opt`), lock-step mixed-signal co-simulator (`rusteda-ams`), and `RustEDA Studio` workbench**.

### Does RustEDA depend on Python, Tcl, C++, or Docker at runtime?
**No.** A pure-Rust `rusteda flow run --verify native` execution spawns **`0` Python subprocesses**, **`0` `sv2v` invocations**, and **`0` background daemons**. Python is only used for optional developer helper scripts (`./dev`), benchmark runners, and building the static MkDocs documentation site, or if you explicitly opt into `--verify referee` to cross-check against external foundry tools (`KLayout`, `Magic`, `Netgen`, `OpenSTA`, `Yosys`, `SBY`, `ABC`, `Verilator`, `iverilog`, `ngspice`, `AWS Palace`, `KiCad`).

### Can I use individual RustEDA modules standalone without switching my entire flow?
**Yes.** Every submodule is an independent Cargo workspace reading and writing standard EDA file formats (`SystemVerilog-2017`, `Verilog`, `Liberty .lib`, `SDC`, `LEF/DEF`, `IEEE 1481 SPEF`, `IEEE 1497 SDF`, `SPICE/CDL`, `Touchstone .sNp`, `VCD/SAIF`, `GDSII`, `OASIS`, KLayout `.lyrdb` &amp; `.lyp`). You can drop `RustLayout` into a KLayout workflow, run `RustSTA` on OpenRCX SPEF, use `RustSRAM` to compile custom memories for OpenROAD, or invoke `RustSpice` with OpenVAF `.osdi` models standalone.

---

## Performance, Amdahl's Law & GPU Participation

### How fast is RustEDA compared to OpenROAD / LibreLane / KLayout / Magic / Netgen on the exact same hardware?
All current head-to-head benchmarks are measured **same-host on a single Apple M6 Mac** (`12` cores, `32 GiB` UMA, `macOS 27.3 arm64`, pinned LLVM `rustc 1.100.0`) via the tracked harness [`scripts/bench_m6_same_host.py`](../scripts/bench_m6_same_host.py) against the **native Apple Silicon `arm64` open-source stack** (`Verilator 5.054` + `Yosys 0.71/ABC` + official unmodified `OpenROAD 26Q4` + `OpenRCX` + `OpenSTA 3.2.0` + `KLayout 0.30.13` deep / official `sg13g2.lvs` + `Magic 8.3.703` `-rcfile sky130A.magicrc` + `Netgen 1.5.330`) using SHA-256-identical PDKs, identical SDCs (`50.0 ns` clock, `5 ns` IO delay, `set_max_fanout 16` on SKY130A), identical Liberty voltage corners, and `12` threads:

- **`ihp_picorv32_top`** (`ihp-sg13g2` / `sg13g2_stdcell`): **`15.30 s`** vs. `442.66 s` (**`28.9×` E2E**, **`26.4×`** RTL→GDS, `1.53×` less RAM, **`+15.3%`** SS 1.35V Fmax, `0/0/0` DRVs vs `1,672/18/1`, `0/0` KL DRC/Ant, KL LVS &amp; CEC PASS; `14/14` mfg, strict `flow_ok = false` from `LEC004` on uninitialized `cpuregs`).
- **`ihp_aes_core`** (`ihp-sg13g2` / `sg13g2_stdcell`): **`18.75 s`** vs. `526.56 s` (**`28.1×` E2E**, **`23.3×`** RTL→GDS, `1.07×` less RAM, **`+29.5%`** SS 1.35V Fmax, `0/0/0` DRVs vs `107/124/4`, `0` vs `170` KL antenna, `6.61×` synth, `14/14`, `flow_ok = true`).
- **`ihp_sha256_core`** (`ihp-sg13g2` / `sg13g2_stdcell`): **`8.69 s`** vs. `241.52 s` (**`27.8×` E2E**, **`21.7×`** RTL→GDS, `1.59×` less RAM, **`−7.0%` WL**, **`+60.8%`** SS 1.35V Fmax, lower power, `0/0/0` DRVs vs `14/42/1`, `0` vs `24` KL antenna, `14/14`, `flow_ok = true`).
- **`sky130_sha256_core`** (`sky130A` / `sky130_fd_sc_hd`): **`12.29 s`** vs. `259.21 s` (**`21.1×` E2E**, **`16.9×`** RTL→GDS, `1.39×` less RAM, **`+45.7%`** SS 1.60V Fmax, `0/0/0` DRVs vs `2,945/243/0`, `0/0` Magic DRC/Ant, Netgen `Circuits match uniquely.`, `14/14`, `flow_ok = true`).

See [Same-Host Apple M6 Multi-Design Report](benchmarks/multi-design.md) for the complete stage table and honest area/wirelength trade-offs.

### How much does GPU acceleration contribute to these speedups?
- **End-to-End RTL-to-GDS Pipeline (`21.1×–28.9×` above): `0% GPU` (`100% pure-Rust CPU`, empirically audited).** Every per-step receipt across all four designs records `gpu_used = false` and `synth_map_backend = "cpu"`, and both `--device auto` and `--device cpu` produce **bit-identical GDSII and SPEF SHA-256 hashes** (`auto` vs `cpu`: `8.69/8.81 s`, `15.30/15.24 s`, `18.75/18.83 s`, `12.29/12.26 s`).
- **Standalone / Large-Scale Apple M6 Metal GPU Kernels:** Metal GPU is used in explicitly labeled large-scale or interactive kernels:
  - `RustSpice`: genuine `--device auto` (zero overrides) engages Metal on Ozaki-II FP64 DGEMM (`583.7 GFLOP/s` @ $n=4096$, `1.62×` vs 12T / `9.13×` vs 1T) and DF64 Batched DC (`1.35M–1.39M corners/s`, `2.29×–2.33×` vs 12T on 16k–131k diode supply; `1.60×` on 16k diode MC; 100-stage CMOS chains stay on CPU) — while standalone SPICE `69/69` wins &amp; `22/22` OSDI are `0% GPU`.
  - `RustROAD`: automatic Metal CSR-PCG at `≥ 250k`-node PDNs (`3.30×` vs 12T CPU, `1.11e-16 V` diff) and native `wgpu` GUI (`706.2 FPS` @ 100k / `553.8 FPS` @ 526k synthetic) — while all PnR stages &amp; `< 250k`-node IR-drop are `0% GPU`.
  - `RustRCX`: large `3d-fd` &amp; `3d-bem` field solvers — while all 2.5D DEF/GDS extraction is `0% GPU`.
  - `RustEMS` (v0.2): live batched simdgroup complex LU + `f64` refinement (`batch = 8`, `N = 1,536–2,560`, `123.7–411.1 ms`, `2.52×–3.28×` vs `8T` CPU, `3.40e-14` parity) — while multi-frequency IC/PCB sweeps, 16-port `pFFT`, and LNA/BPF RSI loops are `0% GPU`.
  - `RustSchem`: `wgpu` interactive/multi-frame canvas (`1.30 ms` P50 / `767 FPS` at 25k devices, Retina `3024×1964`) — while CLI startup (`3.87–4.21 ms`), SVG/PDF/4K PNG export, Razavi auto-layout, 10M-pt mipmap plotting (`5,779 FPS`), and co-simulation are `0% GPU`.
  - `RustLayout`: `wgpu` interactive/multi-frame rendering (`272–289 FPS` on `1–2 GiB`, `111.1 FPS` GPU XOR) — while headless CPU 4K `render`, parsing, `.rlay` reopen, `.rlayout` editing/PCells/SDL, and exact-DBU XOR are `0% GPU`.
  - `RustSTA` (722k-node resident kernel `8.1 ms` DF64 / `5.6 ms` F32 vs `9.2 ms` 12T CPU; one-shot totals `48.3/43.3 ms` vs `39.6 ms` CPU), `RustLVS` (large flat 1-WL), `RustSys` (opt-in Metal cut-map), and `RustDRC` (exact-`u64` density).
  - `RustSim` &amp; `RustSRAM`: `0% GPU` (100% CPU).

### Why does Amdahl's Law matter so much in RTL-to-GDS?
On `ihp_aes_core` (`526.56 s` native M6 open-source baseline), **synthesis is only `0.76%`** (`3.99 s`), while **detailed routing (`263.2 s`, `50.0%`)** and **KLayout DRC + Antenna + full LVS (`240.2 s`, `45.6%`)** take **`95.6%`** of wall clock. Accelerating synthesis alone gives **`1.01×`**, and accelerating RTL→GDS by `23.3×` while leaving external signoff untouched caps E2E speedup at **`1.98×`**. Rebuilding every serial stage in pure Rust (`36.3×` routing, `31.7×` fused DRC, `7.8×` LVS, `2.08×` 3-corner STA, parallel post-GDS signoff) breaks the ceiling to **`28.1×`** on **100% CPU**.

### Which steps in an RTL-to-GDS flow repeat in iterative loops?
Four major closure loops repeat until the layout converges:
1. **Place / CTS ↔ STA / In-Memory Resizer (`2–4×`)**: Fixes setup, hold, max-cap, max-slew, and fanout DRVs using shared zero-clone `Arc<TimingLib>` in memory (`3.04×–3.15×` faster per ECO loop).
2. **Global / Detailed Routing ↔ Antenna Repair (multi-pass)**: Rip-up &amp; reroute resolves routing DRCs, and `close-antenna` inserts diodes or layer jumpers until `0` antenna violations remain.
3. **Post-Route RCX → STA / Power / IR-Drop ↔ Post-Route ECO**: Real extracted SPEF and VCD-annotated IR/EM feed targeted post-route fixes if any corner violates timing or voltage drop.
4. **Formal LEC (`×2`) &amp; Parallel Signoff**: `RustSys lec` runs twice (post-synthesis AND post-route vs. golden RTL), while `RustSim` streams VCD activity back into `RustSTA power` and `RustROAD ir-drop`, and `RustDRC`/`RustLVS` emit `rustlayout.overlay.v1` markers for repair.

---

## PDKs, Verification & Silicon Readiness

### Which open-source PDKs are supported?
RustEDA supports three open foundry PDKs end-to-end:
- **IHP SG13G2** (`sg13g2_stdcell`, drawn `RustSRAM` macros, RF PCells, PSP103/VBIC OSDI)
- **SkyWater SKY130A** (`sky130_fd_sc_hd`, `RustSRAM` &amp; OpenRAM macros, BSIM4 OSDI)
- **GlobalFoundries GF180MCU D** (`gf180mcu_fd_sc_mcu7t5v0` / `9t5v0`, `RustSRAM` &amp; foundry SRAM macros, BSIM4/BSIM3 OSDI)

### How does RustEDA prove its tools are correct?
RustEDA never grades its own homework in isolation. Every engine is tested against:
- **11 live black-box external referee tools** (`9` digital/SPICE Phase 10 referees plus `AWS Palace` and `KiCad` for RF/PCB): `KLayout 0.30.13`, `Magic 8.3.703`, `Netgen 1.5.330`, `OpenSTA 3.2.0` (`≤ 0.298 ps` across 20/20 Phase 10 TT/SS corners), `Yosys 0.71` + `SBY v0.71` + `ABC 1.01`, `Verilator 5.054`, `iverilog 13.0`/`vvp` (`8,257/8,257` records/PDK), `ngspice-47` (`22/22` live 3-PDK OSDI fixtures `≤ 0.089%`), `AWS Palace v0.20.0`, and `KiCad 10.0.8`.
- **Planted hostile mutant suites**: `108/108` DRC mutants, `60/60` SPICE LVS mutants, `44/44` LEC mutants, `33/33` lint mutants, `20/20` exact-DBU XOR mutants, `14/14` SDF gate suite (`6` functional + `8` timing-check mutants), and `10/10` PDN/IR fault mutants — achieving **`0` false negatives** in Phase 10.

### Is RustEDA ready for commercial foundry tapeout signoff?
Use **`--verify native`** for rapid architecture exploration, RTL-to-GDS optimization, CI, and AI-agent iteration loops, and run **`--verify referee`** (invoking the foundry's official KLayout/Magic/Netgen signoff decks) for final MPW or foundry tapeout signoff. See [Qualification Scope &amp; Known Limits](verification.md).

---

## AI Agents, Platforms & Licensing

### Why is RustEDA designed as "AI-agent-native"?
AI coding and hardware-design agents struggle with traditional EDA tools that take tens of minutes per run, emit unstructured megabyte log files, hide undocumented config schemas, corrupt shared directories under parallel tool calls, and silently ignore unsupported constraints. RustEDA fixes all five: **second-scale turnaround (`8.7–18.8 s` on Apple M6)**, **self-documenting schema &amp; config generators** (`rusteda flow schema` / `steps` / `init-config`, `rustroad schema`, `rustsram schema` / `init-spec` — cutting blind agent RTL-to-GDS turns by **51.6%**), **unified global CLI flags** (`--device auto`, `--threads 0`, `--format text|json`) with **shell-safe handles** (`rev3`, `path1`, `sel1`), **optimistic `--base-rev` locking (`REVISION_CONFLICT`)** with daemonless mmap reads, and **explicit `unverified` / coded error receipts** that never hallucinate a pass.

### What operating systems, CPUs, and GPUs are supported?
Both **Linux (`x86_64` / `aarch64`)** and **macOS (`arm64` Apple Silicon)** are supported with Rust `1.100.0+`. Every modular engine binary defaults to **`--device auto`** (honoring `$RUSTEDA_DEVICE`) with lazy GPU probing (zero startup penalty on CPU/small jobs), keeping small/medium E2E and mixed-signal flows on multi-core CPU (`0% GPU`) while engaging **Apple Silicon Metal** or **NVIDIA CUDA** on large GPU-favorable kernels, and **always falling back safely to deterministic pure-Rust CPU execution** whenever neither Metal nor CUDA is compiled or available.

### What license is RustEDA released under?
**Apache-2.0** across `RustEDA` and all 13 clean-room submodules. External reference tools, PDK rule decks, and third-party RTL benchmarks retain their respective licenses and are invoked strictly as black-box executables over standard file formats.
