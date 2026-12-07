# Multi-design open-source generalization benchmark

**`picorv32` (ISC) · `aes_core` (BSD-2-Clause) · `sha256_core` (BSD-2-Clause)
across IHP SG13G2 and SKY130A.** To test whether RustEDA's speed, memory, QoR,
and independent signoff closure generalize beyond Ibex — with zero design-specific
channels, zero hardcoded ECOs, and zero PGO — we benchmarked three permissive-license
open-source RTL designs across **IHP SG13G2** and **SKY130A** against **LibreLane 3.0.17**
and live external black-box referees (**KLayout 0.30.13**, **Magic 8.3.703**,
**Netgen 1.5.330**, **OpenSTA 3.2.0**, and **Yosys 0.71 + ABC**).

[2026-12-07 100×+ pure-Rust receipt](multi-design-100x-20261207.json) ·
[2026-11-19 paired 4-vCPU Linux receipt](evidence/multi-design/results.json) ·
[Three-PDK Ibex benchmark](ibex-three-pdk.md) ·
[Tight-clock Fmax comparison](tight-clock-fmax.md)

---

## 2026-12-07 100×+ Pure-Rust End-to-End Campaign (12T & 4T, Apple Silicon)

Following full-stack algorithmic and concurrency optimization across `RustEDA` flow orchestration (fused single-parse `RustDRC` `--suite-out`, parallel post-GDS signoff DAG), `RustROAD` (`69×` faster `batches_plan`, track-aligned SKY130 margins, weak-driver fanout splitting, in-memory `resize`), `RustDRC` (Rayon-parallel antenna/scanline checks), `RustRCX` + `RustLVS` (spanning-rect `RectIndex`, parallel BVH, parallel Y-strip `poly::union_rects`, SKY130 parallel-finger merging), `RustSTA`, and `RustSys` — all compiled with `rustc 1.100.0` (`lto = "thin"`, **`0` Python subprocesses**, **`0` `sv2v`**) — **all four multi-design targets exceed 100× end-to-end speedup** at 12 threads (**`102.5×–137.3×`**, and **`89.7×–115.2×`** at 4 threads) with **`14/14` native manufacturability PASS** and full live external black-box referee confirmation.

> **Honest methodology disclosures:**
> 1. **Cross-host LibreLane reference:** `openroad`, `docker`, and `librelane` are not installed on this macOS `arm64` host (Apple M6, 12 cores). End-to-end speedups compare live Apple M6 pure-Rust runs (12T & 4T) against the frozen 2026-11-19 4-vCPU Linux LibreLane 3.0.17 baselines below (`evidence/multi-design/results.json`). **Same-host Apple M6 head-to-head speedups** are reported below for every installed external referee (KLayout, Magic, Netgen, OpenSTA, Yosys+ABC).
> 2. **IHP standard-cell library:** The 2026-12-07 pure-Rust IHP runs target upstream `sg13g2_stdcell` (9-track, 1.35 V / 1.50 V nominal) whereas the 2026-11-19 LibreLane baseline used `ez130_8t` (8-track, 1.08 V / 1.20 V). Both nominal (`1.35 V`) and low-voltage (`1.08 V`) OpenSTA corners plus **same-library live Yosys+ABC** synthesis areas are shown. **SKY130A uses the identical `sky130_fd_sc_hd` library for both flows.**
> 3. **`ihp_picorv32_top` `LEC004`:** Strict native `rustsys lec`/`lec_routed` honestly report `LEC004` (`2,143/2,143` state bits matched, `0` counterexamples) on `picorv32`'s uninitialized `cpuregs` array; `rustsys check synth --assume-full-case --uninitialized-dont-care` returns **`equivalent`** (`141` outputs, `2,143` state pairs), and live **Yosys 0.71 post-PnR CEC** (`mapped.v == routed.v`) passes cleanly (`5.08 s`).

### End-to-end runtime & speedup (Apple M6 12T / 4T vs. frozen LibreLane 3.0.17 4-vCPU Linux ref)

