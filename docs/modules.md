---
title: RustEDA Architecture & 11-Module Ecosystem
description: Complete architecture overview of RustEDA's unified CLI/Flow/Studio workspace and all 11 independently versioned pure-Rust EDA submodules.
---

# Architecture & 11-Module Ecosystem

RustEDA is a single clean-room EDA product organized around an integrated application workspace (`apps/`) and **eleven independently versioned engine and foundation submodules** (`modules/`). There is no root Cargo workspace; engines exchange versioned binary workspaces (`.rbin`), standard EDA formats (SystemVerilog-2017, Verilog, Liberty, SDC, SPEF, SDF, LEF/DEF, SPICE/CDL, VCD/SAIF, GDSII, OASIS, AIGER, `.lyrdb`, `.lyp`), and structured `rusteda.v1` JSON CLI contracts.

![Complete RustEDA ecosystem architecture map covering all 11 submodules, CLI/Flow, and Studio](assets/rusteda-ecosystem.svg)

| Component | Responsibility | Replaces / Compares With | Location |
| --- | --- | --- | --- |
| **RustEDA CLI** | Unified public entrypoint (`./rusteda`) | Wrapper CLIs | `apps/crates/apps/rusteda-cli` |
| **RustEDA Flow** | Zero-Python declarative `rusteda.design.v1` DAG executor, checkpoints, `--base-rev` locking &amp; native/referee signoff | LibreLane / OpenLane | `apps/crates/apps/rusteda-flow` |
| **RustEDA Studio** | Interactive hierarchy, timing cones, RTL cross-probing &amp; shared mmap selections | Custom GUI scripts | `apps/crates/apps/rusteda-studio` |
| **[RustSys](modules/rustsys/index.md)** | Raw SV-2017 synthesis, RTL lint (`rustsys lint`), macro timing (`--goal delay`), `--infer-sram` &amp; SAT/IC3 LEC (`rustsys lec`) | Yosys + ABC + `sv2v` + Verilator lint | `modules/RustSys` |
| **[RustSim](modules/rustsim/index.md)** | 4-state Verilog &amp; IEEE 1497 SDF gate-level simulator + `O(1)` streaming VCD → `RustSTA power` | Icarus Verilog (`iverilog` / `vvp`) | `modules/RustSim` |
| **[RustROAD](modules/rustroad/index.md)** | Auto `macro-place`, multi-VDD `pdn`, placement, CTS, in-memory `resize`, routing, antenna closure, IR/EM, metal fill &amp; GDSII/LEF | OpenROAD + Magic streamout/LEF | `modules/RustROAD` |
| **[RustSRAM](modules/rustsram/index.md)** | 3-PDK self-sufficient memory compiler (1P/2P/1R1W drawn-periphery SRAMs &amp; multi-port register files, `8192×32`) | OpenRAM / fixed foundry IP | `modules/RustSRAM` |
| **[RustSTA](modules/ruststa/index.md)** | Deterministic multi-corner STA, Exact CPPR, generated clocks, PVT×RC, SI/crosstalk, CCS, VCD/SAIF power &amp; `Arc<TimingLib>` | OpenSTA | `modules/RustSTA` |
| **[RustRCX](modules/rustrcx/index.md)** | Pure-Rust 2.5D sweepline DEF &amp; hierarchical GDS extraction, native `3d-fd`/`3d-bem`, 2D FVM &amp; TICER | OpenRCX / Magic / KPEX / FasterCap | `modules/RustRCX` |
| **[RustSpice](modules/rustspice/index.md)** | Differentiable SPICE, 3-PDK OpenVAF OSDI, KLU-class sparse LU, discrete adjoints &amp; Apple Metal Ozaki-II FP64 | ngspice (SPARSE 1.3 &amp; KLU) | `modules/RustSpice` |
| **[RustDRC](modules/rustdrc/index.md)** | Hierarchical + Hilbert halo-tiled 3-PDK GDSII/OASIS DRC, process-order antenna, density &amp; latch-up | KLayout DRC / Magic DRC | `modules/RustDRC` |
| **[RustLVS](modules/rustlvs/index.md)** | Hierarchical device-level LVS (GDS/CDL vs powered Verilog) &amp; ERC with DBU overlay markers | Netgen / KLayout LVS | `modules/RustLVS` |
| **[RustLayout](modules/rustlayout/index.md)** | Pure-Rust `wgpu` GDSII/OASIS viewer (`120–400+ FPS`), `.rlay` cache, exact-DBU XOR &amp; DRC/LVS/IR heatmap overlays | KLayout Viewer / XOR | `modules/RustLayout` |
| **[RustEDA Common](modules/rusteda-common/index.md)** | Pinned five-crate foundation: generational arenas, tri-PDK format parsers, daemonless mmap workspaces &amp; SoA/CSR compute | Shared C++/Tcl/OpenDB glue | `modules/RustEDA-Common` |

## Shared Foundation Boundary

`RustEDA-Common` is the sole owner of `rusteda-core`, `rusteda-workspace`, `rusteda-formats`, `rusteda-compute`, and `rusteda-cli-common` (including the zero-dependency Apple Metal FFI / CUDA compute backends and the 6-dimensional `--device auto` scheduler with guaranteed CPU fallback). Downstream repositories (`RustSys`, `RustSTA`, `RustROAD`, `RustRCX`, `RustDRC`, `RustLVS`, `RustLayout`, `RustSpice`, `RustSim`, `RustSRAM`, and `apps/`) pin one exact `RustEDA-Common` commit revision rather than copying shared code, enforced by `./dev shared`.

