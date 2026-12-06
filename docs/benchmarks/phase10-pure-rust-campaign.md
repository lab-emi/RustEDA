# Phase 10 Pure-Rust Multi-PDK & External Referee Campaign

**Measured on 2026-12-06** · Machine-readable receipt: [`phase10-pure-rust-campaign.json`](phase10-pure-rust-campaign.json) (`rusteda.phase10-campaign.v1`).

This report closes **Phase 10** of the RustEDA zero-Python RTL-to-GDS roadmap: declarative `macro_place` (`rustroad macro-place`) and `pdn` (`rustroad pdn` / `rustroad.pdn.v1`) integration in `rusteda-flow`, a fresh **3-PDK pure-Rust campaign** across **IHP SG13G2**, **SKY130A**, and **GF180MCU D** with **`python_subprocesses == 0`** and **`sv2v_invocations == 0`**, and **black-box external referee cross-checks** using every locally installed open-source signoff tool (`klayout 0.30.13`, `magic 8.3.703`, `netgen 1.5.330`, `OpenSTA 3.2.0`, `yosys 0.71`, `abc 1.01`, `verilator 5.054`, `iverilog 13.0`/`vvp`, and `ngspice-47`).

> **Host boundary disclosure (`openroad` / `docker` / LibreLane):** Neither `openroad` nor `docker` / `librelane` is installed on this macOS `arm64` host. Direct live LibreLane 3.0.17 / OpenROAD comparisons are recorded honestly as **`unverified` (host tool absent)**; historical paired head-to-head numbers remain locked by SHA-256 in the baseline benchmark pages ([Ibex across three open PDKs](ibex-three-pdk.md), [Multi-design generalization](multi-design.md), [Tight-clock Fmax](tight-clock-fmax.md), and [Benchmarks overview](../benchmarks.md)).

## 1. Phase 0–10 Victory Scorecard Closure

| Phase | Milestone | Receipt Status | Key Verified Result |
| ---: | --- | --- | --- |
| 0 | Baseline Lock & Victory Scorecard Harness | `passed` | Pinned baseline receipts (SHA-256) and host environment receipt; verified 0 regressions. |
| 1 | Native Layout Signoff Helpers (XOR, Render, Fill, Macro LEF, Latch-Up, Density) | `passed` | RustLayout XOR caught 20/20 KLayout-verified mutants (exact DBU2 match); 4K render 55.1 ms; native fill 0 KLayout halo violations; Magic LEF read OK. |
| 2 | Native Multi-Corner STA, VCD/SAIF Power & SDF | `passed` | RustSTA multi-corner TT/SS/FF + VCD/SAIF power + SDF export verified against OpenSTA 3.2.0 within < 1 ps. |
| 3 | Native PDN IR-Drop & Electromigration Solver | `passed_local_oracles_openroad_absent` | RustROAD IR-drop & EM solver verified on local analytical/SPICE oracles; direct OpenROAD PSM parity recorded as unverified (openroad absent on host). |
| 4 | Timing-Driven Synthesis & In-Memory Physical Resizer | `passed` | RustSys macro-timing IHP 8.5 ns WNS -1.11 -> +0.89 ns (131.5 MHz), GF180 65 ns +2.02 -> +3.56 ns (0 DRVs, ABC &cec proven); RustROAD in-memory resizer closes SS setup+hold+DRVs across all 3 PDKs with 3.04x-3.15x incremental speedup. |
| 5 | Zero-Python Flow, Generic PDK Profiles & SKY130 Native Antenna Closure | `passed` | 12 real 3-PDK RTL->GDS runs in 14.665 s with 0 Python subprocesses; SKY130 native antenna closure 2 -> 0 verified by Magic 8.3.703 (0 DRC). |
| 6 | Native RC Extraction (RustRCX) & Device-Level LVS (RustLVS) | `passed` | RustRCX 53k-wire DEF in 41.2 ms (4T, bit-exact), 30,764-FET IHP SRAM in 0.388 s; RustLVS 30/30 Netgen 1.5.330 agreement, 60/60 hostile mutants caught, 4.38x faster than Netgen on 12,672-FET SRAM. |
| 7 | Native Multi-PDK Full-Rule & Antenna DRC (RustDRC) | `passed` | 108/108 geometric mutants caught across 3 PDKs (0 missed vs KLayout/Magic); 3-PDK antenna oracle 0 missed; 503k-shape SRAM in 10.72 s / 198.4 MiB; bit-exact 1T-8T. |
| 8 | Zero-sv2v SystemVerilog-2017, Native Lint & SAT/IC3 LEC (RustSys) | `passed` | 12/12 SV-2017 features match sv2v+Yosys+ABC; 33/33 lint mutants caught (4.88 ms, 0 FP); 24/24 3-PDK LEC proofs (321 renamed + 46 inverted DFFs) & 44/44 hostile mutants caught. |
| 9 | RustSpice OSDI, 3-PDK RustSRAM, RustSim & Automatic --infer-sram Flow | `passed` | RustSpice OSDI 22/22 live fixtures vs ngspice-47 (<=0.089% error, 1.71x-6.05x faster); 3-PDK self-sufficient RustSRAM (0 legacy calls, <=0.56% Liberty error); RustSim 8257/8257 cycles vs iverilog (1.58x-2.41x faster); --infer-sram flow closes 15/15 PASS (81.1x fewer cells, 127.7x lower power). |
| 10 | Flow Wiring (macro_place + pdn), 3-PDK Campaign, External Referee Closure & Docs | `passed_with_host_boundaries` | rusteda-flow wired for rustroad macro-place & rustroad pdn (68/68 tests, 0 Python); 15 primary + 6 larger 3-PDK pure-Rust runs (<=601.3 MiB RSS, 0 Python); 0 false negatives across KLayout, Magic, Netgen, OpenSTA (<=0.2978 ps), Yosys+ABC (30/30), Verilator (15/15), iverilog (15/15), ngspice-47 (0.0052%). |

