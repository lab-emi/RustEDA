# Scope, Verification & Known Limits

All benchmark and verification receipts published in this repository are measured on a **single quiet Apple M6 Mac** (`12` logical cores, `32 GiB` UMA, `macOS 27.2.1 arm64`, pinned LLVM `rustc 1.100.0`). Every receipt binds exact SHA-256 identities and explicitly separates **CPU-only (`0% GPU`)** execution from **Apple M6 Metal GPU** acceleration.

## 1. Independent Black-Box External Referee Matrix

RustEDA never grades its own homework in isolation. Every engine is audited against independent black-box open-source EDA tools installed on the exact same Apple M6 host:

| Verification Domain | RustEDA Engine | External Referee(s) on Same Apple M6 Host | Verified Parity & Coverage |
| --- | --- | --- | --- |
| **Full RTL-to-GDS Closure** | `rusteda flow run --verify native` | Native `arm64` `OpenROAD 26Q4` + `Yosys 0.71` + `OpenSTA 3.2.0` + `KLayout 0.30.13` + `Magic 8.3.703` + `Netgen 1.5.330` | `4/4` multi-design chips **`14/14` PASS** (`21.8×–29.1×` E2E, `0% GPU`), `0` ext. DRC/Ant, LVS & CEC PASS |
| **3-PDK Pure-Rust Flow** | `rusteda flow` + `--infer-sram` + `macro_place` + `pdn` | All `9` local external referees (`KLayout`, `Magic`, `Netgen`, `OpenSTA`, `Yosys`, `ABC`, `Verilator`, `iverilog`, `ngspice-47`) | `16/16` integrated SoC PASS, `15+6` 3-PDK SV-2017 runs, **`0` false negatives** |
| **Physical DRC & Antenna** | `RustDRC` | `KLayout 0.30.13` (`ihp-sg13g2.drc`, `antenna.drc`), `Magic 8.3.703` (`drc(full)`, `antennacheck`) | **`108/108`** 3-PDK geometric mutants caught, **`0` false negatives** |
| **Device-Level LVS & ERC** | `RustLVS` + `RustRCX` | `Netgen 1.5.330`, `KLayout 0.30.13` LVS, `Magic 8.3.703` extraction | **`30/30`** Netgen parity, **`60/60`** hostile mutants caught, `87.8k–190.0k` full-chip devices matched |
| **Static Timing & Power** | `RustSTA` | `OpenSTA 3.2.0` | **`≤ 0.2978 ps`** across `20/20` Phase 10 3-PDK corners; **`≤ 0.02%` Fmax** on multi-design; CPPR/SI/CCS/power PASS |
| **Synthesis, Lint & LEC** | `RustSys` | `Yosys 0.71`, `ABC 1.01`, `Verilator 5.054` | `12/12` SV-2017 (`0` `sv2v`), `33/33` lint mutants, `24/24` LEC proofs + `44/44` mutants |
| **Gate & SDF Simulation** | `RustSim` | `Icarus Verilog 13.0` (`iverilog` / `vvp`) | `8,257/8,257` cycles × 3 PDKs, `14/14` SDF timing-check mutants |
| **Transistor SPICE & OSDI** | `RustSpice` | `ngspice-47` (SPARSE 1.3 & KLU) + OpenVAF OSDI v0.3/v0.4 | `874/874` differential PASS (`0` FAIL), `22/22` live 3-PDK OSDI fixtures (`≤ 0.089%` error) |
| **Layout Geometry & XOR** | `RustLayout` | `KLayout 0.30.13` XOR & rendering | `20/20` exact-DBU XOR mutants (`DBU²` parity), `800+` fuzz cases (`0` panics) |

## 2. Honest Scope & Known Limits