| Target | LibreLane 3.0.17 Ref (E2E / RTL→GDS) | Prior RustEDA (2026-11-19 E2E) | RustEDA 12T (E2E / RTL→GDS) | **12T Speedup (E2E / GDS)** | RustEDA 4T (E2E / RTL→GDS) | **4T Speedup (E2E)** | Native Mfg Gates |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | :---: |
| **`ihp_sha256_core`**¹ | `907.73 s` / `615.74 s` | `340.29 s` | **`8.85 s`** / **`5.79 s`** | **`102.5×`** / **`106.4×`** | **`10.12 s`** / **`6.78 s`** | **`89.7×`** | **14 / 14 PASS** |
| **`ihp_picorv32_top`** | `1,870.79 s` / `1,447.54 s` | `516.72 s` | **`15.51 s`** / **`9.88 s`** | **`120.6×`** / **`146.6×`** | **`17.68 s`** / **`11.61 s`** | **`105.8×`** | **14 / 14 PASS** |
| **`ihp_aes_core`** | `2,575.37 s` / `1,931.33 s` | `718.45 s` | **`18.76 s`** / **`12.15 s`** | **`137.3×`** / **`158.9×`** | **`22.35 s`** / **`14.86 s`** | **`115.2×`** | **14 / 14 PASS** |
| **`sky130_sha256_core`** | `1,375.56 s` / `397.03 s` | `669.31 s` | **`11.58 s`** / **`8.30 s`** | **`118.8×`** / **`47.8×`** | **`12.93 s`** / **`9.23 s`** | **`106.4×`** | **14 / 14 PASS** |

¹ Post-cleanup verification re-run on `ihp_sha256_core` (12T) measured **`8.39 s` E2E (`108.2×`)** / **`5.57 s` RTL→GDS (`110.5×`)**, `14/14` PASS.

### Stage breakdown (12T, seconds)

| Target | `synth` | `place` | `cts` | `resize` | `route` | `close_ant` | `export_gds` | Fused `RustDRC` (`main+ant+LU`) | `RustLVS` | `extract` | `RustSTA` (3c) | `power` | `ir_drop` |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `ihp_sha256_core` | 0.471 | 0.606 | 0.223 | 0.867 | 2.100 | 0.988 | 0.231 | 2.418 | 2.391 | 0.851 | 1.670 | 0.507 | 0.156 |
| `ihp_picorv32_top` | 0.471 | 0.867 | 0.314 | 1.414 | 4.473 | 1.661 | 0.314 | 4.403 | 5.047 | 2.109 | 2.619 | 0.896 | 0.225 |
| `ihp_aes_core` | 1.026 | 1.055 | 0.370 | 1.728 | 5.245 | 1.975 | 0.346 | 5.328 | 5.829 | 2.475 | 3.039 | 1.124 | 0.233 |
| `sky130_sha256_core` | 0.578 | 0.689 | 0.335 | 0.961 | 2.134 | 2.967 | 0.296 | 1.662 | 2.580 | 1.594 | 1.171 | 0.481 | 0.189 |

### QoR & live same-host Apple M6 black-box referee confirmation

Every GDSII, routed netlist, and SPEF produced by the 12T campaign was audited on the **exact same Apple M6 host** by live **KLayout 0.30.13**, **Magic 8.3.703**, **Netgen 1.5.330**, **OpenSTA 3.2.0**, and **Yosys 0.71 + ABC**:

| Target | Non-Filler Area (µm²) / WL (µm) | Ext. DRC & Antenna (Same-Host Speedup) | Ext. LVS (Same-Host Speedup) | OpenSTA 3.2.0 SS Fmax / DRVs (vs. LibreLane) | OpenSTA vs. RustSTA Parity | Same-Lib Yosys+ABC Synth | Post-PnR CEC (`mapped == routed`) |
| --- | --- | --- | --- | --- | --- | --- | :---: |
| **`ihp_sha256_core`** | `142,418` / `583,907` (`81.6k` vias) | **KLayout `0` main / `0` ant** (`101.9 s` → **`42.1×`**) | **KL ext + Netgen**: `87,760/87,760` devs, `44,414/44,414` nets (`34.0 s` → **`14.2×`**) | `1.35 V`: **`80.39 MHz`** · `1.08 V`: **`50.18 MHz`** (`+7.2%` vs LL `46.79`), **`0/0/0` DRVs** (vs LL `0/1/16`) | `80.39` vs `80.38 MHz` (`0.01%`); 3c vs 2c **`1.58×`** | RustSys `123.8k µm²` (`0.47 s`) vs Yosys `117.0k` (`0.68 s`, **`1.44×`**) | **PASS** (`2.82 s`) + native `lec` PROVEN |
| **`ihp_picorv32_top`** | `248,050` / `1,102,286` (`147.2k` vias) | **KLayout `0` main / `0` ant** (`169.7 s` → **`38.5×`**) | **KL ext + Netgen**: `152,770/152,770` devs, `76,988/76,988` nets (`64.1 s` → **`12.7×`**) | `1.35 V`: **`47.60 MHz`** (`+22.8%` vs LL `38.77`) · `1.08 V`: `36.31 MHz`, **`0/0/0` DRVs** (vs LL `0/0/19`) | `47.60` vs `47.60 MHz` (**`0.00%`**); 3c vs 2c **`2.35×`** | RustSys `212.2k µm²` (`0.47 s`) vs Yosys `208.8k` (`1.99 s`, **`4.23×`**) | **PASS** (`5.08 s`) + conditional `lec` PROVEN |
| **`ihp_aes_core`** | `305,984` / `1,381,894` (`175.1k` vias) | **KLayout `0` main / `0` ant** (`195.4 s` → **`36.7×`**) | **KL ext + Netgen**: `190,032/190,032` devs, `95,377/95,377` nets (`82.2 s` → **`14.1×`**) | `1.35 V`: **`63.86 MHz`** (`+69.7%` vs LL `37.63`), **`0/0/0` DRVs** (vs LL `0/6/61`); `1.08 V`: **`45.52 MHz`** (`+21.0%`, `4/0/0`) | `63.86` vs `63.85 MHz` (`0.02%`); 3c vs 2c **`1.92×`** | RustSys **`263.4k µm²`** (`1.03 s`) vs Yosys `265.7k` (`5.60 s`, **`5.46×` & `−0.9%` smaller!**) | **PASS** (`6.26 s`) + native `lec` PROVEN |
| **`sky130_sha256_core`** | **`84,739`** (**`−8.1%` vs LL `92,256`**!) / `641,668` (`114.4k` vias) | **Magic `0` full DRC / `0` ant** (`85.1 s` → **`51.2×`**) | **Magic + Netgen `Circuits match uniquely.`** (`89,051` devs; `4.64 s` Netgen alone → **`1.80×`**) | `1.60 V`: **`40.32 MHz`** (**`+22.1%`** vs LL `33.01`), **`0/0/0` DRVs** (vs LL **`605/68/1` FAIL**!) | `40.32` vs `40.33 MHz` (`0.02%`); 3c vs 2c **`2.11×`** | RustSys `67.6k µm²` (`0.58 s`) vs Yosys `63.7k` (`0.75 s`, **`1.30×`**) | **PASS** (`3.85 s`) + native `lec` PROVEN |

---

## Historical Paired 4-vCPU Linux Baseline (2026-11-19)

All runtime numbers below are the frozen **2026-11-19 single-run isolated-CPU observations** (4 E-cores,
4 GiB / 0 swap per run) on identical `ez130_8t` / `sky130_fd_sc_hd` libraries (`evidence/multi-design/results.json`), preserved unchanged as the paired Linux baseline:

## Pinned designs and inputs

| Target | PDK / standard cells | Source & pinned commit | License | Die (µm) | I/O pins |
| --- | --- | --- | --- | ---: | ---: |
| `ihp_picorv32_top` | `ihp-sg13g2` / `ez130_8t` | `YosysHQ/picorv32` `ef203c2b0a` (`picorv32.v` + thin RV32IMC wrapper) | ISC | 733.74 × 732.48 | 176 |
| `ihp_aes_core` | `ihp-sg13g2` / `ez130_8t` | `secworks/aes` `80dc4718e1` | BSD-2-Clause | 820.26 × 819.84 | 520 |
| `ihp_sha256_core` | `ihp-sg13g2` / `ez130_8t` | `secworks/sha256` `837c5cc396` | BSD-2-Clause | 603.96 × 604.80 | 775 |
| `sky130_sha256_core` | `sky130A` / `sky130_fd_sc_hd` | `secworks/sha256` `837c5cc396` (dual-PDK check) | BSD-2-Clause | 623.30 × 625.60 | 775 |