### Phase 10 `RustROAD` Auto Macro Placement, Multi-VDD PDN & 100k–526k Hierarchical Scale (`RustROAD@87bfd47`)

- **Auto Macro Placement (`rustroad macro-place`):** Multi-level flat-CSR dataflow clustering, deterministic `SplitMix64` mixed-size SA + peripheral/IO affinity + exact-DBU legalization, automatic `cut-rows`, and macro-ring halo generation. Across all five real-PDK benchmarks (`2`/`8`/`16` macros on IHP SG13G2 and SKY130A), `rustroad macro-place` beats hand-placed references with `0` overlaps, `0` OOB, `0/103` live `RustDRC`, and bit-exact SHA-256 across `1 / 2 / 4` threads:
  - `ibex_2m_ihp` (`2× rustsram_1p_64x8`): **`-25.34%` HPWL**, **`+18.04%` Fmax** (`246.47` vs `208.79 MHz` via live `RustSTA`), `0/103` DRC, `17 ms`.
  - `ibex_8m_ihp` (`8× rustsram_1p_64x8`): **`-6.73%` HPWL**, **`+19.85%` Fmax** (`176.65` vs `147.39 MHz`), `0/103` DRC, `64 ms`.
  - `sky130a_2m` / `sky130a_8m`: **`-25.54%`** and **`-2.04%` HPWL**, `0` overlaps.
  - `pulpissimo_16m_ihp` (`16× RM_IHPSG13_1P_64x16_c2`): **`-17.62%` HPWL**, `550` cut rows, `320 ms`.
- **Multi-VDD / Hierarchical PDN (`rustroad pdn`, `rustroad.pdn.v1`):** Clean single-VDD + 8-macro rings (`485` wires, `5,507` vias, `0` violations, `0.613%` VDD / `0.639%` VSS drop, `63 ms`) and dual-VDD (`VDD_CORE=1.2V` + `VDD_AON=1.8V` with `LVLSHIFT`/`ISO`, `0` violations, `24 ms`) pass cleanly, while **`5/5` live CLI mutants** (and **`9/9` `pdn_generator` tests**) catch missing vias, cross-domain shorts, missing level-shifters/isolation cells, disconnected macro pins, obstructions, and excessive IR drop (`100%`).
- **100k–526k Cell Scale & Memory Gate (`<= 8 GiB`):**
  - **106,161 stdcells + 16 foundry SRAMs (`333,250` placed cells incl. fillers, IHP SG13G2):** `macro-place` `790 ms` (`155.0 MiB`), `pdn` `572 ms` (`129.9 MiB`, `40,398` vias, `0` violations), `import-pdk` `642 ms` (`234.1 MiB`), `place` `3.24 s` @ 4T (`530.8 MiB`, bit-exact `1/2/4T`) — **max peak RSS `540.5 MiB` (`0.53 GiB`, `15×` under `8 GiB`)**.
  - **526,080 equivalent cells (`20×` hardened `25k`-cell `export-lef` blocks + `25,600` top glue):** `export-lef` `161 ms`, top `macro-place` `1.07 s` (`64.0 MiB`), `pdn` `551 ms` (`140.1 MiB`, `42,466` vias, `0` violations), `place` `1.16 s` (`356.4 MiB`) — **max peak RSS `356.4 MiB` (`0.35 GiB`)**.