[Flow guide](flows.md) · [RustEDA Studio](workbench/index.md) · [Tool Comparisons](comparisons.md) · [Shared foundation workflow](shared-foundation.md) · [Application integration](application-integration.md)

## Latest Verification Milestones (Phases 0–10 + CLI/GPU Suite Upgrade · 2026-12-06)

- **Unified 11-Tool CLI, `--device auto` Scheduler & Suite-Wide Metal GPU Acceleration**: All 11 binaries share `--device <auto|cpu|gpu|metal|cuda>` (default `auto`, `$RUSTEDA_DEVICE`, guaranteed CPU fallback when neither Metal nor CUDA is available), `--threads 0`, `--format <text|json>`, and self-documenting schema/init helpers (`rusteda flow schema`/`steps`/`init-config`, `rustroad schema`, `rustsram schema`/`init-spec`), cutting blind AI-agent RTL-to-GDS turns by **51.6%** (`31 → 15`) with **10/10** standalone engine passes. On Apple M6, Metal GPU kernels accelerate `RustSpice` Ozaki-II FP64 to **`672.0 GFLOP/s`** (**1.81×** vs 12T CPU) and DF64 batched DC to **`1.56M corners/s`** (**2.64×** vs 12T CPU), `RustROAD` 250k-node IR-drop PCG by **4.02×** (`92.7 ms`, `1.11e-16 V` diff), `RustRCX` 3D-FD by **2.0×** & 3D-BEM by **1.42×**, and `RustLayout` multi-frame rendering (`4.68×` / `173–400+ FPS`) alongside a new Rayon CPU rasterizer (`3.2×` faster cold single-frame render).

- **Zero-Python Pure-Rust Flow &amp; 9-Referee Parity (Phase 10)**: Declarative `rusteda.design.v1` flow wired for `infer_sram`, `macro_place`, and multi-VDD `pdn` closes live IHP SG13G2 SoC at **`16/16` manufacturability PASS** (`21.91 s`, `59.02 MiB` RSS, `0` Python); 15 primary + 6 larger 3-PDK SV-2017 runs pass with **0 false negatives** across `KLayout 0.30.13`, `Magic 8.3.703`, `Netgen 1.5.330`, `OpenSTA 3.2.0` (`≤ 0.298 ps`), `Yosys 0.71` + `ABC 1.01` (`30/30`), `Verilator 5.054`, `iverilog 13.0`/`vvp`, and `ngspice-47`. [Phase 10 Campaign](benchmarks/phase10-pure-rust-campaign.md)
- **Auto Macro Placement, Multi-VDD PDN &amp; 106k–526k Scale (`RustROAD`)**: `rustroad macro-place` improves HPWL by **−2.0% to −25.5%** and Fmax by **+18.0% to +19.9%** across 2/8/16-macro designs (`0/103` DRC); `rustroad pdn` validates single- and dual-VDD grids (`5/5` live mutants); `106,161` stdcells + 16 SRAMs place in `3.24 s @ 4T` (`540.5 MiB` RSS) and `526,080` equivalent hierarchical cells in `356.4 MiB` RSS. [RustROAD](modules/rustroad/index.md)
- **Native Verification &amp; Simulation (`RustDRC`, `RustLVS`, `RustSim`, `RustSys`)**: `RustDRC` catches `108/108` 3-PDK mutants (`0` FN, `109–229×` faster antenna); `RustLVS` matches Netgen `30/30` (`4.38×` faster on 12.7k-FET SRAM, `60/60` mutants); `RustSim` matches `iverilog` `8,257/8,257` cycles across 3 PDKs at `1.58×–2.41×` speedup with `14/14` SDF mutants; `RustSys` delivers native SV-2017 (`0` `sv2v`), `rustsys lint` (`33/33`), SAT/IC3 `rustsys lec` (`24/24`, `44/44` mutants), and `--infer-sram` (`10×–1,822×` cell reduction).
- **3-PDK Self-Sufficient Memory Compiler (`RustSRAM`) &amp; OSDI SPICE (`RustSpice`)**: `RustSRAM` compiles &amp; characterizes across IHP SG13G2, SKY130A, and GF180MCU D with `0` legacy tool calls (`≤ 0.555%` Liberty error, `8192×32` `0` routing failures), while winning `94/94` 1P &amp; `58/58` 2P vs IHP prebuilt macros; `RustSpice` passes `22/22` live 3-PDK OpenVAF OSDI fixtures (`≤ 0.089%` error, `1.71×–6.05×` faster) alongside `874/874` differential accuracy and `69/69` speed wins vs `ngspice-47`.
- **Paired Three-PDK &amp; Multi-Design Head-to-Heads**: Quiet-host confirmations vs LibreLane 3.0.17 on **IHP SG13G2** (`7.95×` Ibex, `8.39×` PicoRV32, `6.62×` AES-128, `5.40×` SHA-256), **clean single-binary SKY130A** (`3.55×` Ibex, `631 MiB` RSS, `0/0` DRC, `0` DRV), and **GF180MCU D** (`1.50×`). [Three-PDK Ibex](benchmarks/ibex-three-pdk.md) · [Multi-design](benchmarks/multi-design.md)