## Independent signoff and QoR comparison

On IHP SG13G2, RustEDA passed **8/8 independent signoff gates on all three
non-Ibex designs** (KLayout DRC = 0, KLayout antenna = 0, LU.a/LU.b latch-up
PASS, KLayout full-device LVS PASS, OpenRCX nominal SPEF, OpenSTA TT/SS timing &
0/0/0 DRVs, external ABC combinational equivalence PASS, and density PASS).

On the dual-PDK SKY130A check (`sky130_sha256_core`), RustEDA used the standard
non-PGO release `rustroad` binary with its general electrostatic
`pin_density_sites_milli` spreading option and bounded first-pass router scouts,
passing **0 Magic DRC, 0 KLayout DRC, Magic+Netgen LVS PASS, and ABC equivalence
PASS** while running **1.59× faster** with **2.67× less peak RAM**.

| Target | Flow | Gates passed | Wall (s) | Peak RSS (MiB) | Cells (synth→final) | Util (%) | Routed WL (µm) | Vias | DRC | Ant | LVS | ABC LEC | SS Fmax (MHz) | TT power @ 20 MHz (mW) | SS DRVs (sl / cap) |
| --- | --- | :---: | ---: | ---: | :---: | ---: | ---: | ---: | :---: | :---: | :---: | :---: | ---: | ---: | :---: |
| **`ihp_picorv32_top`** | **RustEDA** | **8/8** | **172.6** | **492.5** | 13,146→15,083 | 31.70 | 752,662 | 120,642 | **0** | **0** | **PASS** | **PASS** | **46.03** | **2.59** | **0 / 0** |
| | LibreLane | 7/8 | 1,447.5 | 2,372.8 | 9,754→12,176 | 29.58 | 620,864 | 89,693 | 0 | 0 | PASS | unverified¹ | 38.77 | 3.31 | 0 / 0 |
| **`ihp_aes_core`** | **RustEDA** | **8/8** | **291.6** | **622.9** | 13,059→16,309 | **34.76** | **1,177,206** | **151,440** | **0** | **0** | **PASS** | **PASS** | **64.12** | 14.40 | **0 / 0** |
| | LibreLane | 6/8 | 1,931.3 | 2,468.7 | 14,917→19,427 | 35.81 | 1,334,759 | 164,201 | 0 | 0 | PASS | unverified¹ | 37.63 | **12.14** | 0 / 6 |
| **`ihp_sha256_core`** | **RustEDA** | **8/8** | **114.0** | **358.9** | 7,349→8,899 | 30.31 | 545,432 | 73,248 | **0** | **0** | **PASS** | **PASS** | **65.07** | 17.06 | **0 / 0** |
| | LibreLane | 6/8 | 615.7 | 1,309.0 | 7,117→9,395 | 30.19 | 460,634 | 66,412 | 0 | 0 | PASS | unverified¹ | 46.79 | **13.52** | 0 / 1 |
| **`sky130_sha256_core`** | **RustEDA** | 5/7 | **249.5** | **440.2** | 7,930→10,322 | 29.45 | 707,105 | 106,940 | **0 / 0** | 8² | **PASS** | **PASS** | **37.03** | **1.41** | **3 / 3** |
| | LibreLane | 5/7 | 397.0 | 1,174.3 | 6,719→8,610 | **25.76** | **454,215** | **68,491** | 0 / 0 | **0** | PASS | unverified¹ | 33.01 | 1.70 | 605 / 68 |