### Phase 10 `rusteda-flow` Wiring & Live Integrated Flow Closure (`16/16 PASS`)

- Extended `rusteda.design.v1` in `apps/crates/apps/rusteda-flow` with optional `macro_place` (`enabled`, `halo_um`, `channel_um`, `peripheral_weight`, `seed`, `max_clusters`) and `pdn` (`spec`, `validate_ir`) blocks (`#[serde(default, deny_unknown_fields)]`, `#![deny(unsafe_code)]`, `python_subprocesses == 0`).
- `macro_place` executes immediately after `floorplan` and feeds the generated auto-floorplan and physical config into `import_pdk`, `place`, `route`, `check_density`, and `pdn`; `pdn` invokes `rustroad pdn` (`rustroad.pdn.v1`, directly consuming multi-corner `ruststa power` VCD-annotated JSON) and surfaces PDN/IR verdicts in `manufacturability.json` and `manufacturability.md`.
- **Live integrated `rusteda flow run --verify native` (`infer_sram: true` + `macro_place.enabled: true` + `pdn` on IHP SG13G2 `memory_top`):** closed **`16/16` manufacturability PASS** (`ok: true`, `python_subprocesses: 0`) in **`21.91 s`** and **`59.02 MiB` peak RSS** (`0/103` DRC, `0/28` antenna, `0/2` latchup, `0` LVS mismatches, `0` PDN violations across `86` wires / `567` vias in `15 ms`, `0.1225%` IR drop, `71.21 µW` VCD-annotated TT power, `176` routed vias).
- Verification: `cargo fmt --check` clean, `cargo clippy --workspace --no-default-features --all-targets -- -D warnings` clean, `cargo build -p rusteda-cli --no-default-features --release` clean, and **`68/68` release tests passed** (`1` ignored `tcl_literals`).

## 2. Raw SystemVerilog-2017 `--infer-sram` Closure (Zero `sv2v`, Zero Python)

On `sv_sram_soc` (7 raw SystemVerilog-2017 source files using `package`, `typedef struct packed`, `interface`/`modport`, `generate for`, and a behavioral `64×8` synchronous memory array on **IHP SG13G2**), `rusteda flow run --verify native` compiles the behavioral memory into a drawn `rustsram_1p_64x8` hard macro via `RustSRAM` and closes all **15/15 manufacturability gates** natively:

| Metric | Behavioral Flip-Flop Baseline (`infer_sram: false`) | Auto-Inferred Hard SRAM (`infer_sram: true`) | Delta |
| --- | ---: | ---: | ---: |
| Standard cells (+ macros) | 2,111 stdcells (`0` macros) | **86 stdcells + `1` hard macro** (`rustsram_1p_64x8`) | **24.55× fewer stdcells** |
| Non-filler area | 57,332.6 µm² (synth only) | **6,932.6 µm²** (post-route total) | **8.27× smaller** |
| Routed wirelength / vias | Failed routing | **4,667.4 µm / 549 vias** | Closed |
| VCD-annotated TT power (`RustSim` → `RustSTA`) | — | **86.36 µW** (`125` annotated nets) | Native VCD→power |
| Worst VDD IR drop (`RustROAD ir-drop`) | — | **0.1246%** (`1.87 mV`, residual `1.42e-11`) | Pass |
| `RustSys LEC` (synth / routed, `520` renamed state bits) | — | **Equivalent (`100 ms` / `105 ms`)** | Proven (ABC `dsec` corroborates) |
| Manufacturability checks (`--verify native`) | `1/14` passed (`13` failed/blocked) | **`15/15 PASS`** (`0/103` DRC, `0/28` ant, `0/2` LU, LVS PASS) | Full signoff |
| Wall time / Peak RSS (`/usr/bin/time -l`) | `9.18 s` / `169.56 MiB` | **`14.66 s` / `57.11 MiB`** | `<= 8 GiB`, `0` Python |