- **Foundry tapeout signoff boundary:** Embedded `RustDRC` / `RustLVS` rule decks target fast, zero-FN in-flow verification (`--verify native`). Official MPW or commercial foundry tapeout signoff still requires running the foundry's official rule decks (`--verify referee` invoking KLayout / Magic / Netgen).
- **Same-library area & wirelength trade-offs:** In our same-host Apple M6 head-to-head on identical `sg13g2_stdcell` and `sky130_fd_sc_hd` libraries ([Same-Host Multi-Design Report](benchmarks/multi-design.md)), RustEDA wins decisively on speed (`21.8×–29.1×`), peak RSS (`1.14×–1.56×`), Fmax (`+8.8%` to `+39.0%`), DRV closure (`0/0/0` vs `1,807` / `3,040` DRVs in OpenROAD), and external antenna closure (`0` vs `42–172`), while native OpenROAD+Yosys currently achieves `4.1%–13.9%` smaller non-filler cell area and shorter wirelength on 3 of 4 designs (`ihp_picorv32_top`, `ihp_aes_core`, `sky130_sha256_core`; RustEDA achieves `−3.8%` shorter wirelength on `ihp_sha256_core`).
- **GPU participation boundary:** All end-to-end RTL-to-GDS runs (`8.83–19.72 s` multi-design and Phase 10) execute **`0% GPU (100% pure-Rust CPU)`**. Apple M6 Metal GPU acceleration applies strictly to explicitly labeled large-scale or interactive kernels (`RustSpice` Ozaki-II FP64 & DF64 batched DC, `RustROAD` `≥ 250k`-node IR-drop PCG, `RustRCX` `3d-fd`/`3d-bem`, `RustLayout` interactive `wgpu`, plus opt-in/large-graph `RustSTA`/`RustLVS`/`RustSys`/`RustDRC` kernels).
- **Conservative native over-flagging (`0` false negatives):** `RustDRC` conservatively flags a small set of stock-foundry standard-cell internal patterns on IHP DFFs (`M1.e`) and GF180 contacts (`CO.6a`/`V1.3b`) where KLayout/Magic report `0`, and `RustLVS` strictly flags external CTS-suffixed clock labels (`clk` vs `clk__NNN`).
- **`picorv32` uninitialized `cpuregs` (`LEC004`):** Strict native `rustsys lec` honestly reports `LEC004` (`2,143/2,143` state bits matched, `0` counterexamples) on `picorv32`'s uninitialized register file; `--assume-full-case --uninitialized-dont-care` proves equivalence and live `Yosys 0.71` post-PnR CEC (`mapped.v == routed.v`) passes.
- **Large-SoC detailed routing & OpenROAD PSM parity:** `106k–526k` cell scale is verified through `macro-place`, `pdn`, `import-pdk`, `place`, and `export-lef` (`≤ 540.5 MiB` RSS); full 100k+ detailed routing and cell-by-cell OpenROAD PSM vs. `rustroad ir-drop` parity remain open engineering tracks (analytical and `RustSpice` IR-drop oracles pass).
- **Cross-PDK `--infer-sram` flow:** Standalone 3-PDK `RustSRAM` is certified on IHP SG13G2, SKY130A, and GF180MCU D (`0` legacy tool calls); full `rusteda flow --infer-sram` closure is certified on IHP SG13G2 (`15/15–16/16 PASS`), with SKY130A and GF180MCU D flow-profile wiring ongoing.
- **Block-level physical closeout & MPW policy:** See [Qualification closeout](../modules/RustROAD/docs/closeout-2026-10-25.md) and [minimum-pulse-width policy](../modules/RustROAD/docs/mpw-deviations.md). A source build or unit-test pass is never substituted for an equivalence or signoff receipt.

Public benchmark and oracle records retain their original identities and scope; publication is not a legal or foundry certification.

[Apple M6 Benchmarks](benchmarks.md) · [Same-Host Multi-Design Receipt](benchmarks/apple-m6-same-host-20261207.json) · [Phase 10 Campaign Receipt](benchmarks/phase10-pure-rust-campaign.json)