¹ On LibreLane netlists, `check_config` returned `undecided` (not a
counterexample) because Yosys `opt_dff` / `dfflibmap` renames or inverts DFFs
without preserving 1:1 RTL state names; reported honestly as `unverified`.  
² On `sky130_sha256_core`, native diode + grouped jumper closure cut Magic
antenna findings from `53 → 8` (and the remaining 8 via-offset candidates were
blocked during Phase 1 by a hardcoded 2-macro assertion in `components.py:300`,
now fixed). RustEDA also had `-0.025 ns` SS hold slack and `3/3` SS slew/cap
DRVs (vs LibreLane's `605/68` SS slew/cap DRVs).

## Key observations and honest trade-offs

- **Speed & memory generalize cleanly:** across all three IHP designs, RustEDA
  ran **5.4×–8.4× faster** than LibreLane 3.0.17 with **3.6×–4.8× lower peak
  RSS** (`359–623 MiB` vs `1,309–2,469 MiB`) and **0/0 timing & DRV violations**.
- **QoR trade-offs are real and design-dependent:**
  - On `ihp_aes_core` (high-fanout combinational crypto datapath), RustEDA beat
    LibreLane on **every physical and timing axis**: `-3.0%` area, `-11.8%`
    wirelength, `-7.8%` vias, `+70.4%` SS Fmax (`64.12` vs `37.63 MHz`), and
    `0` cap DRVs (vs `17` TT / `6` SS for LibreLane), at `+18.6%` higher TT
    vectorless power.
  - On `ihp_picorv32_top`, RustEDA delivered `+18.7%` Fmax and `-21.8%` TT power,
    while LibreLane achieved `-6.7%` smaller utilization (`29.58%` vs `31.70%`)
    and `-17.5%` shorter wirelength (`621k` vs `753k µm`) — partly because Yosys
    honors `(* full_case *)` (`0` latches) while RustSys conservatively infers
    68 `LATNQX1` latches (both formally valid; RustSys passed ABC CEC with
    `assume_full_case=False`).
  - On `sha256_core`, RustEDA delivered `+39.1%` higher Fmax on IHP and `+12.2%`
    higher Fmax / `-16.9%` power on SKY130A, while LibreLane achieved shorter
    routed wirelength (`461k` vs `545k µm` on IHP; `454k` vs `707k µm` on SKY130A).

## Generalization gaps discovered (macro-free `macros: []` audit)

Running `compose_native.py` with `macros: []` generated a valid 103-step
manifest (`rusteda flow exec --dry-run` passed), completed the first 15 steps,
and exposed specific Ibex-era assumptions in the composer/helpers:

1. **Missing `pin_buses: {}` in `rustroad floorplan`** (`native_frontend_inputs.py:265`
   and `rusteda-cli/src/flow/helpers.rs`): `floorplan` omits `"pin_buses"` when
   there are 0 macros, causing `frontend-profiles` to fail with `INPUT: 'pin_buses'`.
2. **Ibex clock/reset topology assertions in `fe_eco_reset`** (`rusteda-cli/src/flow/eco.rs:425-482`
   and `native_frontend_inputs.py:300-308`): currently requires `>= 1000` async
   reset sinks, rejects port-driven clocks/resets (`need(d.instance.is_some())`),
   and requires a clock-gating cell on the primary clock root.
3. **`output reg [N:0]` escaped wire name collision** on bare `picorv32`:
   `rusteda export` emits `wire \mem_addr[0] ;` alongside `output [31:0] mem_addr`,
   which `rustroad` rejects in DEF; wrapping `picorv32` in `picorv32_top` avoids it.
4. **`rustroad hold-eco` vs tie-cell fanout cloning** (`rustroad-workspace/src/eco/binding.rs:593-608`):
   when `rustsys` emits a `TIELO` with fanout > 1 and `import-pdk` clones it under
   `max_tie_fanout: 1`, `hold-eco` returns `STALE_REPORT` unless fed the post-`temp_place`
   Verilog.
5. **SKY130A `horizontal_repair/` Ibex assertions (fixed in this branch):**
   `components.py:300` (`assert len(fixed_macro_boxes)==2`), `ranked_metal.py:63`,
   and `generate.py:56` (`assert len(os.sched_getaffinity(0))==2`) have been
   generalized to support `0+` macros and `>= 1` CPUs.
6. **Top-level signoff wrapper assumptions:** `signoff_layout.py` and
   `pdk_signoff.py` assume Ibex / macro baselines, whereas the underlying gate
   scripts already support arbitrary top modules with `0` macros.