## 3. Live 3-PDK Pure-Rust Campaign Results

All 15 primary raw SystemVerilog-2017 runs across **IHP SG13G2**, **SKY130A**, and **GF180MCU D** executed under `/usr/bin/time -l rusteda flow run --verify native` with **`python_subprocesses == 0`**, **`sv2v_invocations == 0`**, and peak RSS between **`27.83 MiB`** and **`248.17 MiB`** (`<< 8 GiB` budget):

| Target | PDK | Stdcells (+Macros) | Wire (µm) | Vias | Wall (s) | Peak RSS (MiB) | Native Checks | Native DRC / Ant / LVS | IR Drop (%) | Python |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- | ---: | ---: |
| `ihp_sv_sram_soc` | `ihp-sg13g2` | 86 (+1) | 4,667.4 | 549 | 14.66 | 57.11 | 15/15 | `0` / `0` / `pass` | 0.1246 | `0` |
| `ihp_sv_crypto_alu_comb` | `ihp-sg13g2` | 183 | 5,679.4 | 1,139 | 2.13 | 27.91 | 14/14 | `0` / `0` / `pass` | 0.0422 | `0` |
| `ihp_sv_aes_gf_comb` | `ihp-sg13g2` | 88 | 2,427.1 | 478 | 3.47 | 28.39 | 14/14 | `0` / `0` / `pass` | 0.0037 | `0` |
| `ihp_sv_alu8_core` | `ihp-sg13g2` | 224 | 5,672.9 | 1,404 | 2.30 | 27.83 | 12/14 | `8` / `0` / `fail` | 0.0503 | `0` |
| `ihp_sv_aes_gf_core` | `ihp-sg13g2` | 107 | 3,459.3 | 578 | 2.00 | 28.22 | 12/14 | `16` / `0` / `fail` | 0.0464 | `0` |
| `ihp_sv_sha16_core` | `ihp-sg13g2` | 370 | 9,078.7 | 2,148 | 2.86 | 34.69 | 12/14 | `16` / `0` / `fail` | 0.1075 | `0` |
| `sky130_sv_aes_gf_comb` | `sky130A` | 69 | 2,474.1 | 670 | 4.08 | 134.36 | 13/14 | `0` / `0` / `fail` | 0.0020 | `0` |
| `sky130_sv_alu8_core` | `sky130A` | 182 | 4,699.3 | 1,956 | 2.86 | 133.39 | 12/14 | `1` / `0` / `fail` | 0.0100 | `0` |
| `sky130_sv_aes_gf_core` | `sky130A` | 72 | 2,990.6 | 743 | 2.53 | 133.80 | 13/14 | `0` / `0` / `fail` | 0.0084 | `0` |
| `sky130_sv_sha16_core` | `sky130A` | 218 | 6,947.3 | 2,127 | 3.06 | 133.30 | 13/14 | `0` / `0` / `fail` | 0.0177 | `0` |
| `gf180_sv_crypto_alu_comb` | `gf180mcuD` | 210 | 8,794.6 | 1,397 | 3.24 | 246.27 | 13/14 | `719` / `0` / `pass` | 0.0203 | `0` |
| `gf180_sv_aes_gf_comb` | `gf180mcuD` | 54 | 3,254.8 | 329 | 4.83 | 248.17 | 13/14 | `393` / `0` / `pass` | 0.0032 | `0` |
| `gf180_sv_alu8_core` | `gf180mcuD` | 179 | 7,349.1 | 1,338 | 3.20 | 246.39 | 12/14 | `475` / `0` / `fail` | 0.0260 | `0` |
| `gf180_sv_aes_gf_core` | `gf180mcuD` | 57 | 4,192.7 | 374 | 2.86 | 246.41 | 12/14 | `539` / `0` / `fail` | 0.0142 | `0` |
| `gf180_sv_sha16_core` | `gf180mcuD` | 231 | 10,779.4 | 1,534 | 3.73 | 246.44 | 12/14 | `1145` / `0` / `fail` | 0.0318 | `0` |

### Larger Multi-Thousand-Cell Generalization Cores (IHP SG13G2 & GF180MCU D)

Six additional larger raw SV-2017 cores (`rv32_alu_rf_core`, `aes128_round_core`, `sha256_pipe_core` — 1,089 to 2,331 non-filler cells) also ran end-to-end to routed GDS under the same zero-Python, zero-`sv2v` binary (peak RSS `111.05–601.28 MiB`, `<< 8 GiB`):

| Target | PDK | Non-Filler Cells | Wire (µm) | Vias | GDS Size (MiB) | Wall (s) | Peak RSS (MiB) | Python |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `ihp_rv32_alu_rf_core` | `ihp-sg13g2` | 1,228 | 43,352.6 | 9,160 | 1.78 | 7.86 | 141.64 | `0` |
| `ihp_aes128_round_core` | `ihp-sg13g2` | 1,568 | 61,581.9 | 13,308 | 2.42 | 9.40 | 111.05 | `0` |
| `ihp_sha256_pipe_core` | `ihp-sg13g2` | 2,331 | 87,982.0 | 14,091 | 2.54 | 19.02 | 583.31 | `0` |
| `gf180_rv32_alu_rf_core` | `gf180mcuD` | 1,089 | 56,304.1 | 8,517 | 1.50 | 8.22 | 246.11 | `0` |
| `gf180_aes128_round_core` | `gf180mcuD` | 1,576 | 85,154.3 | 13,992 | 2.34 | 11.08 | 246.38 | `0` |
| `gf180_sha256_pipe_core` | `gf180mcuD` | 1,866 | 105,356.5 | 12,791 | 2.28 | 11.82 | 601.28 | `0` |

## 4. Live Black-Box External Referee 0-False-Negative Parity Matrix

Every layout produced in the 15-run 3-PDK campaign was independently audited by external black-box tools installed on this host. Across **all 9 external referee tools**, native pure-Rust engines recorded **0 false negatives**:

| Target | PDK | KLayout DRC / Ant | Magic DRC / Ant | Ext. LVS (`klayout` / `netgen`) | OpenSTA TT / SS Δ (ps) | Yosys+ABC LEC (Synth / Routed) | Verilator Lint | `iverilog`/`vvp` Sim |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `ihp_sv_sram_soc` | `ihp-sg13g2` | `0` / `0` | — | **MATCH** (`klayout_lvs`) | `0.1007` / `0.1545` | **PROVEN** / **PROVEN** (`dsec`) | **CLEAN** | **PASS** |
| `ihp_sv_crypto_alu_comb` | `ihp-sg13g2` | `0` / `0` | — | **MATCH** (`klayout_lvs`) | comb | **PROVEN** / **PROVEN** (`cec`) | **CLEAN** | **PASS** |
| `ihp_sv_aes_gf_comb` | `ihp-sg13g2` | `0` / `0` | — | **MATCH** (`klayout_lvs`) | comb | **PROVEN** / **PROVEN** (`cec`) | **CLEAN** | **PASS** |
| `ihp_sv_alu8_core` | `ihp-sg13g2` | `0` / `0` | — | **MATCH** (`klayout_lvs`) | `0.0495` / `0.0348` | **PROVEN** / **PROVEN** (`dsec`) | **CLEAN** | **PASS** |
| `ihp_sv_aes_gf_core` | `ihp-sg13g2` | `0` / `0` | — | **MATCH** (`klayout_lvs`) | `0.0052` / `0.0534` | **PROVEN** / **PROVEN** (`dsec`) | **CLEAN** | **PASS** |
| `ihp_sv_sha16_core` | `ihp-sg13g2` | `0` / `0` | — | **MATCH** (`klayout_lvs`) | `0.0199` / `0.0974` | **PROVEN** / **PROVEN** (`dsec`) | **CLEAN** | **PASS** |
| `sky130_sv_aes_gf_comb` | `sky130A` | `0` / — | `0` / `0` | **MATCH** (`magic+netgen`) | comb | **PROVEN** / **PROVEN** (`cec`) | **CLEAN** | **PASS** |
| `sky130_sv_alu8_core` | `sky130A` | `0` / — | `0` / `0` | **MATCH** (`magic+netgen`) | `0.0342` / `0.0672` | **PROVEN** / **PROVEN** (`dsec`) | **CLEAN** | **PASS** |
| `sky130_sv_aes_gf_core` | `sky130A` | `0` / — | `0` / `0` | **MATCH** (`magic+netgen`) | `0.0182` / `0.0459` | **PROVEN** / **PROVEN** (`dsec`) | **CLEAN** | **PASS** |
| `sky130_sv_sha16_core` | `sky130A` | `0` / — | `0` / `0` | **MATCH** (`magic+netgen`) | `0.0375` / `0.2978` | **PROVEN** / **PROVEN** (`dsec`) | **CLEAN** | **PASS** |
| `gf180_sv_crypto_alu_comb` | `gf180mcuD` | `unsupported_ruby26` / — | `0` / `0` | **MATCH** (`magic+netgen`) | comb | **PROVEN** / **PROVEN** (`cec`) | **CLEAN** | **PASS** |
| `gf180_sv_aes_gf_comb` | `gf180mcuD` | `unsupported_ruby26` / — | `0` / `0` | **MATCH** (`magic+netgen`) | comb | **PROVEN** / **PROVEN** (`cec`) | **CLEAN** | **PASS** |
| `gf180_sv_alu8_core` | `gf180mcuD` | `unsupported_ruby26` / — | `0` / `0` | **MATCH** (`magic+netgen`) | `0.0116` / `0.0187` | **PROVEN** / **PROVEN** (`dsec`) | **CLEAN** | **PASS** |
| `gf180_sv_aes_gf_core` | `gf180mcuD` | `unsupported_ruby26` / — | `0` / `0` | **MATCH** (`magic+netgen`) | `0.0061` / `0.0080` | **PROVEN** / **PROVEN** (`dsec`) | **CLEAN** | **PASS** |
| `gf180_sv_sha16_core` | `gf180mcuD` | `unsupported_ruby26` / — | `0` / `0` | **MATCH** (`magic+netgen`) | `0.2068` / `0.1436` | **PROVEN** / **PROVEN** (`dsec`) | **CLEAN** | **PASS** |

### External Referee Parity Highlights

- **Geometry DRC & Antenna (`0` false negatives):** Every layout reported clean by `RustDRC` (`ihp_sv_sram_soc`, `ihp_sv_crypto_alu_comb`, `ihp_sv_aes_gf_comb`, `sky130_sv_aes_gf_comb`, `sky130_sv_aes_gf_core`, `sky130_sv_sha16_core`) is confirmed **`0` violations** by **KLayout 0.30.13** (`10/10` IHP+SKY130 main DRC, `6/6` IHP antenna) and **Magic 8.3.703** (`9/9` SKY130+GF180 full DRC & antenna).
- **Device-Level LVS (`0` false negatives):** External LVS matches **`15/15`** layouts across all 3 PDKs (`klayout sg13g2.lvs` `6/6`, SKY130A `magic + netgen 1.5.330` `4/4`, GF180MCU D `magic + netgen 1.5.330` `5/5`).
- **Static Timing Parity (`OpenSTA 3.2.0`):** Across all **`20/20`** clocked TT and SS corners on identical extracted SPEF, Liberty, and SDC, `RustSTA` matches `OpenSTA 3.2.0` within **`0.2978 ps`** (`<< 1.0 ps` gate), including `ihp_sv_sram_soc` with its compiled hard SRAM (`0.1007 ps` TT / `0.1545 ps` SS).
- **Formal Equivalence (`Yosys 0.71` + `ABC 1.01`):** **`30/30`** netlists (`15` post-synthesis + `15` post-route across all 3 PDKs, including `ihp_sv_sram_soc`'s 520-latch SRAM array) are proven equivalent by standalone `ABC 1.01` (`cec`/`dsec`), and all `28/28` non-SRAM netlists are also proven by `Yosys 0.71` `equiv_induct`.
- **Lint & Post-Route Gate Simulation:** **`15/15`** clean under `verilator 5.054 --lint-only -Wall` and **`15/15`** pass post-route gate simulation under `iverilog 13.0` + `vvp` with foundry Verilog cell models (plus compiled `rustsram_1p_64x8.v`), matching `rustsys lint` and `RustSim`.
- **SPICE Transient Parity (`ngspice-47`):** Live 4-stage RC ladder matches `ngspice-47` to **`0.00521%`** (`1.240325 ns` vs `1.24039 ns`, `0.065 ps`), complementing Phase 9A's **22/22** live 3-PDK OpenVAF OSDI fixtures (`<= 0.089%` error, `1.71×–6.05×` faster than `ngspice-47` KLU).

## 5. Honest Host & Engine Boundaries

1. **Absent Host Oracles (`openroad`, `docker`, `librelane`):** Live LibreLane 3.0.17 / OpenROAD head-to-head runs and OpenROAD PSM IR-drop parity are **`unverified`** on this macOS `arm64` host. Historical Linux paired head-to-heads remain SHA-256-locked in [`ibex-sg13g2-ez130-host-20261113.json`](ibex-sg13g2-ez130-host-20261113.json), [`sky130-clean-single-binary.json`](evidence/ibex-three-pdk/sky130-clean-single-binary.json), [`tight-clock-fmax/results.json`](evidence/tight-clock-fmax/results.json), and [`multi-design/results.json`](evidence/multi-design/results.json).
2. **GF180 KLayout Ruby Version:** The upstream `gf180mcu.drc` deck uses Ruby 3.0 endless method syntax unsupported by macOS KLayout 0.30.13's embedded Ruby 2.6; all 5 GF180MCU D layouts were therefore audited live by **Magic 8.3.703** (`0` DRC, `0` antenna) and **Netgen 1.5.330** (`5/5` LVS match).
3. **Conservative Native Over-Flagging (`0` false negatives):** `RustDRC` flags stock-foundry stdcell internal patterns on IHP DFFs (`M1.e`) and GF180 stdcell contacts (`CO.6a`/`V1.3b`) where KLayout and Magic report `0` violations. Similarly, `RustLVS` strictly flags sequential IHP/GF180 cores where `RustROAD` CTS leaves a suffixed top clock label (`clk` vs `clk__NNN`) and SKY130A layouts where `RustRCX` extracts unmerged parallel MOSFET fingers relative to `sky130_fd_sc_hd.spice` (e.g., `652` vs `630` devices on `sky130_sv_aes_gf_comb`), whereas KLayout LVS and Netgen 1.5.330 confirm **`15/15` equivalence** (`0` false negatives).
4. **Cross-PDK `--infer-sram` Full-Flow Scope:** Standalone 3-PDK `RustSRAM` self-sufficiency is certified across IHP SG13G2, SKY130A, and GF180MCU D (Phase 9B, `0` routing failures, `0` DRC, LVS/Sim/SPICE pass). Full `rusteda flow run --infer-sram` end-to-end closure is certified on **IHP SG13G2** (`15/15 PASS`); SKY130A (`chip_enable=true` track negotiation) and GF180MCU D (`macro_supply` pin layer in `profiles.rs`) remain open for follow-up flow-profile work.

## 6. Locked Baseline Receipts Referenced

| Baseline Receipt | Bytes | SHA-256 |
| --- | ---: | --- |
| [`ibex-sg13g2-ez130-host-20261113.json`](ibex-sg13g2-ez130-host-20261113.json) | 54,407 | `3e5d56cb2a6ab1ffae82a120ea5983bdf04e7844cd10ed3e2eed38a8d0127b84` |
| [`evidence/ibex-three-pdk/sky130-clean-single-binary.json`](evidence/ibex-three-pdk/sky130-clean-single-binary.json) | 17,180 | `2062212709cbadd955b21629f1044611f382d473ab779d90d2c0465ced25606a` |
| [`evidence/ibex-three-pdk/paired-qor.json`](evidence/ibex-three-pdk/paired-qor.json) | 86,027 | `439fdfddb042a88d9f2bf2a487085eb052fe67de1f2785fd6d6bcbddd18f4d79` |
| [`evidence/tight-clock-fmax/results.json`](evidence/tight-clock-fmax/results.json) | 339,005 | `9374a9e0aed619040180b8556084e81237b0b7a3f47712c6d20113986f3297e1` |
| [`evidence/multi-design/results.json`](evidence/multi-design/results.json) | 42,636 | `74cdbb411df1207ce7a6a269ba8af73578cfccae4b3bf80b7d95e336074d87ac` |
